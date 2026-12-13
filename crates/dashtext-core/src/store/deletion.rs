//! A permanent deletion retires its UUID, even when received before the draft.
//! Keep only a fingerprint of the deleted projection to detect divergent edits.
use rusqlite::TransactionBehavior;
use rusqlite::params;
use sha2::Digest as _;
use sha2::Sha256;

use super::Result;
use super::Store;
use super::StoreError;
use crate::Draft;
use crate::DraftId;
use crate::Folder;

fn fingerprint(draft: &Draft) -> [u8; 32] {
    // A move to Trash alone should never produce a recovery copy. Include the
    // original ID so identical notes do not have a common fingerprint.
    let mut hash = Sha256::new();
    hash.update(b"dashtext/deletion/1");
    hash.update(draft.id.as_uuid().as_bytes());
    hash.update([u8::from(draft.flagged)]);
    for field in std::iter::once(&draft.content).chain(&draft.tags) {
        hash.update((field.len() as u64).to_be_bytes());
        hash.update(field.as_bytes());
    }
    hash.finalize().into()
}

fn parse_id(id: &str) -> Result<DraftId> {
    id.parse()
        .map_err(|_invalid| StoreError::Corrupt("invalid draft ID".into()))
}

impl Store {
    pub(super) fn ensure_tombstones(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS draft_tombstones (
                draft_id TEXT PRIMARY KEY,
                digest BLOB NOT NULL CHECK(length(digest)=32)
            ) STRICT;
            CREATE TRIGGER IF NOT EXISTS prevent_resurrection BEFORE INSERT ON drafts
            WHEN EXISTS (SELECT 1 FROM draft_tombstones WHERE draft_id=NEW.id) BEGIN
                SELECT RAISE(ABORT, 'This draft ID was permanently deleted.');
            END;",
        )?;
        Ok(())
    }

    pub(super) fn validate_tombstones(&self) -> Result<()> {
        let mut query = self.conn.prepare(
            "SELECT t.draft_id, t.digest, d.id FROM draft_tombstones t
             LEFT JOIN drafts d ON t.draft_id=d.id",
        )?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            let id = parse_id(&key)?;
            let _: [u8; 32] = row.get(1)?;
            if id.as_uuid().is_nil()
                || key != id.to_string()
                || row.get::<_, Option<String>>(2)?.is_some()
            {
                return Err(StoreError::Corrupt("invalid sync deletion".into()));
            }
        }
        Ok(())
    }

    pub fn sync_tombstones(&self) -> Result<Vec<(DraftId, [u8; 32])>> {
        let mut query = self
            .conn
            .prepare("SELECT draft_id,digest FROM draft_tombstones ORDER BY draft_id")?;
        let mut rows = query.query([])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            result.push((parse_id(&row.get::<_, String>(0)?)?, row.get(1)?));
        }
        Ok(result)
    }

    pub fn sync_is_deleted(&self, id: DraftId) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT 1 FROM draft_tombstones WHERE draft_id=?1")?
            .exists([id.to_string()])?)
    }

    /// All callers hold the writer lock. Keep the smaller fingerprint if two
    /// peers independently deleted different versions, so replay converges.
    fn retire(&self, id: DraftId, digest: [u8; 32]) -> Result<()> {
        let key = id.to_string();
        if self
            .conn
            .prepare_cached("SELECT 1 FROM draft_sync WHERE draft_id=?1 AND conflict=1")?
            .exists([&key])?
        {
            return Err(StoreError::InvalidOperation(
                "Review this draft in sync settings before deleting it.",
            ));
        }
        self.conn.execute(
            "INSERT INTO draft_tombstones(draft_id,digest) VALUES (?1,?2)
             ON CONFLICT(draft_id) DO UPDATE SET digest=excluded.digest
             WHERE excluded.digest < draft_tombstones.digest",
            params![key, digest],
        )?;
        self.conn
            .execute("DELETE FROM draft_sync WHERE draft_id=?1", [&key])?;
        Ok(())
    }

    /// Record local deletions even while offline, including drafts that have
    /// yet to acquire their first checkpoint. Scratchpad stays device-local.
    pub(super) fn remove_matching(
        &self,
        predicate: &str,
        args: impl rusqlite::Params,
    ) -> Result<usize> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        if !tx.table_exists(None, "draft_sync")? {
            let count = tx.execute(&format!("DELETE FROM drafts WHERE {predicate}"), args)?;
            tx.commit()?;
            return Ok(count);
        }
        // A library from the previous preview may still have the old guard.
        self.ensure_tombstones()?;
        let pad = self.setting("scratchpad.id")?;
        let ids = tx
            .prepare(&format!("SELECT id FROM drafts WHERE {predicate}"))?
            .query_map(args, |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for key in &ids {
            if pad.as_ref() != Some(key) {
                let id = parse_id(key)?;
                // Legacy imports can carry a nil ID, which the wire protocol
                // rejects. Let users remove such a note without poisoning sync.
                if !id.as_uuid().is_nil() {
                    self.retire(id, fingerprint(&self.existing_draft(id)?))?;
                }
            }
            tx.execute("DELETE FROM drafts WHERE id=?1", [key])?;
        }
        tx.commit()?;
        Ok(ids.len())
    }

    /// Apply a remote deletion and preserve any different local version in
    /// the Inbox. Return whether the visible library changed.
    pub fn sync_delete(&mut self, id: DraftId, digest: [u8; 32]) -> Result<bool> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let key = id.to_string();
        if id.as_uuid().is_nil() || self.setting("scratchpad.id")?.as_ref() == Some(&key) {
            return Err(StoreError::InvalidOperation(
                "Invalid sync deletion target.",
            ));
        }
        self.retire(id, digest)?;
        if let Some(draft) = self.draft(id)? {
            let local = fingerprint(&draft);
            if local != digest {
                self.recover_divergent(draft, local)?;
            }
        }
        let changed = tx.execute("DELETE FROM drafts WHERE id=?1", [&key])? != 0;
        tx.commit()?;
        Ok(changed)
    }

    fn recover_divergent(&self, mut draft: Draft, local: [u8; 32]) -> Result<()> {
        let original = draft.id;
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&local[..16]);
        draft.id = DraftId::recovered(bytes);
        if draft.id == original {
            return Err(StoreError::SyncConflict(original));
        }
        // Two peers with the same offline snapshot produce one copy. Respect
        // subsequent edits to that copy and any later deletion of it.
        if self.sync_is_deleted(draft.id)? || self.draft(draft.id)?.is_some() {
            return Ok(());
        }
        draft.folder = Folder::Inbox;
        draft.trashed_at = None;
        self.insert(&draft)?;
        for table in ["draft_tags", "revisions", "capture_receipts", "action_runs"] {
            self.conn.execute(
                &format!("UPDATE {table} SET draft_id=?1 WHERE draft_id=?2"),
                params![draft.id.to_string(), original.to_string()],
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ConflictPolicy;
    use crate::SyncState;

    fn store() -> Store {
        let store = Store::open_in_memory().expect("store");
        store.sync_init().expect("sync");
        store
    }

    fn seed(store: &mut Store) -> SyncState {
        let draft = store
            .create_tagged("first", Folder::Inbox, true, "work, trip")
            .expect("draft");
        let state = SyncState {
            draft: draft.into(),
            bytes: vec![42],
            conflict: false,
        };
        store
            .sync_apply(Some(&state.draft), None, &state)
            .expect("checkpoint");
        state
    }

    #[test]
    fn offline_edits_and_history_survive_once_under_the_same_new_identity() {
        let mut a = store();
        let state = seed(&mut a);
        let id = state.draft.id;
        a.move_to(id, Folder::Trash).expect("trash");
        assert_eq!(a.empty_trash().expect("empty trash"), 1);
        let digest = a.sync_tombstones().expect("deletions")[0].1;
        let mut copies = Vec::new();
        for _ in 0..2 {
            let mut b = store();
            b.sync_apply(None, None, &state).expect("replicate");
            b.update_content(id, "offline edit").expect("edit");
            b.move_to(id, Folder::Archive).expect("archive");
            assert!(b.sync_delete(id, digest).expect("delete"));
            assert!(!b.sync_delete(id, digest).expect("replay"));
            assert!(b.sync_state(id).expect("checkpoint").is_none());
            let docs = b.sync_drafts().expect("drafts");
            assert_eq!(docs.len(), 1);
            let copy = &docs[0];
            assert_ne!(copy.id, id);
            assert_eq!(copy.content, "offline edit");
            assert_eq!(copy.folder, Folder::Inbox);
            assert!(copy.flagged);
            assert_eq!(copy.tags, state.draft.tags);
            assert_eq!(b.history(copy.id).expect("history")[0].2, "first");
            copies.push(copy.id);
        }
        assert_eq!(copies[0], copies[1]);
        let mut older = store();
        older.sync_apply(None, None, &state).expect("copy");
        older.update_content(id, "offline edit").expect("edit");
        older
            .sync_delete(copies[0], [42; 32])
            .expect("retire recovery first");
        older.sync_delete(id, digest).expect("retire original");
        assert!(older.sync_drafts().expect("drafts").is_empty());
    }

    #[test]
    fn backup_and_recovery_respect_retired_ids() {
        let root = tempfile::tempdir().expect("tmp");
        let path = root.path().join("library");
        let before = root.path().join("before");
        let after = root.path().join("after");
        let mut a = Store::open(&path).expect("open");
        a.sync_init().expect("sync");
        let state = seed(&mut a);
        let id = state.draft.id;
        Store::backup_library(&path, &before).expect("older backup");
        // Standalone connection, no sync_init.
        Store::open(&path)
            .expect("editor")
            .delete(id)
            .expect("delete");
        Store::backup_library(&path, &after).expect("backup");
        Store::verify_library(&after).expect("verify");
        let mut restored = Store::open(&after).expect("restore");
        let digest = restored.sync_tombstones().expect("tombstones")[0].1;
        assert!(restored.sync_apply(None, None, &state).is_err());
        let (_, entries) = Store::recovery_drafts(&before).expect("recovery");
        assert_eq!(
            restored
                .preview_import(&entries)
                .expect("preview")
                .conflicts,
            [id]
        );
        assert_eq!(
            restored
                .import_with_policy(&entries, ConflictPolicy::KeepBoth)
                .expect("recover"),
            1
        );
        assert!(restored.draft(id).expect("original").is_none());
        let mut older = Store::open(&before).expect("old laptop");
        assert!(older.sync_delete(id, digest).expect("reconnect"));
        assert!(older.sync_drafts().expect("no copy").is_empty());
        older
            .conn
            .execute("UPDATE draft_tombstones SET draft_id='bad'", [])
            .expect("corrupt");
        assert!(Store::verify_library(&before).is_err());
    }

    #[test]
    fn failed_remote_recovery_rolls_back_and_can_retry() {
        let mut a = store();
        let state = seed(&mut a);
        let id = state.draft.id;
        let digest = fingerprint(&a.existing_draft(id).expect("draft"));
        a.set_tags(id, "travel").expect("offline tag");
        a.conn
            .execute_batch(
                "CREATE TEMP TRIGGER fail_delete BEFORE DELETE ON drafts BEGIN
            SELECT RAISE(ABORT,'disk full'); END;",
            )
            .expect("trigger");
        assert!(a.sync_delete(id, digest).is_err());
        assert!(a.sync_tombstones().expect("none").is_empty());
        assert_eq!(a.sync_state(id).expect("original"), Some(state));
        assert_eq!(a.sync_drafts().expect("drafts").len(), 1);
        a.conn
            .execute_batch("DROP TRIGGER fail_delete")
            .expect("retry");
        assert!(a.sync_delete(id, digest).expect("retry"));
        assert_eq!(a.sync_drafts().expect("recovery")[0].tags, ["travel"]);
    }

    #[test]
    fn scratchpad_and_conflicts_are_protected() {
        let mut a = store();
        let mut state = seed(&mut a);
        let id = state.draft.id;
        let pad = a
            .create_draft("private", Folder::Inbox, false)
            .expect("pad")
            .id();
        a.set_setting("scratchpad.id", &pad.to_string())
            .expect("setting");
        assert!(a.sync_delete(pad, [0; 32]).is_err());
        a.delete(pad).expect("local delete");
        let old = state.clone();
        state.conflict = true;
        a.sync_apply(Some(&old.draft), Some(&old), &state)
            .expect("conflict");
        assert!(a.delete(id).is_err());
        assert!(a.sync_delete(id, [0; 32]).is_err());
        assert!(a.sync_tombstones().expect("no deletions").is_empty());
        assert_eq!(a.sync_state(id).expect("intact"), Some(state));
    }

    #[test]
    fn failed_empty_trash_never_leaves_partial_tombstones() {
        let mut a = store();
        let state = seed(&mut a);
        let id = state.draft.id;
        a.move_to(id, Folder::Trash).expect("trash");
        a.create_draft("another", Folder::Trash, false)
            .expect("trash");
        a.conn
            .execute_batch(
                "CREATE TEMP TRIGGER stop_purge BEFORE INSERT ON draft_tombstones
             WHEN EXISTS(SELECT 1 FROM draft_tombstones) BEGIN
             SELECT RAISE(ABORT,'disk full'); END;",
            )
            .expect("trigger");
        assert!(a.empty_trash().is_err());
        assert_eq!(a.sync_drafts().expect("drafts").len(), 2);
        assert_eq!(a.sync_state(id).expect("intact"), Some(state));
        assert!(a.sync_tombstones().expect("no deletions").is_empty());
    }

    #[test]
    fn simultaneous_deletions_converge_without_restoring_content() {
        let id = DraftId::new();
        for sequence in [[7, 2], [2, 7]] {
            let mut a = store();
            for byte in sequence {
                assert!(!a.sync_delete(id, [byte; 32]).expect("retire"));
            }
            assert_eq!(a.sync_tombstones().expect("converged"), [(id, [2; 32])]);
        }
    }
}
