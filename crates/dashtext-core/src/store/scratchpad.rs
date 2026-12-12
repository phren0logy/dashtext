//! The scratchpad is a regular draft identified by ID, independent of title or folder.
use super::Draft;
use super::Folder;
use super::Result;
use super::Store;
use super::TransactionBehavior;

const SCRATCHPAD: &str = "scratchpad.id";

impl Store {
    /// Serialize creation so two launchers cannot create duplicate scratchpads.
    /// Leave explicit user changes (including archive and unpin) intact.
    pub fn scratchpad(&self) -> Result<Draft> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        if let Some(id) = self.setting(SCRATCHPAD)?.and_then(|v| v.parse().ok())
            && let Some(draft) = self.draft(id)?
            && draft.folder() != Folder::Trash
        {
            tx.commit()?;
            return Ok(draft);
        }

        let draft = self.create_draft("# Scratchpad\n\n", Folder::Inbox, false)?;
        self.set_setting(SCRATCHPAD, &draft.id().to_string())?;
        self.set_setting(&format!("pin.{}", draft.id()), "1")?;
        tx.commit()?;
        Ok(draft)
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
