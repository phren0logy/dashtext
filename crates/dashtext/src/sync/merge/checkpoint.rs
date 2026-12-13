//! A checkpoint starts a new history. Only discard a peer's version when
//! every head is known to be incorporated. A missing hash (including one
//! evicted from the bounded ancestry list) requires a separate Inbox copy.
use super::AutoCommit;
use super::ChangeHash;
use super::Context;
use super::Digest;
use super::DraftId;
use super::Folder;
use super::ROOT;
use super::ReadDoc;
use super::Result;
use super::Sha256;
use super::SyncDraft;
use super::SyncState;
use super::ensure;
use super::load;
use super::merge;
use super::origin;
use super::project;
use super::seed;

pub const MAX_DOCUMENT: usize = 32 * 1024 * 1024;
const CHECKPOINT_BYTES: usize = MAX_DOCUMENT / 2;
const CHECKPOINT_CHANGES: u64 = 4096;
const ANCESTORS: usize = 512;

#[derive(Debug)]
pub struct HistoryLimit;

impl std::fmt::Display for HistoryLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("draft history exceeds the sync limit")
    }
}

impl std::error::Error for HistoryLimit {}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    generation: u64,
    covered: Vec<String>,
}

fn marker(doc: &AutoCommit) -> Result<Marker> {
    let Some((value, _)) = doc.get(ROOT, "checkpoint")? else {
        return Ok(Marker::default());
    };
    let raw = value.as_str().context("invalid checkpoint")?;
    ensure!(raw.len() <= 36 * 1024, "oversized checkpoint");
    let record: Marker = serde_json::from_str(raw)?;
    ensure!(
        record.generation > 0
            && (1..=ANCESTORS).contains(&record.covered.len())
            && record
                .covered
                .iter()
                .all(|h| h.parse::<ChangeHash>().is_ok()),
        "invalid checkpoint"
    );
    Ok(record)
}

pub(super) fn validate(doc: &AutoCommit, root: ChangeHash) -> Result<()> {
    ensure!(
        doc.get_all(ROOT, "checkpoint")?.len() <= 1
            && doc.get(ROOT, "checkpoint")? == doc.get_at(ROOT, "checkpoint", &[root])?,
        "replaced checkpoint"
    );
    marker(doc)?;
    Ok(())
}

pub(super) fn covers(doc: &AutoCommit, old: &mut AutoCommit) -> Result<bool> {
    let record = marker(doc)?;
    Ok(record.generation > marker(old)?.generation
        && old
            .get_heads()
            .iter()
            .all(|h| record.covered.contains(&h.to_string())))
}

fn compact(doc: &mut AutoCommit, draft: &SyncDraft) -> Result<AutoCommit> {
    let prior = marker(doc)?;
    // Lamport order puts descendants before ancestors. Hash ordering breaks
    // ties identically even if peers received concurrent changes differently.
    let mut changes = doc.get_changes_meta(&[]);
    changes.sort_unstable_by_key(|m| std::cmp::Reverse((m.max_op, m.hash)));
    let record = Marker {
        generation: prior
            .generation
            .checked_add(1)
            .context("checkpoint overflow")?,
        covered: changes
            .into_iter()
            .map(|m| m.hash.to_string())
            .chain(prior.covered)
            .take(ANCESTORS)
            .collect(),
    };
    let fresh = seed(draft, Some(&serde_json::to_string(&record)?), false)?;
    let (after, conflict) = project(&fresh)?;
    ensure!(&after == draft && !conflict, "checkpoint changed draft");
    Ok(fresh)
}

pub(super) fn finish(doc: &mut AutoCommit) -> Result<SyncState> {
    let (draft, conflict) = project(doc)?;
    let mut bytes = doc.save();
    let changes = doc.stats().num_changes;
    // A fresh seed already has two changes. Never checkpoint a pending
    // decision, or discard concurrent heads before they share a descendant.
    if !conflict
        && changes > 2
        && (changes > CHECKPOINT_CHANGES || bytes.len() > CHECKPOINT_BYTES)
        && doc.get_heads().len() == 1
    {
        bytes = compact(doc, &draft)?.save();
    }
    ensure!(bytes.len() <= MAX_DOCUMENT, HistoryLimit);
    Ok(SyncState {
        draft,
        conflict,
        bytes,
    })
}

// Use the visible projection, not the serialized bytes: a local edit retried
// after interruption will use a new actor even though its content is unchanged.
fn copy_id(state: &SyncState) -> Result<DraftId> {
    let d = &state.draft;
    let digest = Sha256::new()
        .chain_update(b"dashtext/sync/recovery/v1")
        .chain_update(d.id.as_uuid().as_bytes())
        .chain_update(serde_json::to_vec(&(
            &d.content,
            &d.tags,
            d.flagged,
            d.folder == Folder::Trash,
            d.folder == Folder::Archive,
            state.conflict,
        ))?)
        .finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&digest[..16]);
    id[6] = (id[6] & 0x0f) | 0x80;
    id[8] = (id[8] & 0x3f) | 0x80;
    Ok(format!("{:032x}", u128::from_be_bytes(id)).parse()?)
}

/// For unrelated histories only. Persist the second state first, unless the
/// recovery UUID already exists or was purged. Never overwrite a reviewed copy.
pub fn recover(
    local: &SyncDraft,
    saved: Option<&SyncState>,
    incoming: &[u8],
) -> Result<Option<(SyncState, SyncState)>> {
    let ours = merge(Some(local), saved, None, None)?;
    let theirs = merge(None, None, Some(incoming), None)?;
    ensure!(
        ours.draft.id == theirs.draft.id,
        "remote draft UUID mismatch"
    );
    let mut a = load(&ours.bytes)?;
    let mut b = load(&theirs.bytes)?;
    let left = (marker(&a)?.generation, origin(&mut a)?);
    let right = (marker(&b)?.generation, origin(&mut b)?);
    if left == right || covers(&a, &mut b)? || covers(&b, &mut a)? {
        return Ok(None);
    }
    let (winner, other) = if left > right {
        (ours, theirs)
    } else {
        (theirs, ours)
    };
    let id = copy_id(&other)?;
    ensure!(id != winner.draft.id, "recovery UUID collision");
    let pending = other.conflict || other.draft.folder == Folder::Trash;
    let copy = SyncDraft {
        id,
        folder: Folder::Inbox,
        ..other.draft
    };
    let recovery = finish(&mut seed(&copy, None, pending)?)?;
    Ok(Some((winner, recovery)))
}

#[cfg(test)]
mod tests {
    use automerge::transaction::CommitOptions;

    use super::super::Transactable;
    use super::super::mark;
    use super::*;

    fn base() -> Result<SyncState> {
        let draft = SyncDraft {
            id: DraftId::default(),
            content: "Meeting notes".into(),
            folder: Folder::Archive,
            tags: vec!["project".into()],
            flagged: true,
        };
        merge(Some(&draft), None, None, None)
    }

    fn recover_pair(a: &SyncState, b: &SyncState) -> Result<(SyncState, SyncState)> {
        recover(&a.draft, Some(a), &b.bytes)?.context("expected recovery")
    }

    #[test]
    fn unrelated_same_uuid_keeps_both_and_retries_identically() -> Result<()> {
        let a = base()?;
        let mut second = a.draft.clone();
        second.content.push_str(" from another installation");
        let b = merge(Some(&second), None, None, None)?;
        let pair = recover_pair(&a, &b)?;
        ensure!(pair == recover_pair(&b, &a)?);
        let (winner, copy) = &pair;
        let other = if winner == &a { &b } else { &a };
        ensure!(winner.draft.id == a.draft.id && copy.draft.id != a.draft.id);
        ensure!(winner.draft.content != copy.draft.content);
        ensure!(copy.draft.content == other.draft.content);
        ensure!(copy.draft.folder == Folder::Inbox && copy.draft.flagged);
        ensure!(copy.draft.tags == ["project"]);
        let mut edited = winner.draft.clone();
        edited.content.push('!');
        let changed = merge(Some(&edited), Some(winner), None, None)?;
        ensure!(recover_pair(&changed, other)?.1 == *copy);
        ensure!(recover(&a.draft, Some(&a), &a.bytes)?.is_none());
        ensure!(recover(&a.draft, Some(&a), &base()?.bytes).is_err());
        ensure!(recover(&a.draft, Some(&a), b"malformed").is_err());
        Ok(())
    }

    #[test]
    fn checkpoints_cover_ancestors_and_recover_only_unseen_edits() -> Result<()> {
        let a = base()?;
        let mut current = a.draft.clone();
        current.content.push_str(" here");
        let b = merge(Some(&current), Some(&a), None, None)?;
        let checkpoint = finish(&mut compact(&mut load(&b.bytes)?, &b.draft)?)?;
        for older in [&a, &b] {
            ensure!(
                merge(
                    Some(&older.draft),
                    Some(older),
                    Some(&checkpoint.bytes),
                    None
                )? == checkpoint
            );
            ensure!(
                merge(Some(&current), Some(&checkpoint), Some(&older.bytes), None)? == checkpoint
            );
        }
        let mut offline = a.draft.clone();
        offline.content.push_str(" on laptop");
        offline.folder = Folder::Trash;
        ensure!(merge(Some(&offline), Some(&a), Some(&checkpoint.bytes), None).is_err());
        let retry = || recover(&offline, Some(&a), &checkpoint.bytes)?.context("missing copy");
        let (winner, copy) = retry()?;
        ensure!(winner == checkpoint && retry()?.1 == copy);
        ensure!(copy.draft.content == offline.content && copy.conflict);
        ensure!(copy.draft.folder == Folder::Inbox && copy.draft.tags == offline.tags);
        let older = merge(Some(&offline), Some(&a), None, None)?;
        ensure!(recover_pair(&checkpoint, &older)?.1 == copy);
        Ok(())
    }

    #[test]
    fn long_history_shrinks_deterministically_and_keeps_review() -> Result<()> {
        let a = base()?;
        let mut doc = load(&a.bytes)?;
        for _ in 0..CHECKPOINT_CHANGES {
            mark(&mut doc, Folder::Archive, false)?;
            doc.commit_with(CommitOptions::default().with_message(DraftId::default().to_string()));
        }
        let bytes = doc.save();
        let checkpoint = finish(&mut doc)?;
        ensure!(checkpoint.draft == a.draft && checkpoint.bytes.len() < bytes.len());
        ensure!(checkpoint == merge(None, None, Some(&bytes), None)?);
        let fresh = load(&checkpoint.bytes)?;
        ensure!(fresh.stats().num_changes == 2);
        ensure!(marker(&fresh)?.covered.len() == ANCESTORS);
        mark(&mut doc, Folder::Inbox, true)?;
        let pending = finish(&mut doc)?;
        ensure!(pending.conflict && marker(&load(&pending.bytes)?)?.generation == 0);
        Ok(())
    }

    #[test]
    fn replacement_checkpoint_and_oversized_document_are_rejected() -> Result<()> {
        let mut doc = load(&base()?.bytes)?;
        doc.put(ROOT, "checkpoint", "invalid")?;
        ensure!(load(&doc.save()).is_err());
        let err = load(&vec![0; MAX_DOCUMENT + 1])
            .err()
            .context("missing limit")?;
        ensure!(err.is::<HistoryLimit>());
        Ok(())
    }
}
