//! The only full-schema databases used here are synthetic, private fixtures.
use dashtext_core::Draft;
use dashtext_core::Folder;
use dashtext_core::Store;
use uuid::Uuid;

use super::*;

impl Peer {
    fn library(&self) -> Result<Store> {
        Ok(Store::open(&self.dir.path().join("library.db"))?)
    }

    fn offline_edit(&self, base: &Draft, body: &str, tag: &str, flag: bool) -> Result<Draft> {
        let store = self.library()?;
        let id = base.id();
        let saved = store.save_edit(id, base.content(), body)?;
        ensure!(saved.id() == id, "local conflict");
        store.set_tags(id, &format!("{},{}", saved.tags().join(","), tag))?;
        let changed = store.set_flagged(id, flag)?;
        // Replicate the values read back from the store, including normalized tags.
        self.write(|doc| {
            doc.update_text(&object(doc, "body")?, changed.content())?;
            let tags = object(doc, "tags")?;
            for added in changed.tags().iter().filter(|s| !base.tags().contains(s)) {
                doc.put(&tags, added.as_str(), true)?;
            }
            if changed.is_flagged() != base.is_flagged() {
                doc.put(ROOT, "flagged", changed.is_flagged())?;
            }
            mark(doc, false)
        })?;
        Ok(changed)
    }

    // Single-writer test fixture. Do not project Trash conflicts or overwrite
    // an edit made after this peer recorded its last local change.
    fn materialize(&self, expected: &Draft) -> Result<Draft> {
        let doc = self.read()?;
        let id = expected.id();
        let store = self.library()?;
        let enrollment = store.setting("pilot.collection")?.context("not enrolled")?;
        let (collection, _) = doc.get(ROOT, "collection")?.context("missing collection")?;
        ensure!(
            collection.as_str() == Some(enrollment.as_str()),
            "wrong collection"
        );
        let (identity, _) = doc.get(ROOT, "draft_id")?.context("missing identity")?;
        ensure!(
            identity.as_str() == Some(id.to_string().as_str()),
            "wrong draft"
        );
        ensure!(doc.get_missing_deps(&[]).is_empty(), "missing changes");
        let view = project(&doc)?;
        ensure!(view.folder == "inbox", "resolve folder first");
        let (value, _) = doc.get(ROOT, "flagged")?.context("missing flag")?;
        let flag = value.as_bool().context("invalid flag")?;
        let tags = view.tags.into_iter().collect::<Vec<_>>();
        let current = store.draft(id)?.context("missing draft")?;
        ensure!(current.folder() == Folder::Inbox, "unexpected local move");
        if current.content() == view.text && current.tags() == tags && current.is_flagged() == flag
        {
            return Ok(current);
        }
        ensure!(&current == expected, "unpublished local edit");
        let saved = store.save_edit(id, current.content(), &view.text)?;
        ensure!(saved.id() == id, "local conflict");
        store.set_tags(id, &tags.join(","))?;
        Ok(store.set_flagged(id, flag)?)
    }
}

#[test]
fn verified_library_copies_converge_without_rewriting_source_or_history_on_retry() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let source = fixture.path().join("source.db");
    let backup = fixture.path().join("backup.db");
    let (base, other) = {
        let store = Store::open(&source)?;
        store.default_workspace()?;
        let draft = store.create_tagged("Outline", Folder::Inbox, false, "travel")?;
        let base = store.save_edit(draft.id(), draft.content(), "Café")?;
        let other = store.create_tagged("Other", Folder::Archive, true, "private")?;
        (base, other)
    };
    let id = base.id();
    let original = std::fs::read(&source)?;
    let report = Store::backup_library(&source, &backup)?;
    assert_eq!(Store::verify_library(&backup)?, report);
    let pristine = std::fs::read(&backup)?;
    let collection = Uuid::now_v7().to_string();
    let (a, b, heads) = pair_with(base.content(), |doc, tags| {
        doc.put(ROOT, "collection", collection.as_str())?;
        doc.put(ROOT, "draft_id", id.to_string())?;
        doc.put(ROOT, "flagged", base.is_flagged())?;
        for name in base.tags() {
            doc.put(&tags, name.as_str(), true)?;
        }
        Ok(())
    })?;
    for peer in [&a, &b] {
        assert_eq!(
            Store::backup_library(&backup, &peer.dir.path().join("library.db"))?,
            report
        );
        // A backup alone is not enrollment. Even a matching draft UUID
        // cannot authorize projection into another collection.
        assert!(peer.materialize(&base).is_err());
        peer.library()?
            .set_setting("pilot.collection", &Uuid::now_v7().to_string())?;
        assert!(peer.materialize(&base).is_err());
        peer.library()?
            .set_setting("pilot.collection", &collection)?;
        assert_eq!(peer.materialize(&base)?, base);
    }
    let left = a.offline_edit(&base, "☕ Café", "Food", true)?;
    let right = b.offline_edit(&base, "Café tomorrow", "Travel / Plans", false)?;
    let from_a = a.read()?.get_changes(&heads);
    let from_b = b.read()?.get_changes(&heads);
    for (peer, local, incoming) in [(&a, &left, &from_b), (&b, &right, &from_a)] {
        peer.receive(incoming)?;
        assert!(peer.materialize(&other).is_err());
        assert!(peer.materialize(&base).is_err());
        assert_eq!(peer.library()?.draft(id)?.as_ref(), Some(local));
        let merged = peer.materialize(local)?;
        assert_eq!(merged.id(), id);
        assert_eq!(merged.created_at(), base.created_at());
        assert_eq!(merged.folder(), Folder::Inbox);
        assert!(merged.is_flagged());
        assert_eq!(merged.content(), "☕ Café tomorrow");
        assert_eq!(merged.tags(), ["food", "travel", "travel/plans"]);
        let history = peer.library()?.history(id)?;
        assert_eq!(
            history.iter().map(|r| r.2.as_str()).collect::<Vec<_>>(),
            [local.content(), "Café", "Outline"]
        );
        peer.receive(incoming)?;
        assert_eq!(peer.materialize(local)?, merged);
        let reopened = peer.library()?;
        assert_eq!(reopened.draft(id)?, Some(merged));
        assert_eq!(reopened.draft(other.id())?.as_ref(), Some(&other));
        assert_eq!(reopened.history(id)?, history);
        assert_eq!(reopened.inbox_count()?, 1);
        Store::verify_library(&peer.dir.path().join("library.db"))?;
    }
    assert_eq!(a.read()?.get_heads(), b.read()?.get_heads());
    assert_eq!(std::fs::read(&source)?, original);
    assert_eq!(std::fs::read(&backup)?, pristine);
    Ok(())
}
