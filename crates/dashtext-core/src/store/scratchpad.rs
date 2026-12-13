//! The scratchpad is a regular draft identified by ID, independent of title or folder.
use super::Draft;
use super::DraftId;
use super::Folder;
use super::Result;
use super::Store;
use super::StoreError;
use super::TransactionBehavior;

const TEMPLATE: &str = "# Scratchpad\n\n";
const SCRATCHPAD: &str = "scratchpad.id";

impl Store {
    /// Serialize creation so two launchers cannot create duplicate scratchpads.
    /// Leave explicit user changes (including archive and unpin) intact.
    pub fn scratchpad(&self) -> Result<Draft> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let draft = self.get_or_create_pad()?;
        tx.commit()?;
        Ok(draft)
    }

    fn current_pad(&self) -> Result<Option<Draft>> {
        if let Some(id) = self.setting(SCRATCHPAD)?.and_then(|v| v.parse().ok())
            && let Some(draft) = self.draft(id)?
            && draft.folder() != Folder::Trash
        {
            return Ok(Some(draft));
        }
        Ok(None)
    }

    fn get_or_create_pad(&self) -> Result<Draft> {
        if let Some(pad) = self.current_pad()? {
            return Ok(pad);
        }
        let draft = self.create_draft(TEMPLATE, Folder::Inbox, false)?;
        self.set_setting(SCRATCHPAD, &draft.id().to_string())?;
        self.set_setting(&format!("pin.{}", draft.id()), "1")?;
        Ok(draft)
    }

    /// Resolve the destination and append together, including on first use.
    pub fn append_scratchpad(&self, text: &str) -> Result<Draft> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let pad = self.get_or_create_pad()?;
        let saved = self.join_text(pad.id(), text, false)?;
        tx.commit()?;
        Ok(saved)
    }

    /// Keep the original ID, links, history and metadata. A new pad is
    /// created lazily so repeating the command cannot duplicate the note.
    pub fn promote_scratchpad(&self, expected: Option<DraftId>) -> Result<Draft> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let pad = self
            .current_pad()?
            .ok_or(StoreError::InvalidOperation("No active scratchpad."))?;
        if expected.is_some_and(|id| id != pad.id()) {
            return Err(StoreError::InvalidOperation("The scratchpad has changed."));
        }
        if pad.content().trim().is_empty() || pad.content().trim() == TEMPLATE.trim() {
            return Err(StoreError::InvalidOperation("The scratchpad is empty."));
        }
        let saved = self.move_to(pad.id(), Folder::Inbox)?;
        self.remove_setting(&format!("pin.{}", pad.id()))?;
        self.remove_setting(SCRATCHPAD)?;
        tx.commit()?;
        Ok(saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratchpad_keeps_edits_and_history_without_resurrecting_trash() {
        let store = Store::open_in_memory().expect("store");
        let pad = store.scratchpad().expect("create");
        let id = pad.id();
        assert!(store.pins().expect("pins").contains(&id));
        store.update_content(id, "New title").expect("edit");
        store.move_to(id, Folder::Archive).expect("archive");
        let reopened = store.scratchpad().expect("resume");
        assert_eq!(reopened.id(), id);
        assert_eq!(reopened.content(), "New title");
        assert_eq!(reopened.folder(), Folder::Archive);
        let history = store.history(id).expect("history");
        assert_eq!(history.first().expect("revision").2, pad.content());

        store.move_to(id, Folder::Trash).expect("trash");
        let fresh = store.scratchpad().expect("new scratchpad");
        assert_ne!(fresh.id(), id);
        assert!(store.pins().expect("pins").contains(&fresh.id()));
        assert_eq!(
            store.existing_draft(id).expect("previous").folder(),
            Folder::Trash
        );
    }

    #[test]
    fn append_and_promote_keep_identity_history_and_metadata() {
        let store = Store::open_in_memory().expect("store");
        assert!(store.append_scratchpad("  ").is_err());
        assert_eq!(store.inbox_count().expect("count"), 0);
        let pad = store.scratchpad().expect("pad");
        assert!(store.promote_scratchpad(None).is_err());
        store.set_tags(pad.id(), "work").expect("tags");
        store.move_to(pad.id(), Folder::Archive).expect("archive");
        let first = store.append_scratchpad("  α").expect("first");
        let second = store.append_scratchpad("β  ").expect("second");
        assert_eq!(first.id(), pad.id());
        assert_eq!(second.content(), "# Scratchpad\n\n  α\nβ  ");
        assert!(store.promote_scratchpad(Some(DraftId::default())).is_err());
        let saved = store.promote_scratchpad(Some(pad.id())).expect("promote");
        assert_eq!(saved.id(), pad.id());
        assert_eq!(saved.folder(), Folder::Inbox);
        assert_eq!(saved.content(), second.content());
        assert_eq!(saved.tags(), &["work"]);
        assert_eq!(
            store.history(saved.id()).expect("history")[0].2,
            first.content()
        );
        assert!(!store.pins().expect("pins").contains(&saved.id()));
        assert!(store.promote_scratchpad(None).is_err());
        assert_eq!(store.inbox_count().expect("count"), 1);
        let fresh = store.scratchpad().expect("new");
        assert_ne!(fresh.id(), pad.id());
        assert_eq!(fresh.content(), TEMPLATE);
    }

    #[test]
    fn failed_promotion_preserves_the_pin_and_folder() {
        let store = Store::open_in_memory().expect("store");
        let pad = store.append_scratchpad("test").expect("scratchpad");
        store.move_to(pad.id(), Folder::Archive).expect("archive");
        store.conn.execute_batch(
            "CREATE TRIGGER reject_delete BEFORE DELETE ON settings WHEN OLD.key='scratchpad.id'
             BEGIN SELECT RAISE(ABORT, 'test failure'); END;"
        ).expect("trigger");
        assert!(store.promote_scratchpad(None).is_err());
        assert_eq!(
            store.scratchpad().expect("resume").folder(),
            Folder::Archive
        );
        assert!(store.pins().expect("pins").contains(&pad.id()));
    }

    #[test]
    fn scratchpad_rolls_back_if_pinning_fails() {
        let store = Store::open_in_memory().expect("store");
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER reject_pin BEFORE INSERT ON settings WHEN NEW.key GLOB 'pin.*'
             BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
            )
            .expect("trigger");
        assert!(store.scratchpad().is_err());
        assert_eq!(store.inbox_count().expect("count"), 0);
        assert!(store.setting(SCRATCHPAD).expect("setting").is_none());
    }
}
