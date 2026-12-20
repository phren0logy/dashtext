//! Keep the capture panel's text, tags and flag together across a crash.
use super::Draft;
use super::DraftId;
use super::Folder;
use super::Result;
use super::Store;
use super::TransactionBehavior;

impl Store {
    /// Read text, tags and flag from a single snapshot, even if another
    /// process commits a capture while this window opens.
    pub fn capture_state(&self) -> Result<(String, String, bool)> {
        let mut statement = self.conn.prepare_cached(
            "SELECT key, value FROM settings WHERE key IN ('capture.buffer','capture.tags','capture.flag')"
        )?;
        let mut rows = statement.query([])?;
        let mut text = String::new();
        let mut tags = String::new();
        let mut flagged = false;
        while let Some(row) = rows.next()? {
            match row.get::<_, String>(0)?.as_str() {
                "capture.buffer" => text = row.get(1)?,
                "capture.tags" => tags = row.get(1)?,
                _ => flagged = row.get::<_, String>(1)? == "1",
            }
        }
        Ok((text, tags, flagged))
    }

    pub fn stash_capture(&self, content: &str, tags: &str, flagged: bool) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (key, value) in [
            ("capture.buffer", content),
            ("capture.tags", tags),
            ("capture.flag", if flagged { "1" } else { "" }),
        ] {
            if value.is_empty() {
                self.remove_setting(key)?;
            } else {
                self.set_setting(key, value)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn commit_capture(&self, content: &str, tags: &str, flagged: bool) -> Result<Draft> {
        let tx = self.conn.unchecked_transaction()?;
        let draft = self.create_draft(content, Folder::Inbox, flagged)?;
        self.replace_tags(draft.id, tags)?;
        self.clear_capture()?;
        let saved = self.existing_draft(draft.id)?;
        tx.commit()?;
        Ok(saved)
    }

    pub(super) fn clear_capture(&self) -> Result<()> {
        self.conn.execute(
            "DELETE FROM settings WHERE key IN ('capture.buffer','capture.tags','capture.flag')",
            [],
        )?;
        Ok(())
    }

    /// An erased note leaves the inbox, but its last nonblank version stays
    /// recoverable until normal trash expiration. Returns `None` when a
    /// pending sync review must keep the note in its current folder.
    pub fn discard_blank(&self, id: DraftId) -> Result<Option<Draft>> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let draft = self.existing_draft(id)?;
        if draft.folder() != Folder::Trash
            && tx.table_exists(None, "draft_sync")?
            && tx
                .prepare_cached("SELECT 1 FROM draft_sync WHERE draft_id=?1 AND conflict=1")?
                .exists([id.to_string()])?
        {
            return Ok(None);
        }
        if draft.content().trim().is_empty() {
            let mut stmt = tx.prepare(
                "SELECT content FROM revisions WHERE draft_id=?1 ORDER BY revision DESC",
            )?;
            let mut rows = stmt.query([id.to_string()])?;
            while let Some(row) = rows.next()? {
                let text: String = row.get(0)?;
                if !text.trim().is_empty() {
                    self.update_content(id, &text)?;
                    break;
                }
            }
        }
        let saved = self.move_to(id, Folder::Trash)?;
        tx.commit()?;
        Ok(Some(saved))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Scope;

    #[test]
    fn recovery_reads_the_latest_capture_including_missing_fields() {
        let store = Store::open_in_memory().expect("store");
        assert_eq!(store.capture_state().expect("empty"), Default::default());
        store
            .stash_capture("  café  ", "work", true)
            .expect("stash");
        assert_eq!(
            store.capture_state().expect("all"),
            ("  café  ".into(), "work".into(), true)
        );
        store.stash_capture("", "next", false).expect("tags only");
        assert_eq!(
            store.capture_state().expect("partial"),
            (String::new(), "next".into(), false)
        );
    }

    #[test]
    fn interrupted_commit_keeps_the_stash_without_creating_a_duplicate() {
        let store = Store::open_in_memory().expect("store");
        store.stash_capture("before", "work", true).expect("stash");
        store.conn.execute_batch("CREATE TRIGGER fail BEFORE DELETE ON settings BEGIN SELECT RAISE(ABORT,'busy'); END;").expect("trigger");
        assert!(store.stash_capture("after", "", false).is_err());
        assert!(store.commit_capture("after", "home", false).is_err());
        assert_eq!(
            store.setting("capture.buffer").expect("read").as_deref(),
            Some("before")
        );
        assert_eq!(store.counts().expect("read").get(Scope::All), 0);
        store
            .conn
            .execute_batch("DROP TRIGGER fail;")
            .expect("remove trigger");
        let draft = store.commit_capture("after", "home", true).expect("save");
        assert!(draft.has_tag("home") && draft.is_flagged());
        assert_eq!(store.counts().expect("count").get(Scope::All), 1);
        for key in ["capture.buffer", "capture.tags", "capture.flag"] {
            assert!(store.setting(key).expect("read").is_none());
        }
    }

    #[test]
    fn erased_draft_returns_to_trash_with_last_content() {
        let store = Store::open_in_memory().expect("store");
        let draft = store
            .create_draft("Keep", Folder::Inbox, false)
            .expect("draft");
        store.update_content(draft.id(), "").expect("erase");
        store.update_content(draft.id(), "  ").expect("edit");
        let saved = store
            .discard_blank(draft.id())
            .expect("discard")
            .expect("moved");
        assert_eq!(saved.folder(), Folder::Trash);
        assert_eq!(saved.content(), "Keep");
    }
}
