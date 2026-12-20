//! Optional, per-library sync storage. The application owns the document format
//! and merge policy. A sync writer commits the document and its projection in
//! the same transaction. Local edits remain detectable by comparison on reopen.

use rusqlite::TransactionBehavior;
use rusqlite::params;

use super::Result;
use super::Store;
use super::StoreError;
use super::TAGS;
use super::parse_tags;
use crate::Draft;
use crate::DraftId;
use crate::Folder;
use crate::Timestamp;

/// Only fields shared between devices. Access times, source and history are local.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncDraft {
    pub id: DraftId,
    pub content: String,
    pub tags: Vec<String>,
    pub flagged: bool,
    pub folder: Folder,
}

impl From<Draft> for SyncDraft {
    fn from(draft: Draft) -> Self {
        Self {
            id: draft.id,
            content: draft.content,
            tags: draft.tags,
            flagged: draft.flagged,
            folder: draft.folder,
        }
    }
}

/// The last integrated projection can differ from today's local draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncState {
    pub draft: SyncDraft,
    pub bytes: Vec<u8>,
    pub conflict: bool,
}

impl Store {
    /// Call on a dedicated sync connection before its first exchange.
    /// Regular opens neither create this table nor change their durability setting.
    pub fn sync_init(&self) -> Result<()> {
        self.conn.pragma_update(None, "synchronous", "FULL")?;
        // Quick Capture can open while a CLI import holds the WAL writer lock.
        // Only take that lock to install or repair missing sync objects.
        if self.conn.query_row(
            "SELECT count(*) = 5 FROM sqlite_schema
             WHERE (type='table' AND name IN ('draft_sync','draft_tombstones'))
                OR (type='trigger' AND tbl_name='drafts' AND name IN
                    ('protect_synced_draft','protect_sync_review','prevent_resurrection'))",
            [],
            |row| row.get::<_, bool>(0),
        )? {
            return Ok(());
        }
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS draft_sync (
                draft_id TEXT PRIMARY KEY REFERENCES drafts(id) ON DELETE RESTRICT,
                content TEXT NOT NULL,
                tags TEXT NOT NULL,
                flagged INTEGER NOT NULL CHECK(flagged IN (0,1)),
                folder TEXT NOT NULL CHECK(folder IN ('inbox','archive','trash')),
                document BLOB NOT NULL CHECK(length(document)>0),
                conflict INTEGER NOT NULL CHECK(conflict IN (0,1))
            ) STRICT;
            CREATE TRIGGER IF NOT EXISTS protect_synced_draft BEFORE DELETE ON drafts
            WHEN EXISTS (SELECT 1 FROM draft_sync WHERE draft_id=OLD.id) BEGIN
                SELECT RAISE(ABORT, 'Permanent deletion is disabled for synced drafts.');
            END;
            CREATE TRIGGER IF NOT EXISTS protect_sync_review BEFORE UPDATE OF folder ON drafts
            WHEN NEW.folder != OLD.folder AND EXISTS (
                SELECT 1 FROM draft_sync WHERE draft_id=OLD.id AND conflict=1
            ) BEGIN
                SELECT RAISE(ABORT, 'Review this draft in sync settings before moving it.');
            END;",
        )?;
        self.ensure_tombstones()?;
        tx.commit()?;
        Ok(())
    }

    /// Read the current local drafts, including Trash, in stable identity order.
    pub fn sync_drafts(&self) -> Result<Vec<SyncDraft>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {}, {TAGS} FROM drafts ORDER BY id",
            super::DRAFT_COLUMNS
        ))?;
        let rows = statement.query_map([], super::draft_from_row)?;
        rows.map(|row| Ok(row??.into())).collect()
    }

    /// Avoid loading every draft body and document just to populate the review list.
    pub fn sync_conflicts(&self) -> Result<Vec<DraftId>> {
        let mut query = self
            .conn
            .prepare("SELECT draft_id FROM draft_sync WHERE conflict=1 ORDER BY draft_id")?;
        let rows = query.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|id| {
            id?.parse()
                .map_err(|_invalid_id| StoreError::Corrupt("invalid sync ID".into()))
        })
        .collect()
    }

    pub fn sync_draft(&self, id: DraftId) -> Result<Option<SyncDraft>> {
        Ok(self.draft(id)?.map(Into::into))
    }

    /// Recover the last synced snapshot without hiding newer local changes.
    pub fn sync_state(&self, id: DraftId) -> Result<Option<SyncState>> {
        let mut query = self.conn.prepare_cached(
            "SELECT content,tags,flagged,folder,document,conflict FROM draft_sync WHERE draft_id=?1",
        )?;
        let mut rows = query.query([id.to_string()])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let folder: String = row.get(3)?;
        let tags: String = row.get(1)?;
        Ok(Some(SyncState {
            draft: SyncDraft {
                id,
                content: row.get(0)?,
                tags: serde_json::from_str(&tags)
                    .map_err(|e| StoreError::Corrupt(e.to_string()))?,
                flagged: row.get(2)?,
                folder: folder
                    .parse()
                    .map_err(|e| StoreError::Corrupt(format!("{e}")))?,
            },
            bytes: row.get(4)?,
            conflict: row.get(5)?,
        }))
    }

    /// Compare both inputs under the writer lock. Passing `None` asserts that
    /// the corresponding row is absent. On conflict, reread both and merge again.
    /// New local edits and concurrent sync progress must never be overwritten.
    pub fn sync_apply(
        &mut self,
        expected: Option<&SyncDraft>,
        previous: Option<&SyncState>,
        next: &SyncState,
    ) -> Result<()> {
        let draft = &next.draft;
        let id = draft.id;
        let tags = draft.tags.join(",");
        if next.bytes.is_empty() || parse_tags(&tags) != draft.tags {
            return Err(StoreError::InvalidOperation(
                "Invalid sync document or tags.",
            ));
        }
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        if self.sync_is_deleted(id)?
            || self.sync_draft(id)?.as_ref() != expected
            || self.sync_state(id)?.as_ref() != previous
        {
            return Err(StoreError::SyncConflict(id));
        }

        // Only a checked resolution may move a pending draft. The transaction
        // restores its guard if any part of the projection or checkpoint fails.
        if previous.is_some_and(|s| s.conflict) && !next.conflict {
            tx.execute(
                "UPDATE draft_sync SET conflict=0 WHERE draft_id=?1",
                [id.to_string()],
            )?;
        }
        if expected != Some(draft) {
            self.project_sync(expected, draft, &tags)?;
        }
        if previous != Some(next) {
            tx.execute(
                "INSERT INTO draft_sync(draft_id,content,tags,flagged,folder,document,conflict)
                 VALUES (?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(draft_id) DO UPDATE SET content=excluded.content,tags=excluded.tags,
                   flagged=excluded.flagged,folder=excluded.folder,document=excluded.document,
                   conflict=excluded.conflict",
                params![
                    id.to_string(),
                    draft.content,
                    serde_json::to_string(&draft.tags)
                        .map_err(|e| StoreError::Corrupt(e.to_string()))?,
                    draft.flagged,
                    draft.folder.as_str(),
                    next.bytes,
                    next.conflict
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    fn project_sync(
        &self,
        current: Option<&SyncDraft>,
        next: &SyncDraft,
        tags: &str,
    ) -> Result<()> {
        if let Some(old) = current {
            if old.content != next.content {
                self.update_content(next.id, &next.content)?;
            }
            if old.folder != next.folder {
                self.move_to(next.id, next.folder)?;
            }
            if old.flagged != next.flagged {
                self.set_flagged(next.id, next.flagged)?;
            }
        } else {
            let now = Timestamp::now();
            self.insert(&Draft {
                id: next.id,
                content: next.content.clone(),
                source: None,
                source_url: None,
                folder: next.folder,
                flagged: next.flagged,
                tags: Vec::new(),
                created_at: now,
                modified_at: now,
                accessed_at: now,
                trashed_at: (next.folder == Folder::Trash).then_some(now),
            })?;
        }
        if current.map_or(!next.tags.is_empty(), |old| old.tags != next.tags) {
            self.replace_tags(next.id, tags)?;
        }
        Ok(())
    }
}

impl StoreError {
    /// Only the existing `protect_sync_review` trigger blocks a folder change
    /// for this reason. Keep other constraint and storage errors distinct.
    #[must_use]
    pub fn requires_move_review(&self) -> bool {
        matches!(self, Self::Sqlite(rusqlite::Error::SqliteFailure(code, Some(message)))
            if code.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER
                && message == "Review this draft in sync settings before moving it.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SyncState {
        SyncState {
            draft: SyncDraft {
                id: DraftId::new(),
                content: "Coffee ☕".into(),
                folder: Folder::Inbox,
                flagged: true,
                tags: vec!["trip".into(), "work/today".into()],
            },
            bytes: vec![1, 0, 2],
            conflict: false,
        }
    }

    #[test]
    fn blocked_trash_identifies_review_and_preserves_the_snapshot() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(&dir.path().join("library.db")).expect("library");
        store.sync_init().expect("sync");
        let mut pending = sample();
        pending.conflict = true;
        let id = pending.draft.id;
        store.sync_apply(None, None, &pending).expect("fixture");
        let error = store.move_to(id, Folder::Trash).expect_err("protected");
        assert!(error.requires_move_review());
        assert_eq!(store.sync_state(id).expect("state"), Some(pending));
        assert_eq!(
            store.existing_draft(id).expect("draft").folder(),
            Folder::Inbox
        );
        store
            .conn
            .execute_batch(
                "CREATE TEMP TRIGGER another BEFORE UPDATE OF folder ON drafts
            BEGIN SELECT RAISE(ABORT,'unrelated'); END;",
            )
            .expect("trigger");
        assert!(
            !store
                .move_to(id, Folder::Trash)
                .expect_err("unrelated")
                .requires_move_review()
        );
    }

    #[test]
    fn capture_startup_on_an_initialized_library_needs_no_writer_lock() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("library.db");
        let writer = Store::open(&path).expect("writer");
        writer.sync_init().expect("first launch");
        writer
            .set_setting("capture.buffer", "pending")
            .expect("stash");
        let _lock =
            rusqlite::Transaction::new_unchecked(&writer.conn, TransactionBehavior::Immediate)
                .expect("other process writing");

        let capture = Store::open(&path).expect("launch");
        capture
            .conn
            .busy_timeout(std::time::Duration::ZERO)
            .expect("no waiting");
        capture.sync_init().expect("reuse sync schema");
        assert_eq!(
            capture.purge_trash(Timestamp::now()).expect("nothing due"),
            0
        );
        assert_eq!(
            capture.setting("capture.buffer").expect("read").as_deref(),
            Some("pending")
        );
        assert_eq!(
            capture
                .conn
                .pragma_query_value(None, "synchronous", |row| row.get::<_, i64>(0))
                .expect("durability"),
            2
        );
    }

    #[test]
    fn sync_init_repairs_a_missing_deletion_guard() -> Result<()> {
        let store = Store::open_in_memory()?;
        store.sync_init()?;
        let remove_guard = "DROP TRIGGER prevent_resurrection";
        store.conn.execute_batch(remove_guard)?;
        store.sync_init()?;
        // DROP without IF EXISTS fails unless the guard was installed again.
        store.conn.execute_batch(remove_guard)?;
        Ok(())
    }

    #[test]
    fn sync_is_explicit_and_metadata_only_replay_leaves_history_untouched() {
        let mut store = Store::open_in_memory().expect("store");
        assert!(
            !store
                .conn
                .table_exists(None, "draft_sync")
                .expect("check table")
        );
        store.sync_init().expect("enable sync");
        store.sync_init().expect("enable sync");
        let initial = sample();
        let id = initial.draft.id;
        store.sync_apply(None, None, &initial).expect("apply state");
        let before = store.existing_draft(id).expect("existing draft");
        assert_eq!(
            store.sync_drafts().expect("snapshots"),
            std::slice::from_ref(&initial.draft)
        );
        let mut moved = initial.clone();
        moved.draft.folder = Folder::Trash;
        moved.draft.flagged = false;
        moved.draft.tags.clear();
        moved.bytes.push(3);
        store
            .sync_apply(Some(&initial.draft), Some(&initial), &moved)
            .expect("apply state");
        let after = store.existing_draft(id).expect("existing draft");
        assert!(after.trashed_at.is_some());
        assert_eq!(before.created_at(), after.created_at());
        assert_eq!(before.modified_at(), after.modified_at());
        assert_eq!(
            store.sync_drafts().expect("snapshots"),
            std::slice::from_ref(&moved.draft)
        );
        store
            .sync_apply(Some(&moved.draft), Some(&moved), &moved)
            .expect("apply state");
        assert_eq!(store.existing_draft(id).expect("existing draft"), after);
        assert!(store.history(id).expect("revisions").is_empty());
    }

    #[test]
    fn failed_checkpoint_rolls_back_projection_and_revision_then_retries() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("library.db");
        let mut store = Store::open(&path).expect("reopen store");
        store.sync_init().expect("enable sync");
        let initial = sample();
        let id = initial.draft.id;
        store.sync_apply(None, None, &initial).expect("apply state");
        let mut next = initial.clone();
        next.draft.content.push_str(" tomorrow");
        next.draft.tags = vec!["today".into()];
        next.draft.flagged = false;
        next.draft.folder = Folder::Archive;
        next.bytes.push(42);
        next.conflict = true;
        store
            .conn
            .execute_batch(
                "CREATE TEMP TRIGGER fail_checkpoint BEFORE UPDATE ON draft_sync BEGIN
                 SELECT RAISE(ABORT,'disk full'); END;",
            )
            .expect("trigger");
        assert!(
            store
                .sync_apply(Some(&initial.draft), Some(&initial), &next)
                .is_err()
        );
        drop(store);

        let mut reopened = Store::open(&path).expect("reopen store");
        reopened.sync_init().expect("enable sync");
        assert_eq!(
            reopened.sync_state(id).expect("checkpoint").as_ref(),
            Some(&initial)
        );
        assert_eq!(
            reopened.sync_draft(id).expect("snapshot").as_ref(),
            Some(&initial.draft)
        );
        assert!(reopened.history(id).expect("revisions").is_empty());
        reopened
            .sync_apply(Some(&initial.draft), Some(&initial), &next)
            .expect("apply state");
        reopened
            .sync_apply(Some(&next.draft), Some(&next), &next)
            .expect("apply state");
        drop(reopened);

        let reader = Store::open(&path).expect("reopen store");
        assert_eq!(
            reader.sync_draft(id).expect("snapshot").as_ref(),
            Some(&next.draft)
        );
        assert_eq!(reader.sync_state(id).expect("checkpoint"), Some(next));
        let history = reader.history(id).expect("revisions");
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].2, initial.draft.content);
    }

    #[test]
    fn stale_local_edit_or_remote_checkpoint_requires_another_merge() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("library.db");
        let mut writer = Store::open(&path).expect("reopen store");
        writer.sync_init().expect("enable sync");
        let mut editor = Store::open(&path).expect("reopen store");
        let old = sample();
        let id = old.draft.id;
        writer.sync_apply(None, None, &old).expect("apply state");
        let mut newer = old.clone();
        newer.bytes.push(7);
        editor
            .sync_apply(Some(&old.draft), Some(&old), &newer)
            .expect("apply state");
        assert!(matches!(
            writer.sync_apply(Some(&old.draft), Some(&old), &old),
            Err(StoreError::SyncConflict(changed)) if changed == id
        ));
        let local = editor
            .update_content(id, "Not yet synced")
            .expect("local edit");
        assert!(matches!(
            writer.sync_apply(Some(&old.draft), Some(&newer), &newer),
            Err(StoreError::SyncConflict(changed)) if changed == id
        ));
        assert_eq!(writer.sync_draft(id).expect("snapshot"), Some(local.into()));
        assert_eq!(writer.sync_state(id).expect("checkpoint"), Some(newer));
    }

    #[test]
    fn purge_persists_tombstones_and_rejects_stale_documents() {
        let mut store = Store::open_in_memory().expect("store");
        store.sync_init().expect("enable sync");
        let mut state = sample();
        state.draft.folder = Folder::Trash;
        let id = state.draft.id;
        store.sync_apply(None, None, &state).expect("apply state");
        let local = store
            .create_draft("local", Folder::Trash, false)
            .expect("local draft");
        assert_eq!(
            store
                .purge_trash(Timestamp::from_millis(i64::MAX))
                .expect("purge"),
            2
        );
        assert!(store.sync_is_deleted(id).expect("tombstone"));
        assert!(store.sync_is_deleted(local.id()).expect("local tombstone"));
        assert!(store.sync_draft(id).expect("snapshot").is_none());
        assert!(store.sync_state(id).expect("checkpoint").is_none());
        assert!(matches!(
            store.sync_apply(None, None, &state),
            Err(StoreError::SyncConflict(_))
        ));
    }

    #[test]
    fn failed_insert_or_invalid_projection_never_publishes_a_draft() {
        let mut store = Store::open_in_memory().expect("store");
        store.sync_init().expect("enable sync");
        let mut state = sample();
        state.draft.tags.push("TRIP".into());
        assert!(store.sync_apply(None, None, &state).is_err());
        state.draft.tags.clear();
        store
            .conn
            .execute_batch(
                "CREATE TEMP TRIGGER reject_document BEFORE INSERT ON draft_sync BEGIN
                SELECT RAISE(ABORT,'disk full'); END;",
            )
            .expect("trigger");
        assert!(store.sync_apply(None, None, &state).is_err());
        assert!(store.sync_drafts().expect("snapshots").is_empty());
        assert!(
            store
                .sync_state(state.draft.id)
                .expect("checkpoint")
                .is_none()
        );
    }
}
