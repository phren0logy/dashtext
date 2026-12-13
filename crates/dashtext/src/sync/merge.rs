//! One Automerge document per draft. The caller owns the `SQLite` transaction.
//! A saved projection is the base for local edits, never a replacement for them.
mod checkpoint;
use anyhow::Context;
use anyhow::Result;
use anyhow::ensure;
use automerge::ActorId;
use automerge::AutoCommit;
use automerge::ChangeHash;
use automerge::ObjId;
use automerge::ObjType;
use automerge::ROOT;
use automerge::ReadDoc;
use automerge::Span;
use automerge::Value;
use automerge::transaction::Transactable;
pub use checkpoint::HistoryLimit;
pub use checkpoint::MAX_DOCUMENT;
pub use checkpoint::recover;
use dashtext_core::DraftId;
use dashtext_core::Folder;
use dashtext_core::SyncDraft;
use dashtext_core::SyncState;
use dashtext_core::parse_tags;
use sha2::Digest;
use sha2::Sha256;

fn canonical(draft: &SyncDraft) -> Result<()> {
    ensure!(!draft.id.as_uuid().is_nil(), "missing draft UUID");
    ensure!(
        parse_tags(&draft.tags.join(",")) == draft.tags,
        "invalid draft tags"
    );
    Ok(())
}

// Seeding the same backup independently must create the same text operations.
// Different initial metadata is a second change so it can merge separately.
// Only seed changes use deterministic actors. Future edits get fresh actors.
fn seed(draft: &SyncDraft, checkpoint: Option<&str>, pending: bool) -> Result<AutoCommit> {
    let mut doc = AutoCommit::new().with_actor(ActorId::from(draft.id.as_uuid().as_bytes()));
    doc.put(ROOT, "id", draft.id.to_string())?;
    let body = doc.put_object(ROOT, "body", ObjType::Text)?;
    doc.splice_text(&body, 0, 0, &draft.content)?;
    let tags = doc.put_object(ROOT, "tags", ObjType::Map)?;
    doc.put(ROOT, "flagged", false)?;
    doc.put(ROOT, "archived", false)?;
    if let Some(marker) = checkpoint {
        doc.put(ROOT, "checkpoint", marker)?;
    }
    doc.commit();

    let metadata = serde_json::to_vec(&(
        &draft.tags,
        draft.flagged,
        draft.folder == Folder::Archive,
        draft.folder == Folder::Trash,
    ))?;
    let mut actor = Sha256::new().chain_update(metadata);
    if pending {
        actor.update(b"review");
    }
    doc.set_actor(ActorId::from(actor.finalize().as_slice()));
    for tag in &draft.tags {
        doc.put(&tags, tag.as_str(), true)?;
    }
    if draft.flagged {
        doc.put(ROOT, "flagged", true)?;
    }
    if draft.folder == Folder::Archive {
        doc.put(ROOT, "archived", true)?;
    }
    mark(&mut doc, draft.folder, pending)?;
    doc.set_actor(ActorId::random());
    Ok(doc)
}

// A new map is necessary even for two consecutive edits to an Inbox draft.
// Repeated writes of the same scalar can be elided by Automerge.
fn mark(doc: &mut AutoCommit, folder: Folder, pending: bool) -> Result<()> {
    let marker = doc.put_object(ROOT, "position", ObjType::Map)?;
    let state = if pending {
        "review"
    } else if folder == Folder::Trash {
        "trash"
    } else {
        "live"
    };
    doc.put(marker, "state", state)?;
    Ok(())
}

fn object(doc: &AutoCommit, key: &str, kind: ObjType) -> Result<ObjId> {
    let values = doc.get_all(ROOT, key)?;
    let [(Value::Object(actual), id)] = values.as_slice() else {
        anyhow::bail!("missing or ambiguous draft field {key}")
    };
    ensure!(kind == *actual, "invalid draft field {key}");
    Ok(id.clone())
}

fn boolean(doc: &AutoCommit, key: &str) -> Result<bool> {
    ensure!(
        doc.get_all(ROOT, key)?
            .iter()
            .all(|(v, _)| v.as_bool().is_some()),
        "invalid {key}"
    );
    doc.get(ROOT, key)?
        .and_then(|(value, _)| value.as_bool())
        .context("missing boolean")
}

fn project(doc: &AutoCommit) -> Result<(SyncDraft, bool)> {
    ensure!(
        doc.length(ROOT) == 6 + usize::from(doc.get(ROOT, "checkpoint")?.is_some()),
        "invalid draft fields"
    );
    let ids = doc.get_all(ROOT, "id")?;
    let [(value, _)] = ids.as_slice() else {
        anyhow::bail!("missing or ambiguous draft UUID")
    };
    let id = value
        .as_str()
        .context("invalid draft UUID")?
        .parse::<DraftId>()?;
    let body = object(doc, "body", ObjType::Text)?;
    ensure!(
        doc.spans(&body)?
            .all(|s| matches!(s, Span::Text { marks: None, .. })),
        "expected plain text"
    );
    let tag_map = object(doc, "tags", ObjType::Map)?;
    let mut tags = Vec::new();
    for tag in doc.keys(&tag_map) {
        ensure!(
            doc.get_all(&tag_map, tag.as_str())?
                .iter()
                .all(|(v, _)| v.as_bool() == Some(true)),
            "invalid tag"
        );
        tags.push(tag);
    }
    tags.sort();
    let (mut live, mut trash) = (false, false);
    for (value, pos) in doc.get_all(ROOT, "position")? {
        ensure!(
            value == Value::map() && doc.length(&pos) == 1,
            "invalid position"
        );
        let positions = doc.get_all(&pos, "state")?;
        let [(v, _)] = positions.as_slice() else {
            anyhow::bail!("missing or ambiguous position")
        };
        match v.as_str() {
            Some("live") => live = true,
            Some("trash") => trash = true,
            Some("review") => (live, trash) = (true, true),
            _ => anyhow::bail!("invalid position"),
        }
    }
    ensure!(live || trash, "missing position");
    let archived = boolean(doc, "archived")?;
    let folder = if !live {
        Folder::Trash
    } else if archived && !trash {
        Folder::Archive
    } else {
        Folder::Inbox
    };
    let draft = SyncDraft {
        id,
        content: doc.text(&body)?,
        tags,
        flagged: boolean(doc, "flagged")?,
        folder,
    };
    canonical(&draft)?;
    Ok((draft, live && trash))
}

fn edit(doc: &mut AutoCommit, base: &SyncState, draft: &SyncDraft) -> Result<()> {
    ensure!(draft.id == base.draft.id, "local draft UUID changed");
    if draft == &base.draft {
        return Ok(());
    }
    ensure!(
        !base.conflict || draft.folder == Folder::Inbox,
        "resolve Trash conflict first"
    );
    if base.draft.content != draft.content {
        let body = object(doc, "body", ObjType::Text)?;
        doc.update_text(&body, &draft.content)?;
    }
    let tags = object(doc, "tags", ObjType::Map)?;
    for tag in &base.draft.tags {
        if draft.tags.binary_search(tag).is_err() {
            doc.delete(&tags, tag.as_str())?;
        }
    }
    for tag in &draft.tags {
        if base.draft.tags.binary_search(tag).is_err() {
            doc.put(&tags, tag.as_str(), true)?;
        }
    }
    if draft.flagged != base.draft.flagged {
        doc.put(ROOT, "flagged", draft.flagged)?;
    }
    if draft.folder != base.draft.folder && draft.folder != Folder::Trash {
        doc.put(ROOT, "archived", draft.folder == Folder::Archive)?;
    }
    // When editing a pending draft, a concurrent decision on a peer did not
    // see this new edit. Preserve review until a decision includes both.
    mark(doc, draft.folder, base.conflict)?;
    Ok(())
}

fn origin(doc: &mut AutoCommit) -> Result<ChangeHash> {
    let mut roots = doc
        .get_changes_meta(&[])
        .into_iter()
        .filter(|m| m.deps.is_empty());
    let first = roots.next().context("missing draft history")?;
    ensure!(roots.next().is_none(), "ambiguous draft history");
    Ok(first.hash)
}

fn load(bytes: &[u8]) -> Result<AutoCommit> {
    ensure!(bytes.len() <= MAX_DOCUMENT, HistoryLimit);
    let mut doc = AutoCommit::load(bytes)?;
    ensure!(
        doc.get_missing_deps(&[]).is_empty(),
        "incomplete draft history"
    );
    let root = origin(&mut doc)?;
    checkpoint::validate(&doc, root)?;
    // Body and tags are edited in place. Replacing either object would
    // silently detach edits made on another replica of the original.
    for key in ["id", "body", "tags"] {
        let original = doc
            .get_at(ROOT, key, &[root])?
            .context("missing original draft field")?;
        ensure!(
            doc.get(ROOT, key)?.as_ref() == Some(&original),
            "replaced draft field {key}"
        );
    }
    Ok(doc)
}

// Automerge's binary format can reflect the order in which changes arrived.
// Choose the same ordering on both sides so the byte-hash exchange goes quiet.
// A replay must keep the descendant. Equal graphs from different three-way
// merge paths converge to the same bytes via a deterministic tie-break.
fn reconcile(doc: &mut AutoCommit, other: &mut AutoCommit) -> Result<()> {
    let ours = doc.get_heads();
    let theirs = other.get_heads();
    if ours == theirs {
        if other.save() < doc.save() {
            std::mem::swap(doc, other);
        }
    } else if theirs
        .iter()
        .all(|h| doc.document().get_change_meta_by_hash(h).is_some())
    {
        return Ok(());
    } else if ours
        .iter()
        .all(|h| other.document().get_change_meta_by_hash(h).is_some())
    {
        std::mem::swap(doc, other);
    } else {
        if theirs < ours {
            std::mem::swap(doc, other);
        }
        doc.merge(other)?;
    }
    Ok(())
}

pub fn merge(
    local: Option<&SyncDraft>,
    saved: Option<&SyncState>,
    incoming: Option<&[u8]>,
    resolution: Option<Folder>,
) -> Result<SyncState> {
    if let Some(draft) = local {
        canonical(draft)?;
    }
    let mut remote = incoming.map(load).transpose()?;
    let mut doc = match (local, saved) {
        (Some(current), Some(base)) => {
            let mut doc = load(&base.bytes)?;
            let (before, conflict) = project(&doc)?;
            ensure!(
                before == base.draft && conflict == base.conflict,
                "saved projection disagrees with history"
            );
            edit(&mut doc, base, current)?;
            doc
        }
        (Some(current), None) => seed(current, None, false)?,
        (None, None) => remote.take().context("missing draft")?,
        (None, Some(_)) => anyhow::bail!("local draft disappeared"),
    };
    if let Some(mut other) = remote {
        let (peer, _) = project(&other)?;
        ensure!(
            local.is_some_and(|d| d.id == peer.id),
            "remote draft UUID mismatch"
        );
        let before = doc.get_heads();
        if origin(&mut doc)? == origin(&mut other)? {
            reconcile(&mut doc, &mut other)?;
        } else if checkpoint::covers(&other, &mut doc)? {
            doc = other;
        } else {
            ensure!(
                checkpoint::covers(&doc, &mut other)?,
                "draft copies have no common origin"
            );
        }
        ensure!(
            resolution.is_none() || before == doc.get_heads(),
            "draft changed during review"
        );
    }
    if let Some(choice) = resolution {
        ensure!(
            saved.is_some_and(|s| s.conflict && Some(&s.draft) == local),
            "stale Trash review"
        );
        ensure!(choice != Folder::Archive, "choose Inbox or Trash");
        doc.put(ROOT, "archived", false)?;
        mark(&mut doc, choice, false)?;
    }
    checkpoint::finish(&mut doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> SyncDraft {
        SyncDraft {
            id: DraftId::default(),
            content: "Café".into(),
            tags: vec!["old".into()],
            folder: Folder::Inbox,
            flagged: false,
        }
    }

    fn initial() -> Result<SyncState> {
        merge(Some(&example()), None, None, None)
    }

    fn update(base: &SyncState, change: impl FnOnce(&mut SyncDraft)) -> Result<SyncState> {
        let mut local = base.draft.clone();
        change(&mut local);
        merge(Some(&local), Some(base), None, None)
    }

    fn combine(a: &SyncState, b: &SyncState) -> Result<SyncState> {
        merge(Some(&a.draft), Some(a), Some(&b.bytes), None)
    }

    #[test]
    fn same_uuid_and_text_seed_once_even_with_different_metadata() -> Result<()> {
        let a = initial()?;
        let mut second = a.draft.clone();
        ensure!(a.bytes == merge(Some(&second), None, None, None)?.bytes);
        second.tags = vec!["project/work".into()];
        second.flagged = true;
        let b = merge(Some(&second), None, None, None)?;
        let combined = combine(&a, &b)?;
        ensure!(combined.draft.content == "Café");
        ensure!(combined.draft.tags == ["old", "project/work"]);
        ensure!(combined.draft.flagged);
        ensure!(combined == combine(&b, &a)?);
        ensure!(combined == combine(&combined, &a)?);
        Ok(())
    }

    #[test]
    fn both_sides_merge_and_replay_without_losing_local_edits() -> Result<()> {
        let a = initial()?;
        let b = merge(None, None, Some(&a.bytes), None)?;
        let left = update(&a, |d| {
            d.content.insert_str(0, "☕ ");
            d.tags = vec!["home".into()];
            d.folder = Folder::Archive;
        })?;
        let right = update(&b, |d| {
            d.content.push_str(" tomorrow");
            d.tags.push("work".into());
            d.flagged = true;
        })?;
        let result = combine(&left, &right)?;
        ensure!(result.draft.content == "☕ Café tomorrow");
        ensure!(result.draft.tags == ["home", "work"]);
        ensure!(result.draft.folder == Folder::Archive);
        ensure!(result.draft.flagged);
        ensure!(!result.conflict);
        ensure!(result == combine(&right, &left)?);
        ensure!(
            result.draft == merge(Some(&right.draft), Some(&b), Some(&left.bytes), None)?.draft
        );
        ensure!(result == combine(&result, &right)?);
        let cleared = update(&result, |d| {
            d.folder = Folder::Inbox;
            d.flagged = false;
            d.tags.clear();
        })?;
        ensure!(cleared.draft.folder == Folder::Inbox);
        ensure!(cleared.draft.tags.is_empty() && !cleared.draft.flagged);
        Ok(())
    }

    #[test]
    fn trash_requires_review_and_stale_choices_are_rejected() -> Result<()> {
        let base = initial()?;
        let trash = update(&base, |d| d.folder = Folder::Trash)?;
        let live = update(&base, |d| d.content.push_str(" later"))?;
        let pending = combine(&trash, &live)?;
        ensure!(pending.conflict);
        ensure!(pending.draft == live.draft);
        ensure!(pending.draft == combine(&live, &trash)?.draft);
        let newer = update(&pending, |d| d.content.push('!'))?;
        ensure!(newer.conflict);
        let decide =
            |choice, incoming| merge(Some(&pending.draft), Some(&pending), incoming, Some(choice));
        ensure!(decide(Folder::Trash, Some(&newer.bytes)).is_err());
        let keep = decide(Folder::Trash, None)?;
        let restore = decide(Folder::Inbox, None)?;
        for (state, folder) in [(&keep, Folder::Trash), (&restore, Folder::Inbox)] {
            ensure!(!state.conflict);
            ensure!(state.draft.folder == folder);
            ensure!(state.draft.content == "Café later");
            ensure!(state == &combine(state, &trash)?);
        }
        ensure!(combine(&restore, &keep)?.conflict);
        ensure!(combine(&keep, &newer)?.conflict);
        Ok(())
    }

    #[test]
    fn three_way_delivery_stops_resending_after_convergence() -> Result<()> {
        let base = initial()?;
        let a = update(&base, |d| d.content.push('!'))?;
        let b = update(&base, |d| d.flagged = true)?;
        let c = update(&base, |d| d.tags.clear())?;
        let one = combine(&combine(&a, &b)?, &c)?;
        let two = combine(&combine(&c, &a)?, &b)?;
        let agreed = combine(&one, &two)?;
        ensure!(agreed == combine(&two, &one)?);
        ensure!(agreed == combine(&agreed, &b)?);
        ensure!(agreed == combine(&agreed, &agreed)?);
        Ok(())
    }

    #[test]
    fn reject_unrelated_corrupt_and_ambiguous_documents() -> Result<()> {
        let a = initial()?;
        ensure!(merge(None, None, Some(&a.bytes), None)?.draft == a.draft);
        ensure!(combine(&a, &initial()?).is_err());
        let mut local = a.draft.clone();
        local.content = "Different before sync".into();
        ensure!(merge(Some(&local), None, Some(&a.bytes), None).is_err());
        ensure!(merge(None, Some(&a), None, None).is_err());
        ensure!(merge(None, None, Some(b"corrupt"), None).is_err());
        let mut invalid = load(&a.bytes)?;
        invalid.put(ROOT, "flagged", "not a bool")?;
        ensure!(merge(None, None, Some(&invalid.save()), None).is_err());
        let mut invalid = load(&a.bytes)?;
        let tags = object(&invalid, "tags", ObjType::Map)?;
        invalid.put(tags, "Uppercase", true)?;
        ensure!(merge(None, None, Some(&invalid.save()), None).is_err());
        let mut invalid = load(&a.bytes)?;
        invalid.put(ROOT, "id", DraftId::default().to_string())?;
        ensure!(merge(None, None, Some(&invalid.save()), None).is_err());
        let mut invalid = a.clone();
        invalid.draft.flagged = true;
        ensure!(combine(&invalid, &a).is_err());
        Ok(())
    }
}
