//! Preview and commit share the same classification rules. Never overwrite a
//! local draft, including one in Trash, even if it changed after the preview.
use std::collections::HashMap;
use std::collections::HashSet;

use super::DraftId;
use super::Result;
use super::Store;
use super::StoreError;
use crate::ImportDraft;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConflictPolicy {
    #[default]
    Abort,
    Skip,
    KeepBoth,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct ImportPreview {
    pub new: usize,
    pub(crate) duplicates: usize,
    pub conflicts: Vec<DraftId>,
}

impl std::fmt::Display for ImportPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} new, {} unchanged or duplicate, {} conflicting",
            self.new,
            self.duplicates,
            self.conflicts.len()
        )
    }
}

impl Store {
    pub fn preview_import(&self, drafts: &[ImportDraft]) -> Result<ImportPreview> {
        let tx = self.conn.unchecked_transaction()?;
        let result = self.process_import(drafts, None)?;
        tx.commit()?;
        Ok(result)
    }

    #[cfg(test)]
    pub(crate) fn import_drafts(&self, drafts: &[ImportDraft]) -> Result<usize> {
        self.import_with_policy(drafts, ConflictPolicy::Abort)
    }

    pub fn import_with_policy(
        &self,
        drafts: &[ImportDraft],
        policy: ConflictPolicy,
    ) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let result = self.process_import(drafts, Some(policy))?;
        tx.commit()?;
        Ok(result.new
            + if policy == ConflictPolicy::KeepBoth {
                result.conflicts.len()
            } else {
                0
            })
    }

    fn process_import(
        &self,
        drafts: &[ImportDraft],
        policy: Option<ConflictPolicy>,
    ) -> Result<ImportPreview> {
        let mut preview = ImportPreview::default();
        // Borrow only incoming strings, even when the existing library is large.
        let incoming: HashSet<_> = drafts.iter().map(|item| item.draft.content()).collect();
        let mut seen = HashSet::new();
        if !incoming.is_empty() {
            let mut query = self
                .conn
                .prepare("SELECT content FROM drafts WHERE folder!='trash'")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let text: String = row.get(0)?;
                if let Some(&value) = incoming.get(text.as_str()) {
                    seen.insert(value);
                }
            }
        }
        let tracked = self.conn.table_exists(None, "draft_tombstones")?;
        let mut ids = HashMap::new();
        // Process identified notes first so their plain copies are skipped
        // regardless of the lexical order of filenames.
        for item in drafts
            .iter()
            .filter(|d| !d.plain)
            .chain(drafts.iter().filter(|d| d.plain))
        {
            let draft = &item.draft;
            let text = draft.content();
            let known = if item.plain {
                None
            } else if let Some(&prior) = ids.get(&draft.id) {
                Some(prior == text)
            } else if tracked && self.sync_is_deleted(draft.id)? {
                // Explicit Keep Both recovery must allocate a fresh identity.
                Some(false)
            } else {
                // A matching draft in Trash still needs an active copy to recover.
                self.draft(draft.id)?.map(|existing| {
                    existing.folder() != crate::Folder::Trash && existing.content() == text
                })
            };
            let conflict = known == Some(false);
            if known == Some(true) || ((item.plain || conflict) && seen.contains(text)) {
                preview.duplicates += 1;
                continue;
            }
            // A skipped conflict still accounts for its plain copies in the preview.
            seen.insert(text);
            if conflict {
                preview.conflicts.push(draft.id);
                match policy {
                    Some(ConflictPolicy::Abort) => {
                        return Err(StoreError::ImportConflict(draft.id));
                    }
                    Some(ConflictPolicy::Skip) => continue,
                    _ => {}
                }
            } else {
                preview.new += 1;
                ids.insert(draft.id, text);
            }
            if policy.is_some() {
                let mut copy;
                let saved = if conflict {
                    copy = draft.clone();
                    copy.id = DraftId::new();
                    &copy
                } else {
                    draft
                };
                self.insert(saved)?;
                self.replace_tags(saved.id, &saved.tags.join(","))?;
            }
        }
        Ok(preview)
    }
}
