//! Split a suggestion into independent edits. Only changing the destination
//! and confirming it can write the staged result to the library.
use std::cell::Cell;
use std::ops::Range;
use std::time::Duration;

use similar::ChangeTag;
use similar::TextDiff;

struct Edit {
    old: Range<usize>,
    new: Range<usize>,
    included: Cell<bool>,
}

pub(super) type Span = (Range<usize>, Range<usize>, bool);

pub(super) struct Edits {
    changes: Vec<Edit>,
    current: Cell<usize>,
}

impl Edits {
    pub(super) fn new(before: &str, after: &str) -> Self {
        let mut changes = Vec::new();
        let (mut old, mut new) = (0, 0);
        let mut change = None;
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(20))
            .diff_unicode_words(before, after);
        for token in diff.iter_all_changes() {
            let n = token.value().len();
            if token.tag() == ChangeTag::Equal {
                if let Some(edit) = change.take() {
                    changes.push(edit);
                }
                old += n;
                new += n;
                continue;
            }
            // Bound the number of styled runs even for adversarial inputs.
            // Whole-document rewrites remain reviewable in one step.
            if changes.len() == 512 {
                changes.clear();
                change = Some(Edit {
                    old: 0..before.len(),
                    new: 0..after.len(),
                    included: Cell::new(true),
                });
                break;
            }
            let edit = change.get_or_insert_with(|| Edit {
                old: old..old,
                new: new..new,
                included: Cell::new(true),
            });
            if token.tag() == ChangeTag::Insert {
                new += n;
                edit.new.end = new;
            } else {
                old += n;
                edit.old.end = old;
            }
        }
        changes.extend(change);
        Self {
            changes,
            current: Cell::new(0),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.changes.len()
    }

    pub(super) fn current(&self) -> usize {
        self.current.get()
    }

    pub(super) fn included(&self) -> bool {
        self.changes
            .get(self.current())
            .is_some_and(|e| e.included.get())
    }

    pub(super) fn toggle(&self) {
        if let Some(change) = self.changes.get(self.current()) {
            change.included.set(!change.included.get());
        }
    }

    pub(super) fn step(&self, next: bool) {
        if self.len() > 0 {
            let advance = if next { 1 } else { self.len() - 1 };
            self.current.set((self.current() + advance) % self.len());
        }
    }

    pub(super) fn fragment(&self, before: &str, after: &str) -> String {
        let Some(edit) = self.changes.get(self.current()) else {
            return String::new();
        };
        format!(
            "{} → {}",
            excerpt(&before[edit.old.clone()]),
            excerpt(&after[edit.new.clone()])
        )
    }

    /// Return the exact staged text and paired byte ranges for highlighting.
    pub(super) fn compose(&self, before: &str, after: &str) -> (String, Vec<Span>) {
        let mut result = String::with_capacity(after.len());
        let mut ranges = Vec::with_capacity(self.len());
        let mut start = 0;
        for edit in &self.changes {
            result.push_str(&before[start..edit.old.start]);
            let pos = result.len();
            let included = edit.included.get();
            result.push_str(if included {
                &after[edit.new.clone()]
            } else {
                &before[edit.old.clone()]
            });
            ranges.push((edit.old.clone(), pos..result.len(), included));
            start = edit.old.end;
        }
        result.push_str(&before[start..]);
        (result, ranges)
    }
}

fn excerpt(text: &str) -> String {
    if text.is_empty() {
        return "∅".into();
    }
    let mut chars = text.chars();
    let mut sample = chars
        .by_ref()
        .take(20)
        .collect::<String>()
        .replace('\n', "↵")
        .replace('\t', "⇥")
        .replace(' ', "·")
        .replace('\r', "␍");
    if chars.next().is_some() {
        sample.push('…');
    }
    sample
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_unicode_crlf_and_independent_word_edits() {
        let old = "😺 café noir\r\n猫\tgreen!  ";
        let new = "😺 thé noir\r\n猫\tblue!  ";
        let changes = Edits::new(old, new);
        assert_eq!(changes.len(), 2);
        assert_eq!(changes.compose(old, new).0, new);
        changes.toggle();
        assert_eq!(changes.compose(old, new).0, "😺 café noir\r\n猫\tblue!  ");
        changes.step(false);
        changes.toggle();
        assert_eq!(changes.compose(old, new).0, old);
        changes.step(true);
        changes.toggle();
        assert_eq!(changes.compose(old, new).0, "😺 thé noir\r\n猫\tgreen!  ");
    }

    #[test]
    fn keep_a_completed_task_while_accepting_a_wording_change() {
        let old = "- [x] I reviewed [plan](./plan.md)\r\n\r\nUse `foo` very carefully.\r\n";
        let new = "- [x] Review [plan](./plan.md)\r\n\r\nUse `foo` carefully.\r\n";
        let edits = Edits::new(old, new);
        assert_eq!(edits.len(), 2);
        edits.toggle();
        assert_eq!(edits.compose(old, new).0, old.replace("very ", ""));
    }

    #[test]
    fn deletion_insertion_and_no_change_round_trip() {
        for (old, new) in [
            ("one\ntwo", "one"),
            ("one", "one\ntwo"),
            ("e\u{301}", "é"),
            ("same", "same"),
            ("foo ", " foo"),
        ] {
            let edits = Edits::new(old, new);
            assert_eq!(edits.compose(old, new).0, new);
            for _ in 0..edits.len() {
                edits.toggle();
                edits.step(true);
            }
            assert_eq!(edits.compose(old, new).0, old);
        }
    }

    #[test]
    fn bounded_large_rewrite_still_reconstructs_both_sides() {
        let old = "a ".repeat(32768);
        let new = "b ".repeat(32768);
        let edits = Edits::new(&old, &new);
        assert!(edits.len() <= 512);
        assert_eq!(edits.compose(&old, &new).0, new);
        for _ in 0..edits.len() {
            edits.toggle();
            edits.step(true);
        }
        assert_eq!(edits.compose(&old, &new).0, old);
    }
}
