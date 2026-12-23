//! Keep batch operations atomic, even if another process is capturing.
use std::collections::HashSet;

use rusqlite::params;

use super::Draft;
use super::DraftId;
use super::Folder;
use super::Result;
use super::Store;
use super::StoreError;
use crate::parse_tags;

#[derive(Clone, Copy)]
pub enum Batch<'a> {
    AddTags(&'a str),
    Archive,
    Inbox,
    /// Create a new note. The original notes stay in Archive.
    Merge,
}

impl Store {
    /// Map non-trashed drafts in access order to picker rows. Borrow each
    /// body from SQLite so only the title and space-separated tags escape.
    pub fn recent_titles<T>(
        &self,
        mut map: impl FnMut(DraftId, &str, &str) -> T,
    ) -> Result<Vec<T>> {
        let mut query = self.conn.prepare(
            "SELECT id, content, coalesce((
                SELECT group_concat(tag, ' ') FROM (
                    SELECT tag FROM draft_tags WHERE draft_id = drafts.id ORDER BY tag
                )
            ), '') FROM drafts WHERE folder != 'trash' ORDER BY accessed_at DESC, id DESC",
        )?;
        let mut rows = query.query([])?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let id = id
                .parse()
                .map_err(|_error| StoreError::Corrupt("invalid draft id".into()))?;
            let content = row
                .get_ref(1)?
                .as_str()
                .map_err(|_error| StoreError::Corrupt("invalid draft content".into()))?;
            let tags: String = row.get(2)?;
            entries.push(map(id, crate::draft::title_of(content), &tags));
        }
        Ok(entries)
    }

    /// Small title-only snapshot for desktop menus. Keep both groups visible
    /// even in a large library with many pinned drafts.
    pub fn panel_titles(&self) -> Result<Vec<(DraftId, String, bool)>> {
        let mut query = self.conn.prepare(
            "WITH pins AS (SELECT substr(key, 5) AS id FROM settings WHERE key GLOB 'pin.*'),
            favorites AS (
                SELECT id, accessed_at FROM pins JOIN drafts USING(id)
                WHERE folder!='trash' ORDER BY accessed_at DESC, id DESC LIMIT 3
            ),
            recent AS (
                SELECT id, accessed_at FROM drafts
                WHERE folder!='trash' AND id NOT IN (SELECT id FROM pins)
                ORDER BY accessed_at DESC, id DESC LIMIT 5
            ),
            panel AS (
                SELECT id, 1 AS pinned FROM favorites
                UNION ALL SELECT id, 0 FROM recent
            )
            SELECT id, substr(content, 1, 512), pinned FROM panel JOIN drafts USING(id)
            ORDER BY pinned DESC, accessed_at DESC, id DESC",
        )?;
        let mut rows = query.query([])?;
        let mut titles = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let content: String = row.get(1)?;
            let title = crate::draft::title_of(&content).chars().take(100).collect();
            titles.push((
                id.parse()
                    .map_err(|_error| StoreError::Corrupt("invalid draft id".into()))?,
                title,
                row.get(2)?,
            ));
        }
        Ok(titles)
    }

    pub fn pins(&self) -> Result<HashSet<DraftId>> {
        let mut query = self.conn.prepare(
            "SELECT id FROM drafts JOIN settings ON key='pin.'||id WHERE folder!='trash'",
        )?;
        let mut ids = HashSet::new();
        for row in query.query_map([], |r| r.get::<_, String>(0))? {
            ids.insert(
                row?.parse()
                    .map_err(|_error| StoreError::Corrupt("invalid pinned draft".into()))?,
            );
        }
        Ok(ids)
    }

    pub fn toggle_pin(&self, id: DraftId) -> Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        self.active(id)?;
        let key = format!("pin.{id}");
        let pin = self.setting(&key)?.is_none();
        if pin {
            self.set_setting(&key, "1")?;
        } else {
            self.remove_setting(&key)?;
        }
        tx.commit()?;
        Ok(pin)
    }

    fn active(&self, id: DraftId) -> Result<Draft> {
        let draft = self.existing_draft(id)?;
        if draft.folder() == Folder::Trash {
            return Err(StoreError::InvalidOperation(
                "Restore the draft from Trash first.",
            ));
        }
        Ok(draft)
    }

    /// Moves drafts to `folder` together, or none of them if one fails.
    /// Returns those that moved, with the folder each came from.
    pub fn move_many(&self, ids: &[DraftId], folder: Folder) -> Result<Vec<(DraftId, Folder)>> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let mut moved = Vec::new();
        for &id in ids {
            let from = self.existing_draft(id)?.folder();
            if from != folder {
                self.move_to(id, folder)?;
                moved.push((id, from));
            }
        }
        tx.commit()?;
        Ok(moved)
    }

    /// Returns drafts to the folders they came from. Skips any that were
    /// moved again or deleted since, and returns the restored ones.
    pub fn undo_moves(&self, moves: &[(DraftId, Folder)], expected: Folder) -> Result<Vec<Draft>> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let mut restored = Vec::new();
        for &(id, from) in moves {
            if self
                .draft(id)?
                .is_some_and(|draft| draft.folder() == expected)
            {
                restored.push(self.move_to(id, from)?);
            }
        }
        tx.commit()?;
        Ok(restored)
    }

    /// Flags or unflags drafts together, or none of them if one fails.
    pub fn flag_many(&self, ids: &[DraftId], flagged: bool) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for &id in ids {
            self.active(id)?;
            self.set_flagged(id, flagged)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn daily(&self, date: &str) -> Result<Draft> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let saved = self.get_or_create_daily(date)?;
        tx.commit()?;
        Ok(saved)
    }

    fn get_or_create_daily(&self, date: &str) -> Result<Draft> {
        let key = format!("daily.{date}");
        if let Some(id) = self.setting(&key)?.and_then(|v| v.parse().ok())
            && let Some(draft) = self.draft(id)?
            && draft.folder() != Folder::Trash
        {
            return Ok(draft);
        }
        let draft = self.create_draft(&format!("# {date}\n\n"), Folder::Inbox, false)?;
        self.replace_tags(draft.id, "daily")?;
        self.set_setting(&key, &draft.id.to_string())?;
        self.existing_draft(draft.id)
    }

    /// Resolve the date, append and consume the capture atomically.
    pub fn append_daily_capture(
        &self,
        date: &str,
        text: &str,
        tags: &str,
        flagged: bool,
    ) -> Result<Draft> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let daily = self.get_or_create_daily(date)?;
        let saved = self.merge_capture(daily.id, text, false, tags, flagged)?;
        tx.commit()?;
        Ok(saved)
    }

    pub fn extend_draft(&self, id: DraftId, text: &str, prepend: bool) -> Result<Draft> {
        // Queue concurrent appenders before reading. A deferred transaction
        // cannot upgrade a stale WAL snapshot, even with a busy timeout.
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let saved = self.join_text(id, text, prepend)?;
        tx.commit()?;
        Ok(saved)
    }

    pub(super) fn join_text(&self, id: DraftId, text: &str, prepend: bool) -> Result<Draft> {
        if text.trim().is_empty() {
            return Err(StoreError::InvalidOperation("Enter nonempty text."));
        }
        let draft = self.active(id)?;
        let (a, b) = if prepend {
            (text, draft.content())
        } else {
            (draft.content(), text)
        };
        let delimiter = if a.is_empty() || b.is_empty() || a.ends_with('\n') || b.starts_with('\n')
        {
            ""
        } else {
            "\n"
        };
        self.update_content(id, &format!("{a}{delimiter}{b}"))
    }

    pub fn extend_capture(
        &self,
        id: DraftId,
        text: &str,
        prepend: bool,
        tags: &str,
        flagged: bool,
    ) -> Result<Draft> {
        let tx = self.conn.unchecked_transaction()?;
        let saved = self.merge_capture(id, text, prepend, tags, flagged)?;
        tx.commit()?;
        Ok(saved)
    }

    fn merge_capture(
        &self,
        id: DraftId,
        text: &str,
        prepend: bool,
        tags: &str,
        flagged: bool,
    ) -> Result<Draft> {
        let draft = self.join_text(id, text, prepend)?;
        if flagged {
            self.set_flagged(id, true)?;
        }
        self.replace_tags(id, &format!("{},{}", draft.tags.join(","), tags))?;
        self.clear_capture()?;
        self.existing_draft(id)
    }

    /// Check the caller's snapshot under the writer lock. A stale replacement
    /// must leave the draft untouched so the caller can review the new text.
    pub fn replace_content_if_hash(
        &self,
        id: DraftId,
        expected_hash: &str,
        text: &str,
    ) -> Result<Draft> {
        if text.trim().is_empty() {
            return Err(StoreError::InvalidOperation("Enter nonempty text."));
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        if self.active(id)?.content_hash() != expected_hash {
            return Err(StoreError::InvalidOperation(
                "Draft content hash differs. Read the draft again before editing.",
            ));
        }
        let saved = self.update_content(id, text)?;
        tx.commit()?;
        Ok(saved)
    }

    /// Change only the named local tags, preserving unrelated concurrent edits.
    /// Removing a parent never removes its descendants.
    pub fn edit_tags(&self, id: DraftId, add: &[String], remove: &[String]) -> Result<Draft> {
        let add = parse_tags(&add.join(","));
        let remove = parse_tags(&remove.join(","));
        if add.is_empty() && remove.is_empty() {
            return Err(StoreError::InvalidOperation("Enter at least one tag."));
        }
        if add.iter().any(|tag| remove.binary_search(tag).is_ok()) {
            return Err(StoreError::InvalidOperation(
                "Cannot add and remove the same tag.",
            ));
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        self.active(id)?;
        let key = id.to_string();
        for tag in remove {
            tx.execute(
                "DELETE FROM draft_tags WHERE draft_id=?1 AND tag=?2",
                params![key, tag],
            )?;
        }
        for tag in add {
            tx.execute(
                "INSERT INTO draft_tags(draft_id,tag) VALUES(?1,?2) ON CONFLICT(draft_id,tag) DO NOTHING",
                params![key, tag],
            )?;
        }
        let saved = self.existing_draft(id)?;
        tx.commit()?;
        Ok(saved)
    }

    /// An external append may race the debounce timer. Keep both versions.
    pub fn save_edit(&self, id: DraftId, base: &str, text: &str) -> Result<Draft> {
        let tx = self.conn.unchecked_transaction()?;
        let current = self.existing_draft(id)?;
        let saved = if current.content() == base || current.content() == text {
            self.update_content(id, text)?
        } else {
            let copy = self.create_draft(text, Folder::Inbox, current.flagged)?;
            self.replace_tags(copy.id, &format!("{},conflict", current.tags.join(",")))?;
            self.existing_draft(copy.id)?
        };
        tx.commit()?;
        Ok(saved)
    }

    pub fn batch(&self, ids: &[DraftId], action: Batch<'_>) -> Result<Option<Draft>> {
        if ids.is_empty() || ids.iter().collect::<HashSet<_>>().len() != ids.len() {
            return Err(StoreError::InvalidOperation("Select distinct drafts."));
        }
        if matches!(action, Batch::Merge) && ids.len() < 2 {
            return Err(StoreError::InvalidOperation(
                "Select at least two drafts to merge.",
            ));
        }
        if let Batch::AddTags(tags) = action
            && parse_tags(tags).is_empty()
        {
            return Err(StoreError::InvalidOperation("Enter at least one tag."));
        }
        let tx = self.conn.unchecked_transaction()?;
        let mut parts = Vec::new();
        let mut labels = Vec::new();
        let mut flagged = false;
        for &id in ids {
            let draft = self.active(id)?;
            match action {
                Batch::AddTags(tags) => {
                    self.replace_tags(id, &format!("{},{}", draft.tags.join(","), tags))?;
                }
                Batch::Inbox => {
                    self.move_to(id, Folder::Inbox)?;
                }
                Batch::Archive => {
                    self.move_to(id, Folder::Archive)?;
                }
                Batch::Merge => {
                    parts.push(draft.content);
                    labels.extend(draft.tags);
                    flagged |= draft.flagged;
                    self.move_to(id, Folder::Archive)?;
                }
            }
        }
        let merged = if matches!(action, Batch::Merge) {
            let draft = self.create_draft(&parts.join("\n\n"), Folder::Inbox, flagged)?;
            self.replace_tags(draft.id, &labels.join(","))?;
            Some(self.existing_draft(draft.id)?)
        } else {
            None
        };
        tx.commit()?;
        Ok(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_many_is_atomic_and_undo_skips_drafts_moved_since() {
        let s = Store::open_in_memory().expect("store");
        let new = |text: &str, folder| s.create_draft(text, folder, false).expect("draft").id();
        let (a, b, c) = (
            new("a", Folder::Inbox),
            new("b", Folder::Archive),
            new("c", Folder::Inbox),
        );
        let gone = new("gone", Folder::Inbox);
        s.delete(gone).expect("delete");
        let folder = |id| s.existing_draft(id).expect("draft").folder();
        assert!(s.move_many(&[a, gone, c], Folder::Archive).is_err());
        assert!(s.flag_many(&[a, gone], true).is_err());
        assert_eq!((folder(a), folder(c)), (Folder::Inbox, Folder::Inbox));
        assert!(!s.existing_draft(a).expect("draft").is_flagged());

        let moved = s.move_many(&[a, b, c], Folder::Archive).expect("archive");
        assert_eq!(moved, [(a, Folder::Inbox), (c, Folder::Inbox)]);
        s.move_to(c, Folder::Trash).expect("moved again");
        let restored = s.undo_moves(&moved, Folder::Archive).expect("undo");
        assert_eq!(restored.iter().map(Draft::id).collect::<Vec<_>>(), [a]);
        assert_eq!(folder(a), Folder::Inbox);
        assert_eq!(folder(b), Folder::Archive);
        assert_eq!(folder(c), Folder::Trash);
        assert!(s.flag_many(&[a, c], true).is_err(), "Trash is readonly");
        s.flag_many(&[a, b], true).expect("flag");
        assert!(s.existing_draft(b).expect("draft").is_flagged());
    }

    #[test]
    fn guarded_edits_preserve_exact_text_and_reject_a_stale_writer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("test.db");
        let store = Store::open(&path).expect("first writer");
        let other = Store::open(&path).expect("second writer");
        let first = store
            .create_draft("first\n雪  \n", Folder::Archive, true)
            .expect("draft");
        let id = first.id();
        let hash = first.content_hash();
        assert_eq!(
            hash,
            "d8c01b9fb9de46a5dc81e9559d474e9b09972837cb60a5ef220757d6eed90ccd"
        );
        assert!(store.replace_content_if_hash(id, &hash, "\n ").is_err());
        other.set_tags(id, "dev").expect("separate tag edit");
        let saved = store
            .replace_content_if_hash(id, &hash, "second\n  ")
            .expect("replace");
        assert_eq!(saved.tags(), ["dev"]);
        assert_eq!(saved.content(), "second\n  ");
        assert!(saved.is_flagged());
        assert_eq!(saved.folder(), Folder::Archive);
        assert_eq!(
            other
                .replace_content_if_hash(id, &saved.content_hash(), saved.content())
                .expect("unchanged"),
            saved
        );
        assert!(other.replace_content_if_hash(id, &hash, "stale").is_err());
        assert_eq!(store.existing_draft(id).expect("read"), saved);
        let history = store.history(id).expect("history");
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].2, first.content());
        assert_eq!(store.inbox_count().expect("no duplicate"), 0);
    }

    #[test]
    fn tag_deltas_are_exact_normalized_and_atomic() {
        let s = Store::open_in_memory().expect("store");
        let draft = s
            .create_tagged("Note", Folder::Inbox, false, "work,work/x")
            .expect("draft");
        let id = draft.id();
        let add = ["#Work / Y".to_string(), "work/y".to_string()];
        let remove = ["WORK".to_string()];
        assert!(s.edit_tags(id, &[" / ".to_string()], &[]).is_err());
        assert!(s.edit_tags(id, &add, &["work/Y".to_string()]).is_err());
        s.conn.execute_batch(
            "CREATE TRIGGER deny BEFORE INSERT ON draft_tags BEGIN SELECT RAISE(ABORT, 'write denied'); END;",
        ).expect("reject insertion");
        assert!(s.edit_tags(id, &add, &remove).is_err());
        assert_eq!(s.existing_draft(id).expect("removal rolled back"), draft);
        s.conn
            .execute_batch("DROP TRIGGER deny")
            .expect("allow edits");
        let saved = s.edit_tags(id, &add, &remove).expect("retry");
        assert_eq!(saved.tags(), ["work/x", "work/y"]);
        assert_eq!(saved.modified_at(), draft.modified_at());
        assert_eq!(s.edit_tags(id, &add, &remove).expect("repeat"), saved);
        assert!(s.history(id).expect("history").is_empty());
    }

    #[test]
    fn external_edits_never_resurrect_trashed_drafts() {
        let s = Store::open_in_memory().expect("store");
        let draft = s.create_draft("Note", Folder::Inbox, false).expect("draft");
        let id = draft.id();
        let trashed = s.move_to(id, Folder::Trash).expect("trash");
        assert!(s.edit_tags(id, &["work".to_string()], &[]).is_err());
        assert!(
            s.replace_content_if_hash(id, &draft.content_hash(), "updated")
                .is_err()
        );
        assert_eq!(s.existing_draft(id).expect("still in Trash"), trashed);
    }

    #[test]
    fn undo_move_does_not_resurrect_a_draft_trashed_after_archiving() {
        let store = Store::open_in_memory().expect("store");
        let draft = store
            .create_draft("title", Folder::Archive, false)
            .expect("draft");
        store.move_to(draft.id(), Folder::Trash).expect("trash");
        assert!(
            store
                .undo_moves(&[(draft.id(), Folder::Inbox)], Folder::Archive)
                .expect("undo")
                .is_empty()
        );
        assert_eq!(
            store.existing_draft(draft.id()).expect("read").folder(),
            Folder::Trash
        );
    }

    #[test]
    fn daily_capture_reuses_note_and_rolls_back_failed_creation() {
        let store = Store::open_in_memory().expect("store");
        store.stash_capture("one", "work", true).expect("stash");
        let date = "2026-12-12";
        assert!(store.append_daily_capture(date, " ", "", false).is_err());
        assert_eq!(store.inbox_count().expect("count"), 0);
        assert_eq!(
            store.setting("capture.buffer").expect("stash").as_deref(),
            Some("one")
        );
        let first = store
            .append_daily_capture(date, "one", "work", true)
            .expect("first");
        let second = store
            .append_daily_capture(date, "two", "home", false)
            .expect("second");
        assert_eq!(first.id(), second.id());
        assert_eq!(second.content(), "# 2026-12-12\n\none\ntwo");
        assert_eq!(second.tags(), ["daily", "home", "work"]);
        assert!(second.is_flagged());
        assert!(store.setting("capture.buffer").expect("stash").is_none());
    }

    #[test]
    fn recent_titles_match_full_drafts_including_long_headings_and_tags() {
        let store = Store::open_in_memory().expect("store");
        let content = format!("{}## {}β\nbody", "\n".repeat(600), "a".repeat(100));
        store
            .create_tagged(&content, Folder::Archive, false, "z, a/b")
            .expect("archive");
        store
            .create_draft("plain", Folder::Inbox, false)
            .expect("inbox");
        store
            .create_draft("gone", Folder::Trash, false)
            .expect("trash");
        let rows = store
            .recent_titles(|id, title, tags| (id, title.to_owned(), tags.to_owned()))
            .expect("titles");
        let sort = crate::Sort {
            key: crate::SortKey::Accessed,
            ..crate::Sort::default()
        };
        let drafts = store.drafts(crate::Scope::All, sort).expect("drafts");
        assert_eq!(
            rows,
            drafts
                .iter()
                .map(|d| (d.id(), d.title().to_owned(), d.tags().join(" ")))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn panel_separates_pins_and_recents_and_excludes_trash() {
        let store = Store::open_in_memory().expect("store");
        for i in 0..12 {
            let draft = store
                .create_draft("# <img> β\nprivate body", Folder::Inbox, false)
                .expect("draft");
            if i < 5 {
                store.toggle_pin(draft.id()).expect("pin");
            }
        }
        store
            .create_draft("deleted", Folder::Trash, false)
            .expect("trash");
        let rows = store.panel_titles().expect("titles");
        assert_eq!(rows.len(), 8);
        for (index, (_, title, pinned)) in rows.iter().enumerate() {
            assert_eq!(*pinned, index < 3);
            assert_eq!(title, "<img> β");
        }
    }

    #[test]
    fn batches_rollback_and_merge_without_deleting_originals() {
        let s = Store::open_in_memory().expect("store");
        let a = s
            .create_tagged("one", Folder::Inbox, true, "a")
            .expect("a")
            .id;
        let b = s
            .create_tagged("two", Folder::Inbox, false, "b")
            .expect("b")
            .id;
        assert!(s.batch(&[a, DraftId::default()], Batch::Archive).is_err());
        assert_eq!(s.active(a).expect("read").folder, Folder::Inbox);
        let d = s
            .batch(&[b, a], Batch::Merge)
            .expect("batch")
            .expect("merged");
        assert_eq!(d.content, "two\n\none");
        assert!(d.flagged && d.has_tag("a") && d.has_tag("b"));
        assert_eq!(s.active(b).expect("read").folder, Folder::Archive);
    }
    #[test]
    fn capture_preserves_metadata_and_concurrent_edits() {
        let s = Store::open_in_memory().expect("store");
        let d = s.daily("2026-12-12").expect("daily");
        assert_eq!(s.daily("2026-12-12").expect("repeat").id, d.id);
        s.stash_capture("early", "capture", true).expect("stash");
        let saved = s
            .extend_capture(d.id, "early", true, "capture", true)
            .expect("append");
        assert!(saved.has_tag("daily") && saved.has_tag("capture") && saved.flagged);
        assert_eq!(saved.content, "early\n# 2026-12-12\n\n");
        assert!(s.setting("capture.buffer").expect("read").is_none());
        let fork = s.save_edit(d.id, &d.content, "other text").expect("copy");
        assert!(fork.has_tag("conflict"));
        assert_ne!(fork.id, d.id);
        assert_eq!(s.active(d.id).expect("read"), saved);
        assert!(s.toggle_pin(d.id).expect("pin"));
        assert!(s.pins().expect("pins").contains(&d.id));
    }
}
