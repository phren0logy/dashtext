//! The only full-schema databases used here are synthetic, private fixtures.
use dashtext_core::Draft;
use dashtext_core::Folder;
use dashtext_core::Store;
use dashtext_core::Timestamp;
use dashtext_core::parse_tags;
use uuid::Uuid;

use super::*;

impl Peer {
    fn library(&self) -> Result<Store> {
        Ok(Store::open(&self.dir.path().join("pilot.db"))?)
    }

    fn offline_edit(&self, base: &Draft, body: &str, tag: &str, flag: bool) -> Result<Draft> {
        self.apply(base, |doc| {
            doc.update_text(&object(doc, "body")?, body)?;
            let tags = object(doc, "tags")?;
            for added in parse_tags(tag) {
                doc.put(&tags, added, true)?;
            }
            if flag != base.is_flagged() {
                doc.put(ROOT, "flagged", flag)?;
            }
            mark(doc, false)?;
            commit_change(doc)
        })
    }

    fn receive_into(&self, expected: &Draft, changes: &[Change]) -> Result<Draft> {
        self.apply(expected, |doc| {
            doc.apply_changes(changes.iter().cloned())?;
            Ok(changes.to_vec())
        })
    }

    fn apply(
        &self,
        expected: &Draft,
        prepare: impl FnOnce(&mut AutoCommit) -> Result<Vec<Change>>,
    ) -> Result<Draft> {
        let store = self.library()?;
        let id = expected.id();
        self.publish(
            |doc| {
                // BEGIN IMMEDIATE already holds the writer lock. Read the last
                // committed library snapshot before accepting a local or remote change.
                let current = store.draft(id)?.context("missing draft")?;
                ensure!(current.folder() == Folder::Inbox, "unexpected local move");
                let prior = project(doc)?;
                ensure!(
                    prior.folder == "inbox"
                        && prior.text == current.content()
                        && prior.tags.iter().eq(current.tags())
                        && flagged(doc)? == current.is_flagged(),
                    "unpublished local edit"
                );
                prepare(doc)
            },
            |tx, doc| materialize(tx, doc, &store, expected),
        )?;
        store.draft(id)?.context("missing draft after commit")
    }
}

fn flagged(doc: &AutoCommit) -> Result<bool> {
    let (value, _) = doc.get(ROOT, "flagged")?.context("missing flag")?;
    value.as_bool().context("invalid flag")
}

// The public Store setters commit individually. Reproduce their updates inside
// the journal's transaction on this synthetic copy, including save_revision.
fn materialize(tx: &Connection, doc: &AutoCommit, store: &Store, expected: &Draft) -> Result<()> {
    let id = expected.id();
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
    // Automerge exposes only integrated changes here. A pending receipt
    // still survives reopening the journal and replaying its dependencies.
    let view = project(doc)?;
    ensure!(view.folder == "inbox", "resolve folder first");
    let flag = flagged(doc)?;
    let tags = view.tags.into_iter().collect::<Vec<_>>();
    ensure!(parse_tags(&tags.join(",")) == tags, "invalid tags");
    let current = store.draft(id)?.context("missing draft")?;
    if current.content() == view.text && current.tags() == tags && current.is_flagged() == flag {
        return Ok(());
    }
    ensure!(&current == expected, "unpublished local edit");
    let key = id.to_string();
    tx.execute(
        "UPDATE drafts SET content=?2, flagged=?3,
             modified_at=CASE WHEN content != ?2 THEN ?4 ELSE modified_at END
             WHERE id=?1",
        params![key, view.text, flag, Timestamp::now().as_millis()],
    )?;
    if current.tags() != tags {
        tx.execute("DELETE FROM draft_tags WHERE draft_id=?1", [&key])?;
        for tag in tags {
            tx.execute(
                "INSERT INTO draft_tags(draft_id,tag) VALUES(?1,?2)",
                params![key, tag],
            )?;
        }
    }
    Ok(())
}

fn copies(backup: &std::path::Path, base: &Draft) -> Result<(Peer, Peer, Vec<ChangeHash>)> {
    let report = Store::verify_library(backup)?;
    let collection = Uuid::now_v7().to_string();
    let (a, b, heads) = pair_with(
        |peer| {
            assert_eq!(
                Store::backup_library(backup, &peer.dir.path().join("pilot.db"))?,
                report
            );
            Ok(())
        },
        base.content(),
        |doc, tags| {
            doc.put(ROOT, "collection", collection.as_str())?;
            doc.put(ROOT, "draft_id", base.id().to_string())?;
            doc.put(ROOT, "flagged", base.is_flagged())?;
            for name in base.tags() {
                doc.put(&tags, name.as_str(), true)?;
            }
            Ok(())
        },
    )?;
    for peer in [&a, &b] {
        // Restoring a database alone does not identify a sync collection.
        assert!(peer.receive_into(base, &[]).is_err());
        peer.library()?
            .set_setting("pilot.collection", &Uuid::now_v7().to_string())?;
        assert!(peer.receive_into(base, &[]).is_err());
        peer.library()?
            .set_setting("pilot.collection", &collection)?;
        assert_eq!(peer.receive_into(base, &[])?, *base);
    }
    Ok((a, b, heads))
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
    let (a, b, heads) = copies(&backup, &base)?;
    let left = a.offline_edit(&base, "☕ Café", "Food", true)?;
    let right = b.offline_edit(&base, "Café tomorrow", "Travel / Plans", false)?;
    let from_a = a.read()?.get_changes(&heads);
    let from_b = b.read()?.get_changes(&heads);
    for (peer, local, incoming) in [(&a, &left, &from_b), (&b, &right, &from_a)] {
        let before = peer.read()?.get_heads();
        assert!(peer.receive_into(&other, incoming).is_err());
        assert!(peer.receive_into(&base, incoming).is_err());
        assert_eq!(peer.read()?.get_heads(), before);
        assert_eq!(peer.library()?.draft(id)?.as_ref(), Some(local));
        let merged = peer.receive_into(local, incoming)?;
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
        assert_eq!(peer.receive_into(local, incoming)?, merged);
        let reopened = peer.library()?;
        assert_eq!(reopened.draft(id)?, Some(merged));
        assert_eq!(reopened.draft(other.id())?.as_ref(), Some(&other));
        assert_eq!(reopened.history(id)?, history);
        assert_eq!(reopened.inbox_count()?, 1);
        Store::verify_library(&peer.dir.path().join("pilot.db"))?;
    }
    assert_eq!(a.read()?.get_heads(), b.read()?.get_heads());
    assert_eq!(std::fs::read(&source)?, original);
    assert_eq!(std::fs::read(&backup)?, pristine);
    Ok(())
}

fn seeded() -> Result<(Peer, Peer, Draft, Vec<ChangeHash>)> {
    let fixture = tempfile::tempdir()?;
    let source = fixture.path().join("source.db");
    let base = Store::open(&source)?.create_tagged("Plan", Folder::Inbox, false, "travel")?;
    let (a, b, heads) = copies(&source, &base)?;
    Ok((a, b, base, heads))
}

#[test]
fn local_and_remote_failures_after_revision_and_tag_writes_leave_no_partial_state() -> Result<()> {
    let (a, b, base, heads) = seeded()?;
    let id = base.id();
    for peer in [&a, &b] {
        // Fail on the final tag, after the receipt, revision, body, flag and
        // first tag have already been written. Reopen every database on retry.
        peer.open()?.execute_batch(
            "CREATE TRIGGER interrupt AFTER INSERT ON draft_tags WHEN NEW.tag='work'
             BEGIN SELECT RAISE(ROLLBACK, 'interrupted projection'); END;",
        )?;
        let edit = || {
            if peer.actor == a.actor {
                peer.offline_edit(&base, "Plan tomorrow", "Work", true)
            } else {
                peer.receive_into(&base, &a.read()?.get_changes(&heads))
            }
        };
        assert!(format!("{:#}", edit().unwrap_err()).contains("interrupted projection"));
        assert_eq!(peer.read()?.get_heads(), heads);
        assert_eq!(peer.view()?.text, base.content());
        assert_eq!(peer.library()?.draft(id)?.as_ref(), Some(&base));
        assert!(peer.library()?.history(id)?.is_empty());
        peer.open()?.execute_batch("DROP TRIGGER interrupt")?;
        let changed = edit()?;
        assert_eq!(changed.content(), "Plan tomorrow");
        assert_eq!(changed.tags(), ["travel", "work"]);
        assert!(changed.is_flagged());
        assert_eq!(peer.library()?.history(id)?.len(), 1);
    }
    // Losing the acknowledgement after a successful commit must be harmless.
    let committed = b.library()?.draft(id)?.unwrap();
    assert_eq!(
        b.receive_into(&base, &a.read()?.get_changes(&heads))?,
        committed
    );
    assert_eq!(b.library()?.history(id)?.len(), 1);
    assert_eq!(a.read()?.get_heads(), b.read()?.get_heads());
    Ok(())
}

#[test]
fn pending_receipts_survive_reopen_without_overwriting_an_unpublished_edit() -> Result<()> {
    let (a, b, base, heads) = seeded()?;
    let first = a.offline_edit(&base, "Plan tomorrow", "work", false)?;
    let delta = a.read()?.get_changes(&heads);
    let intermediate = a.read()?.get_heads();
    let last = a.offline_edit(&first, "Plan tomorrow at noon", "food", true)?;
    let later = a.read()?.get_changes(&intermediate);
    assert_eq!(b.receive_into(&base, &later)?, base);
    assert_eq!(b.read()?.get_missing_deps(&[]), intermediate);
    assert!(b.library()?.history(base.id())?.is_empty());

    // A separate editor wrote to the library while this receiver was down.
    // Even passing the newest local snapshot must not bypass the journal guard.
    let external = b.library()?.set_tags(base.id(), "travel,private")?;
    assert!(b.receive_into(&external, &delta).is_err());
    assert_eq!(b.library()?.draft(base.id())?, Some(external));
    assert_eq!(b.read()?.get_missing_deps(&[]), intermediate);
    b.library()?.set_tags(base.id(), "travel")?;
    let merged = b.receive_into(&base, &delta)?;
    assert_eq!(merged.content(), last.content());
    assert_eq!(merged.tags(), last.tags());
    assert!(merged.is_flagged());
    assert!(b.read()?.get_missing_deps(&[]).is_empty());
    assert_eq!(a.read()?.get_heads(), b.read()?.get_heads());
    assert_eq!(b.library()?.history(base.id())?.len(), 1);
    Ok(())
}

// On Unix, TMPDIR contains all of the child's disposable files, so the
// parent can reopen the surviving receiver and own cleanup after abrupt exit.
#[cfg(unix)]
#[test]
fn interrupted_writer_leaves_no_visible_receipt_or_projection() -> Result<()> {
    const CHILD: &str = "DASHTEXT_TEST_EXIT_BEFORE_COMMIT";
    if std::env::var_os(CHILD).is_some() {
        let (a, b, base, heads) = seeded()?;
        a.offline_edit(&base, "Interrupted", "work", true)?;
        let changes = a.read()?.get_changes(&heads);
        drop(a);
        let store = b.library()?;
        return b.publish(
            |doc| {
                doc.apply_changes(changes.iter().cloned())?;
                Ok(changes)
            },
            |tx, doc| {
                materialize(tx, doc, &store, &base)?;
                // Spill dirty pages to the WAL and exit without closing any
                // connections or allowing Transaction::drop to roll back.
                tx.cache_flush()?;
                std::process::exit(73)
            },
        );
    }
    let sandbox = tempfile::tempdir()?;
    let child = std::process::Command::new(std::env::current_exe()?)
        .env("TMPDIR", sandbox.path())
        .env(CHILD, "1")
        .args([
            "--exact",
            "library::interrupted_writer_leaves_no_visible_receipt_or_projection",
        ])
        .output()?;
    assert_eq!(child.status.code(), Some(73), "{child:?}");
    let mut dirs = std::fs::read_dir(sandbox.path())?;
    let path = dirs
        .next()
        .context("missing interrupted receiver")??
        .path()
        .join("pilot.db");
    assert!(dirs.next().is_none());
    assert!(path.with_file_name("pilot.db-wal").metadata()?.len() > 0);
    let db = Connection::open(&path)?;
    let count = |query| db.query_row(query, [], |r| r.get::<_, i64>(0));
    assert_eq!(count("SELECT count(*) FROM log")?, 1);
    assert_eq!(count("SELECT count(*) FROM draft WHERE body='Plan'")?, 1);
    assert_eq!(
        count("SELECT count(*) FROM drafts WHERE content='Plan' AND flagged=0")?,
        1
    );
    assert_eq!(count("SELECT count(*) FROM revisions")?, 0);
    assert_eq!(
        count("SELECT count(*) FROM draft_tags WHERE tag='work'")?,
        0
    );
    assert_eq!(
        count("SELECT count(*) FROM draft_tags WHERE tag='travel'")?,
        1
    );
    Store::verify_library(&path)?;
    Ok(())
}
