//! Picker-only search. Keep the default ordering stable, especially for actions
//! with external effects. History can only lead to a reviewed retry.
use std::collections::HashSet;

use dashtext_core::ActionRun;

use super::*;

#[derive(Default)]
pub(super) struct Search {
    suggestions: Vec<&'static str>,
    runs: Vec<ActionRun>,
}

impl Search {
    pub(super) fn new(snapshot: &Snapshot, runs: Vec<ActionRun>) -> Self {
        let mut suggestions = Vec::new();
        let content = snapshot.draft.content();
        let selected = content.get(snapshot.selection.clone()).unwrap_or_default();
        let text = if selected.is_empty() {
            content
        } else {
            selected
        };
        // Bound UI work even for a multi-megabyte pasted note. Detection runs
        // once when opening the picker and never invokes external actions.
        let sample = &text[..text.floor_char_boundary(64 * 1024)];
        let mut lines = HashSet::new();
        let mut previous = None;
        let mut duplicate = false;
        let mut unordered = false;
        let mut multiple = false;
        for line in sample.lines().take(1024) {
            if line.trim().is_empty() {
                lines.clear();
                previous = None;
                continue;
            }
            duplicate |= !lines.insert(line);
            multiple |= previous.is_some();
            unordered |= previous.is_some_and(|prior| prior > line);
            previous = Some(line);
        }
        if automation::has_tasks(sample) {
            suggestions.push(".builtin-toggle-tasks");
        } else if multiple {
            if unordered && duplicate {
                suggestions.push(".builtin-sort-unique");
            }
            if duplicate {
                suggestions.push(".builtin-unique-lines");
            }
            if unordered {
                suggestions.push(".builtin-sort-lines");
            }
            if selected.is_empty() {
                suggestions.extend([".builtin-tasks", ".builtin-bullets"]);
            }
        }
        if !selected.is_empty() && !sample.trim().is_empty() {
            suggestions.extend([".builtin-append", ".builtin-prepend"]);
        }
        Self { suggestions, runs }
    }

    fn history(&self, script: &Script, status: Option<bool>) -> Option<usize> {
        self.runs.iter().position(|run| {
            run.filename == favorites::key(script) && status.is_none_or(|s| run.succeeded == s)
        })
    }

    pub(super) fn matches(
        &self,
        preferences: &Preferences,
        scripts: &[Script],
        query: &str,
    ) -> Vec<usize> {
        if let Some(text) = query.strip_prefix('!') {
            let (status, filter) = history_filter(text);
            let mut rows = preferences.matches(scripts, filter);
            rows.retain(|&i| self.history(&scripts[i], status).is_some());
            rows.sort_by_key(|&i| self.history(&scripts[i], status));
            rows
        } else if let Some(text) = query.strip_prefix('?') {
            let mut rows = preferences.matches(scripts, text.trim_start());
            rows.retain(|&i| self.suggestions.contains(&favorites::key(&scripts[i])));
            rows.sort_by_key(|&i| {
                self.suggestions
                    .iter()
                    .position(|&id| id == favorites::key(&scripts[i]))
            });
            rows
        } else {
            preferences.matches(scripts, query)
        }
    }

    pub(super) fn label(&self, script: &Script, query: &str, preferences: &Preferences) -> String {
        let name = preferences.label(script);
        if let Some(text) = query.strip_prefix('!') {
            if let Some(run) = self
                .history(script, history_filter(text).0)
                .and_then(|index| self.runs.get(index))
            {
                return format!("{name} · {}", review::when(run));
            }
        } else if self.suggestions.contains(&favorites::key(script)) {
            return format!("{name} · {}", tr("Suggested"));
        }
        name
    }
}

fn history_filter(text: &str) -> (Option<bool>, &str) {
    let text = text.trim_start();
    let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    match word {
        "failed" => (Some(false), rest.trim_start()),
        "done" => (Some(true), rest.trim_start()),
        _ => (None, text),
    }
}

#[cfg(test)]
mod tests {
    use dashtext_core::Store;
    use dashtext_core::Timestamp;

    use super::*;

    fn fixture(text: &str) -> Snapshot {
        let store = Store::open(Path::new(":memory:")).expect("store");
        Snapshot {
            draft: store
                .create_tagged(text, Folder::Inbox, false, "")
                .expect("draft"),
            selection: 0..0,
            now: chrono::Local::now(),
            answers: std::collections::HashMap::new(),
            target: None,
        }
    }

    #[test]
    fn suggestions_are_selection_aware_and_leave_default_order_alone() {
        let dir = tempfile::tempdir().expect("temp");
        let scripts = all_scripts(dir.path(), |_| {}).expect("scripts");
        let prefs = Preferences::default();
        let mut snap = fixture("1. [x] check\nz\na\nz");
        let search = Search::new(&snap, vec![]);
        assert_eq!(
            search.matches(&prefs, &scripts, ""),
            prefs.matches(&scripts, "")
        );
        assert_eq!(search.suggestions, [".builtin-toggle-tasks"]);
        snap.selection = "1. [x] check\n".len()..snap.draft.content().len();
        let search = Search::new(&snap, vec![]);
        let matches = search.matches(&prefs, &scripts, "? @text/sort");
        assert_eq!(matches.len(), 2);
        assert_eq!(favorites::key(&scripts[matches[0]]), ".builtin-sort-unique");
        assert!(search.suggestions.contains(&".builtin-append"));
        assert!(!search.suggestions.contains(&".builtin-tasks"));
        let code = Search::new(&fixture("```\n- [ ] example\n```"), vec![]);
        assert!(!code.suggestions.contains(&".builtin-toggle-tasks"));
    }

    #[test]
    fn recent_actions_filter_before_deduplication_and_ignore_removed_scripts() {
        let dir = tempfile::tempdir().expect("temp");
        let scripts = all_scripts(dir.path(), |_| {}).expect("scripts");
        let prefs = Preferences::default();
        let run = |filename: &str, succeeded| ActionRun {
            filename: filename.into(),
            succeeded,
            finished_at: Timestamp::now(),
        };
        let search = Search::new(
            &fixture("text"),
            vec![
                run(".builtin-sort-lines", true),
                run("removed", false),
                run(".builtin-quote", false),
                run(".builtin-sort-lines", false),
            ],
        );
        let keys = |query| {
            search
                .matches(&prefs, &scripts, query)
                .into_iter()
                .map(|i| favorites::key(&scripts[i]))
                .collect::<Vec<_>>()
        };
        assert_eq!(keys("!"), [".builtin-sort-lines", ".builtin-quote"]);
        assert_eq!(keys("!failed"), [".builtin-quote", ".builtin-sort-lines"]);
        assert_eq!(keys("!failed @text"), [".builtin-sort-lines"]);
        assert_eq!(keys("!done"), [".builtin-sort-lines"]);
        assert_eq!(keys("! quote"), [".builtin-quote"]);
    }

    #[gpui_kit::test]
    fn history_enter_requires_review_and_escape_keeps_draft(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        use crate::test_support;

        let dir = test_support::init(cx, &["z\na\nz"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let id = cx
            .update_window(window.into(), |_, w, c| {
                drafts.update(c, |drafts, c| {
                    let snapshot = snapshot(drafts, w, c).expect("snapshot");
                    let id = snapshot.draft.id();
                    drafts
                        .library
                        .read(c)
                        .record_action(id, ".builtin-sort-unique", false)
                        .expect("log");
                    open_picker(
                        all_scripts(dir.path(), |_| {}).expect("script list"),
                        Preferences::default(),
                        snapshot,
                        c.weak_entity(),
                        w,
                        c,
                    );
                    id
                })
            })
            .expect("window");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| w.input("!failed", c))
            .expect("query");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| w.press("enter", c))
            .expect("review");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert!(w.has_active_dialog(c));
            w.press("escape", c);
        })
        .expect("cancel");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert!(!w.has_active_dialog(c));
            assert_eq!(
                crate::library::Library::global(c)
                    .read(c)
                    .action_runs(id)
                    .expect("log")
                    .len(),
                1
            );
        })
        .expect("closed");
        assert_eq!(
            test_support::contents(cx, dashtext_core::Scope::All),
            ["z\na\nz"]
        );
    }
}
