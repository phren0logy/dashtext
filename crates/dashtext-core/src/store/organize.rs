//! Keep batch operations atomic, even if another process is capturing.
use std::collections::HashSet;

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

    /// Undo only if the draft is still where the original move put it.
    pub fn undo_move(&self, id: DraftId, expected: Folder, from: Folder) -> Result<Option<Draft>> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let restored = if self
            .draft(id)?
            .is_some_and(|draft| draft.folder() == expected)
        {
            Some(self.move_to(id, from)?)
        } else {
            None
        };
        tx.commit()?;
        Ok(restored)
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
        let tx = self.conn.unchecked_transaction()?;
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
    fn undo_move_does_not_resurrect_a_draft_trashed_after_archiving() {
        let store = Store::open_in_memory().expect("store");
        let draft = store
            .create_draft("title", Folder::Archive, false)
            .expect("draft");
        store.move_to(draft.id(), Folder::Trash).expect("trash");
        assert!(
            store
                .undo_move(draft.id(), Folder::Archive, Folder::Inbox)
                .expect("undo")
                .is_none()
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
