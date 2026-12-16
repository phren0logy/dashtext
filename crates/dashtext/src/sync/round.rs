//! One wire round shared by desktop and iPhone. Each host provides its own
//! guarded writer. Only a complete round permits recording a peer receipt.
use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use anyhow::ensure;
use dashtext_core::DraftId;
use dashtext_core::Store;
use dashtext_core::SyncDraft;
use dashtext_core::SyncState;
use tailnet_sync::Policy;
use tailnet_sync::Session;

use super::exchange;
use super::merge;
use super::tombstones;

pub(super) type Docs = BTreeMap<DraftId, Vec<u8>>;
pub(crate) struct Edit {
    pub(super) local: Option<SyncDraft>,
    pub(super) previous: Option<SyncState>,
    pub(super) next: SyncState,
}
impl Edit {
    pub fn apply(&self, store: &mut Store) -> Result<()> {
        ensure!(
            store.setting("scratchpad.id")?.as_deref() != Some(&self.next.draft.id.to_string()),
            "private scratchpad"
        );
        store.sync_apply(self.local.as_ref(), self.previous.as_ref(), &self.next)?;
        Ok(())
    }
}
pub(super) enum Mutation {
    Draft(Box<Edit>),
    Delete(DraftId, [u8; 32]),
}
impl From<Edit> for Mutation {
    fn from(edit: Edit) -> Self {
        Self::Draft(Box::new(edit))
    }
}

pub(super) fn snapshot(
    store: &Store,
    mut apply: impl FnMut(Edit) -> Result<()>,
) -> Result<(Docs, bool)> {
    let mut pending = false;
    let pad = store.setting("scratchpad.id")?;
    let mut docs = Docs::new();
    for draft in store.sync_drafts()? {
        let id = draft.id;
        if pad.as_deref() == Some(&id.to_string()) {
            continue;
        }
        // Old Markdown sidecars could specify a nil ID. Never publish it or
        // silently change the identity of an existing local draft.
        if id.as_uuid().is_nil() {
            pending = true;
            continue;
        }
        let previous = store.sync_state(id)?;
        let previous = match previous {
            Some(state) if state.bytes.len() > merge::MAX_DOCUMENT => {
                pending = true;
                continue;
            }
            Some(state) if state.draft == draft => {
                docs.insert(id, state.bytes);
                continue;
            }
            previous => previous,
        };
        // Reuse the versions just read. The writer checks both before commit.
        let next = match merge::merge(Some(&draft), previous.as_ref(), None, None) {
            Err(err) if err.is::<merge::HistoryLimit>() => {
                pending = true;
                continue;
            }
            other => other?,
        };
        ensure!(next.draft.id == id, "wrong document");
        docs.insert(id, next.bytes.clone());
        apply(Edit {
            local: Some(draft),
            previous,
            next,
        })?;
    }
    Ok((docs, pending))
}

pub(super) fn receive(
    store: &Store,
    id: DraftId,
    bytes: &[u8],
    mut apply: impl FnMut(Edit) -> Result<()>,
) -> Result<()> {
    ensure!(
        store.setting("scratchpad.id")?.as_deref() != Some(&id.to_string()),
        "private scratchpad"
    );
    let local = store.sync_draft(id)?;
    let previous = store.sync_state(id)?;
    let next = match merge::merge(local.as_ref(), previous.as_ref(), Some(bytes), None) {
        Ok(next) => next,
        Err(err) => {
            let Some(ref draft) = local else {
                return Err(err);
            };
            let Some((winner, copy)) = merge::recover(draft, previous.as_ref(), bytes)? else {
                return Err(err);
            };
            let key = copy.draft.id;
            ensure!(
                winner.draft.id == id && key != id,
                "wrong recovery identity"
            );
            if !store.sync_is_deleted(key)? && store.sync_draft(key)?.is_none() {
                apply(Edit {
                    local: None,
                    previous: None,
                    next: copy,
                })?;
            }
            winner
        }
    };
    ensure!(next.draft.id == id, "wrong document");
    if previous.as_ref() != Some(&next) {
        apply(Edit {
            local,
            previous,
            next,
        })?;
    }
    Ok(())
}

pub(super) fn exchange_round(
    policy: &Path,
    store: &Store,
    session: &mut Session,
    initiator: bool,
    mut commit: impl FnMut(Mutation, &Session) -> Result<()>,
) -> Result<bool> {
    let retired = store.sync_tombstones()?;
    let mut partial = false;
    for (id, digest) in tombstones::exchange(session, initiator, &retired)? {
        if commit(Mutation::Delete(id, digest), session).is_err() {
            ensure!(
                Policy::load(policy)?.allows(session.tailnet(), &session.peer().id),
                "sync paused"
            );
            partial = true;
        }
    }
    let (docs, skipped) = snapshot(store, |e| commit(e.into(), session))?;
    let (incoming, pending) = exchange::exchange(session, initiator, &docs)?;
    partial |= pending || skipped;
    for (id, bytes) in incoming {
        if store.sync_is_deleted(id)? {
            partial = true;
            continue;
        }
        if receive(store, id, &bytes, |edit| commit(edit.into(), session)).is_err() {
            ensure!(
                Policy::load(policy)?.allows(session.tailnet(), &session.peer().id),
                "sync paused"
            );
            partial = true;
        }
    }
    let receipt: &[u8] = if partial { b"partial" } else { b"committed" };
    if initiator {
        session.send(receipt)?;
    }
    let remote = session.receive()?;
    ensure!(
        remote == b"committed" || remote == b"partial",
        "receipt missing"
    );
    if !initiator {
        session.send(receipt)?;
    }
    Ok(!partial && remote == b"committed")
}
