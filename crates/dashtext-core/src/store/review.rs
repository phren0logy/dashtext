//! Decisions apply to a single comparison on this device. Neither filename
//! ever becomes an instruction to open or write a file.
use std::fmt::Write as _;

use rusqlite::TransactionBehavior;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;

use super::Result;
use super::Store;
use super::StoreError;
use crate::Draft;
use crate::Folder;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Comparison {
    pub folder: String,
    pub name: String,
    pub text: String,
    pub source: String,
    pub original: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewChoice {
    Accept,
    Revise,
    Reject,
    Reopen,
}

impl Comparison {
    /// Callers only construct pairs from visible, enumerated Markdown siblings.
    /// Conflicts require manual reconciliation. Overdue notes alone are not proposals.
    #[must_use]
    pub fn eligible(&self) -> bool {
        if self.name == self.source
            || self.name.contains(".sync-conflict-")
            || self.source.contains(".sync-conflict-")
        {
            return false;
        }
        let mut lines = self.text.lines();
        if lines.next() != Some("---") {
            return false;
        }
        let mut draft = false;
        for line in lines.by_ref() {
            if line == "---" {
                return draft && lines.any(|line| !line.trim().is_empty());
            }
            if let Some(status) = line.strip_prefix("status:") {
                draft = status.trim().trim_matches(['\'', '"']) == "draft";
            }
        }
        false
    }

    fn key(&self) -> String {
        let mut hash = Sha256::new();
        for field in [
            &self.folder,
            &self.name,
            &self.text,
            &self.source,
            &self.original,
        ] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field.as_bytes());
        }
        let mut key = String::from("review.v1.");
        for byte in hash.finalize() {
            _ = write!(key, "{byte:02x}");
        }
        key
    }
}

impl Store {
    pub fn reviewed(&self, pair: &Comparison) -> Result<Option<ReviewChoice>> {
        self.setting(&pair.key())?
            .map(|s| {
                serde_json::from_str(&s)
                    .map_err(|_error| StoreError::Corrupt("Invalid review decision".into()))
            })
            .transpose()
    }

    /// Atomically record a local decision and any requested Inbox copy.
    /// Reopening never deletes or silently reuses a copy that may have been edited.
    pub fn decide(&self, pair: &Comparison, choice: ReviewChoice) -> Result<Option<Draft>> {
        if !pair.eligible() {
            return Err(StoreError::InvalidOperation("Not a reviewable proposal."));
        }
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        if self.reviewed(pair)?.is_some() != (choice == ReviewChoice::Reopen) {
            return Err(StoreError::InvalidOperation(
                "The review decision changed. Refresh and try again.",
            ));
        }
        if choice == ReviewChoice::Reopen {
            self.remove_setting(&pair.key())?;
        } else {
            self.set_setting(
                &pair.key(),
                &serde_json::to_string(&choice)
                    .map_err(|_error| StoreError::InvalidOperation("Could not record decision."))?,
            )?;
        }
        let copy = if matches!(choice, ReviewChoice::Accept | ReviewChoice::Revise) {
            Some(self.create_draft(&pair.text, Folder::Inbox, choice == ReviewChoice::Revise)?)
        } else {
            None
        };
        tx.commit()?;
        Ok(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decisions_are_local_versioned_and_do_not_duplicate_copies() {
        let store = Store::open_in_memory().expect("library");
        let mut pair = Comparison {
            folder: "folder".into(),
            name: "reply.md".into(),
            source: "base.md".into(),
            original: "original".into(),
            text: "---\nstatus: draft\nsources:\n  - resource: ./base.md\n---\nrevision".into(),
        };
        let saved = store
            .decide(&pair, ReviewChoice::Accept)
            .expect("accept")
            .expect("copy");
        assert_eq!(saved.content(), pair.text);
        assert_eq!(saved.folder(), Folder::Inbox);
        assert!(!saved.is_flagged());
        assert!(store.decide(&pair, ReviewChoice::Accept).is_err());
        assert!(
            store
                .decide(&pair, ReviewChoice::Reopen)
                .expect("reopen")
                .is_none()
        );
        assert!(
            store
                .decide(&pair, ReviewChoice::Reject)
                .expect("reject")
                .is_none()
        );
        assert_eq!(
            store.reviewed(&pair).expect("decision"),
            Some(ReviewChoice::Reject)
        );
        pair.original.push('!');
        assert_eq!(store.reviewed(&pair).expect("changed source"), None);
        let revised = store
            .decide(&pair, ReviewChoice::Revise)
            .expect("revise")
            .expect("copy");
        assert!(revised.is_flagged());
        assert_ne!(saved.id(), revised.id());
        pair.folder.push('2');
        assert_eq!(store.reviewed(&pair).expect("other folder"), None);
        store.conn.execute_batch(
            "CREATE TRIGGER fail_copy BEFORE INSERT ON drafts BEGIN SELECT RAISE(ABORT, 'fail'); END;"
        ).expect("simulate failed save");
        assert!(store.decide(&pair, ReviewChoice::Accept).is_err());
        assert_eq!(store.reviewed(&pair).expect("rolled back decision"), None);
        pair.name = "reply.sync-conflict-other.md".into();
        assert!(!pair.eligible());
        assert!(store.decide(&pair, ReviewChoice::Accept).is_err());
    }
}
