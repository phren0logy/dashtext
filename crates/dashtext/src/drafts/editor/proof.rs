//! Offline English checks. Only the saved editor starts a Harper worker.
//! The queue holds one waiting snapshot, even when linting trails typing.
mod navigation;

use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use async_channel::Sender;
use dashtext_core::DraftId;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::Focusable as _;
use gpui_kit::HighlightStyle;
use gpui_kit::InteractiveElement as _;
use gpui_kit::ParentElement as _;
use gpui_kit::SharedString;
use gpui_kit::Styled as _;
use gpui_kit::Task;
use gpui_kit::UnderlineStyle;
use gpui_kit::WeakEntity;
use gpui_kit::Window;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::TextDecoration;
use gpui_kit::component::input::TextDecorationCollection;
use gpui_kit::component::list::List;
use gpui_kit::component::list::ListDelegate;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::list::ListState;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::v_flex;
use gpui_kit::div;
use harper_core::Dialect;
use harper_core::Document;
use harper_core::linting::LintGroup;
use harper_core::linting::LintKind;
use harper_core::linting::Linter;
use harper_core::linting::Suggestion;
use harper_core::remove_overlaps;
use harper_core::spell::FstDictionary;

use super::DraftEditor;
use super::EditorRole;
use super::Folder;
use crate::dialogs::Dialogs as _;
use crate::i18n::count_label;
use crate::i18n::tr;
use crate::preferences::Preferences;
use crate::preferences::WritingChecks;

const DICTIONARY: &str = "writing.dictionary";
const LIMIT: usize = 1024 * 1024;

#[derive(Default)]
pub(super) struct Proof {
    task: Option<Task<()>>,
    worker: Option<Sender<Job>>,
    result: Option<Rc<Report>>,
    checking: Check,
    revision: u64,
    menu_row: Option<usize>,
    menu_copyable: bool,
    marks: Option<TextDecorationCollection>,
}

#[derive(Default)]
enum Check {
    #[default]
    Idle,
    Background,
    Review(Range<usize>, Visit),
}

#[derive(Clone, Copy)]
enum Visit {
    List,
    Next,
    Previous,
}

struct Job {
    text: SharedString,
    reply: Sender<Vec<Finding>>,
}

#[derive(Clone)]
struct Report {
    id: DraftId,
    text: SharedString,
    findings: Vec<Finding>,
}

#[derive(Clone)]
struct Finding {
    spelling: bool,
    range: Range<usize>,
    line: usize,
    message: String,
    replacement: Option<String>,
}

fn worker() -> std::io::Result<Sender<Job>> {
    let (tx, rx) = async_channel::bounded::<Job>(1);
    std::thread::Builder::new()
        .name("writing-check".into())
        .spawn(move || {
            let mut group = LintGroup::new_curated(FstDictionary::curated(), Dialect::American);
            while let Ok(job) = rx.recv_blocking() {
                if job.reply.is_closed() {
                    continue;
                }
                let doc = Document::new_markdown_default_curated(&job.text);
                // Parsing a long draft can outlast the pause that triggered it.
                // Avoid starting Harper's expensive lint pass on a stale snapshot.
                if !job.reply.is_closed() {
                    _ = job.reply.try_send(check(&mut group, &job.text, &doc));
                }
            }
        })?;
    Ok(tx)
}

fn check(group: &mut LintGroup, text: &str, doc: &Document) -> Vec<Finding> {
    let mut lints = group.lint(doc);
    remove_overlaps(&mut lints);
    lints.sort_by_key(|l| l.span.start);
    // Sorted, nonoverlapping spans let us convert Harper's scalar offsets to
    // UTF-8 bytes in one pass without allocating an index for the entire draft.
    let mut chars = text.chars();
    let mut scalar = 0;
    let mut byte_at = |index: usize| {
        let count = index.checked_sub(scalar)?;
        if count > 0 {
            chars.nth(count - 1)?;
            scalar = index;
        }
        Some(text.len() - chars.as_str().len())
    };
    let mut line = 1;
    let mut previous = 0;
    lints
        .into_iter()
        .filter_map(|lint| {
            let range = byte_at(lint.span.start)?..byte_at(lint.span.end)?;
            let original = text.get(range.clone())?;
            line += text
                .get(previous..range.start)?
                .bytes()
                .filter(|b| *b == b'\n')
                .count();
            previous = range.start;
            let replacement = lint.suggestions.first().map(|s| match s {
                Suggestion::ReplaceWith(chars) => chars.iter().collect(),
                Suggestion::Remove => String::new(),
                Suggestion::InsertAfter(chars) => {
                    original.chars().chain(chars.iter().copied()).collect()
                }
            });
            Some(Finding {
                spelling: lint.lint_kind == LintKind::Spelling
                    && original.chars().any(char::is_alphabetic)
                    && !original.contains(char::is_whitespace),
                range,
                line,
                message: lint.message,
                replacement,
            })
        })
        .collect()
}

impl Report {
    fn rows(&self, selection: &Range<usize>) -> Vec<usize> {
        self.findings
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                (selection.is_empty()
                    || (selection.start <= f.range.start && f.range.end <= selection.end))
                    .then_some(i)
            })
            .collect()
    }

    fn exclude_words(&mut self, words: &BTreeSet<String>) {
        if !words.is_empty() {
            self.findings.retain(|f| {
                !f.spelling || !words.contains(&self.text[f.range.clone()].to_lowercase())
            });
        }
    }
}

impl DraftEditor {
    fn dictionary(&self, c: &App) -> serde_json::Result<BTreeSet<String>> {
        Ok(self
            .library
            .read(c)
            .setting(DICTIONARY)
            .map(|value| serde_json::from_str(&value))
            .transpose()?
            .unwrap_or_default())
    }

    fn learn_word(&self, word: &str, c: &App) -> anyhow::Result<BTreeSet<String>> {
        let mut words = self.dictionary(c)?;
        words.insert(word.to_lowercase());
        self.library
            .read(c)
            .set_setting(DICTIONARY, &serde_json::to_string(&words)?)?;
        Ok(words)
    }

    fn mark_report(&mut self, report: Rc<Report>, c: &mut Context<Self>) {
        let style = HighlightStyle {
            underline: Some(UnderlineStyle {
                thickness: 1.0.into(),
                color: Some(c.theme().muted_foreground),
                wavy: true,
            }),
            ..Default::default()
        };
        let marks = report
            .findings
            .iter()
            .map(|f| TextDecoration::new(f.range.clone(), style))
            .collect::<Vec<_>>();
        if let Some(layer) = &self.proof.marks {
            layer.set(marks, c);
        } else if !marks.is_empty() {
            self.proof.marks = Some(
                self.input
                    .update(c, |input, c| input.create_decorations_collection(marks, c)),
            );
        }
        self.proof.revision += 1;
        self.proof.menu_row = None;
        self.proof.result = Some(report);
        c.notify();
    }

    fn current_report(&self, report: &Rc<Report>, c: &App) -> bool {
        self.writable() == Some(report.id)
            && self
                .proof
                .result
                .as_ref()
                .is_some_and(|active| Rc::ptr_eq(active, report))
            && self.input.read(c).value() == report.text
    }

    fn apply_finding(
        &self,
        report: &Rc<Report>,
        row: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.current_report(report, c) {
            w.push_notification(
                Notification::info(tr("Draft changed. Check writing again.")),
                c,
            );
            return;
        }
        let f = &report.findings[row];
        self.input.update(c, |input, c| {
            input.focus(w, c);
            input.set_selected_range(f.range.clone(), c);
            if let Some(s) = &f.replacement {
                input.replace(s.clone(), w, c);
            }
        });
    }

    fn dismiss_finding(
        &mut self,
        report: &mut Rc<Report>,
        row: usize,
        learn: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> Option<()> {
        if !self.current_report(report, c) {
            w.close_dialog(c);
            w.push_notification(
                Notification::info(tr("Draft changed. Check writing again.")),
                c,
            );
            return None;
        }
        let words = if learn {
            let Ok(words) = self.learn_word(&report.text[report.findings[row].range.clone()], c)
            else {
                w.push_notification(Notification::error(tr("Could not save the dictionary.")), c);
                return None;
            };
            Some(words)
        } else {
            None
        };
        // Release the editor's reference so a long report can be filtered in place.
        self.proof.result = None;
        let next = Rc::make_mut(report);
        if let Some(words) = words {
            next.exclude_words(&words);
        } else {
            next.findings.remove(row);
        }
        self.mark_report(Rc::clone(report), c);
        Some(())
    }

    fn writable(&self) -> Option<DraftId> {
        self.draft()
            .filter(|d| d.folder() != Folder::Trash)
            .map(dashtext_core::Draft::id)
    }

    pub(super) fn schedule_proof(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.proof.task = None;
        if self.proof.result.take().is_some()
            && let Some(layer) = &self.proof.marks
        {
            layer.clear(cx);
        }
        self.proof.checking = Check::Idle;
        if Preferences::current(cx).writing_checks != WritingChecks::Always
            || self.role != EditorRole::Main
        {
            self.proof.worker = None;
            return;
        }
        if self.writable().is_none() || self.input.read(cx).text().len() > LIMIT {
            return;
        }
        // Long edits defer statistics until autosave. Coalesce the same edits
        // across short pauses, while keeping the initial check on open prompt.
        let delay = if self.summary_pending {
            Duration::from_millis(2500)
        } else {
            Duration::from_millis(900)
        };
        self.proof.task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            _ = cx.update(|w, c| {
                this.update(c, |editor, c| editor.start_check(Check::Background, w, c))
            });
        }));
    }

    fn check_writing(&mut self, visit: Visit, w: &mut Window, c: &mut Context<Self>) {
        // A review or navigation request can arrive during a long background pass. Reuse that pass, but
        // review only if the selection at the time of the request still matches.
        match self.proof.checking {
            Check::Review(..) => return,
            Check::Background => {
                self.proof.checking = Check::Review(self.selection(c), visit);
                c.notify();
                return;
            }
            Check::Idle => {}
        }
        if self.proof.result.is_some() {
            self.visit(visit, w, c);
        } else {
            self.start_check(Check::Review(self.selection(c), visit), w, c);
        }
    }

    fn start_check(&mut self, request: Check, w: &mut Window, c: &mut Context<Self>) {
        let manual = matches!(request, Check::Review(..));
        let Some(id) = self.writable() else { return };
        let input = self.input.read(c);
        if input.text().len() > LIMIT {
            if manual {
                w.push_notification(
                    Notification::info(tr("Writing checks support drafts up to 1 MiB.")),
                    c,
                );
            }
            return;
        }
        let text = input.value();
        if text.trim().is_empty() {
            return;
        }
        let (reply, rx) = async_channel::bounded(1);
        if self.proof.worker.is_none() {
            self.proof.worker = worker().ok();
        }
        if !self.proof.worker.as_ref().is_some_and(|tx| {
            tx.force_send(Job {
                text: text.clone(),
                reply,
            })
            .is_ok()
        }) {
            self.proof.worker = None;
            if manual {
                w.push_notification(Notification::error(tr("Writing check failed.")), c);
            }
            return;
        }
        self.proof.checking = request;
        c.notify();
        self.proof.task = Some(c.spawn_in(w, async move |this, cx| {
            let result = rx.recv().await;
            _ = cx.update(|w, c| {
                this.update(c, |editor, c| {
                    let request = std::mem::take(&mut editor.proof.checking);
                    if Preferences::current(c).writing_checks != WritingChecks::Always {
                        editor.proof.worker = None;
                    }
                    c.notify();
                    if editor.writable() != Some(id) || editor.input.read(c).value() != text {
                        return;
                    }
                    let Ok(findings) = result else {
                        editor.proof.worker = None;
                        if matches!(request, Check::Review(..)) {
                            w.push_notification(
                                Notification::error(tr("Writing check failed.")),
                                c,
                            );
                        }
                        return;
                    };
                    let mut report = Report { id, text, findings };
                    if let Ok(words) = editor.dictionary(c) {
                        report.exclude_words(&words);
                    }
                    editor.mark_report(Rc::new(report), c);
                    if let Check::Review(selection, visit) = request
                        && !w.has_active_dialog(c)
                        && editor.focus_handle(c).is_focused(w)
                        && editor.selection(c) == selection
                    {
                        editor.visit(visit, w, c);
                    }
                })
            });
        }));
    }

    pub(in crate::drafts) fn has_suggestions(&self) -> bool {
        self.proof
            .result
            .as_ref()
            .is_some_and(|r| !r.findings.is_empty())
    }

    pub(in crate::drafts) fn proof_label(&self) -> Option<String> {
        self.writable()?;
        if matches!(self.proof.checking, Check::Review(..)) {
            return Some(tr("Checking writing…").into());
        }
        let n = self.proof.result.as_ref()?.findings.len();
        (n > 0).then(|| count_label(n, "%1 writing suggestion", "%1 writing suggestions"))
    }

    pub(in crate::drafts) fn review_proof(&self, w: &mut Window, c: &mut Context<Self>) {
        let Some(report) = self.proof.result.clone() else {
            return;
        };
        let selection = self.selection(c);
        let rows = report.rows(&selection);
        if rows.is_empty() {
            w.push_notification(Notification::info(tr("No writing suggestions.")), c);
            return;
        }
        let review = Review {
            owner: c.weak_entity(),
            report,
            rows,
            selection,
            selected: None,
        };
        let list = c.new(|c| {
            let mut state = ListState::new(review, w, c).searchable(false);
            state.set_selected_index(Some(IndexPath::new(0)), w, c);
            state
        });
        let focus = list.focus_handle(c);
        w.show_dialog(c, move |dialog, _, c| {
            let keys = list.clone();
            let ignore = list.clone();
            let learn = list.clone();
            let spelling = list
                .read(c)
                .delegate()
                .current()
                .is_some_and(|f| f.spelling);
            dialog
                .title(tr("Check Writing…"))
                .child(
                    div()
                        .text_sm()
                        .child(tr("Enter to apply or select · Esc to cancel")),
                )
                .child(
                    div()
                        .on_key_down(move |e, w, c| {
                            if e.keystroke.modifiers != gpui_kit::Modifiers::default() {
                                return;
                            }
                            let learn = match e.keystroke.key.as_str() {
                                "i" => false,
                                "d" => true,
                                _ => return,
                            };
                            w.prevent_default();
                            c.stop_propagation();
                            if !e.is_held {
                                Review::dismiss(&keys, learn, w, c);
                            }
                        })
                        .child(List::new(&list).h_56()),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            Button::new("ignore-once")
                                .small()
                                .ghost()
                                .label(tr("I  Ignore once"))
                                .on_click(move |_, w, c| Review::dismiss(&ignore, false, w, c)),
                        )
                        .child(
                            Button::new("learn-word")
                                .small()
                                .ghost()
                                .disabled(!spelling)
                                .label(tr("D  Add to dictionary"))
                                .on_click(move |_, w, c| Review::dismiss(&learn, true, w, c)),
                        ),
                )
        });
        focus.focus(w, c);
    }
}

struct Review {
    owner: WeakEntity<DraftEditor>,
    report: Rc<Report>,
    rows: Vec<usize>,
    selection: Range<usize>,
    selected: Option<IndexPath>,
}

impl Review {
    fn current(&self) -> Option<&Finding> {
        self.report
            .findings
            .get(*self.rows.get(self.selected?.row)?)
    }

    fn dismiss(list: &Entity<ListState<Self>>, learn: bool, w: &mut Window, c: &mut App) {
        list.update(c, |state, c| {
            let review = state.delegate_mut();
            let Some(index) = review.selected else { return };
            let Some(&row) = review.rows.get(index.row) else {
                return;
            };
            let report = &mut review.report;
            if learn && !report.findings[row].spelling {
                return;
            }
            let Ok(Some(())) = review.owner.update(c, |editor, c| {
                editor.dismiss_finding(report, row, learn, w, c)
            }) else {
                return;
            };
            review.rows = report.rows(&review.selection);
            if review.rows.is_empty() {
                w.close_dialog(c);
                return;
            }
            let row = index.row.min(review.rows.len() - 1);
            state.set_selected_index(Some(IndexPath::new(row)), w, c);
            state.scroll_to_selected_item(w, c);
            state.focus(w, c);
            c.notify();
        });
    }
}

impl ListDelegate for Review {
    type Item = ListItem;
    fn items_count(&self, _: usize, _: &App) -> usize {
        self.rows.len()
    }
    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        c: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let f = self.report.findings.get(*self.rows.get(ix.row)?)?;
        let change = self.report.change(f);
        Some(
            ListItem::new(("proof", f.range.start)).py_2().child(
                v_flex()
                    .min_w_0()
                    .child(div().truncate().child(format!(
                        "{} · {change}",
                        tr("Line %1").replace("%1", &f.line.to_string())
                    )))
                    .child(
                        div()
                            .text_sm()
                            .text_color(c.theme().muted_foreground)
                            .child(f.message.clone()),
                    ),
            ),
        )
    }
    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }
    fn confirm(&mut self, _: bool, w: &mut Window, c: &mut Context<ListState<Self>>) {
        let Some(&row) = self.selected.and_then(|ix| self.rows.get(ix.row)) else {
            return;
        };
        let report = Rc::clone(&self.report);
        let owner = self.owner.clone();
        w.close_dialog(c);
        w.defer(c, move |w, c| {
            _ = owner.update(c, |editor, c| {
                editor.apply_finding(&report, row, w, c);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::library::Library;
    use crate::test_support;

    #[test]
    fn harper_ranges_are_utf8_and_skip_markdown_code() {
        let text = "🐙 café.\n\nWe will definately go to Zorpfloxia.\n\n`problmcode`\n\n```rust\nlet problmfence = 1;\n```\n\n🐙 café. We will definately";
        let (reply, rx) = async_channel::bounded(1);
        let tx = worker().expect("worker");
        tx.try_send(Job {
            text: text.into(),
            reply,
        })
        .expect("send");
        let results = rx.recv_blocking().expect("response");
        assert!(results.iter().any(|f| f.line == 3
            && &text[f.range.clone()] == "definately"
            && f.replacement.as_deref() == Some("definitely")));
        assert!(results.iter().all(|f| f.line <= 3 || f.line == 11));
        assert!(results.iter().any(|f| f.line == 11
            && f.range.end == text.len()
            && &text[f.range.clone()] == "definately"));
        assert!(
            results
                .iter()
                .any(|f| f.spelling && &text[f.range.clone()] == "Zorpfloxia")
        );
    }

    fn typo() -> Vec<Finding> {
        vec![Finding {
            spelling: true,
            range: 0..3,
            line: 1,
            message: "Spelling".into(),
            replacement: Some("the".into()),
        }]
    }

    #[gpui_kit::test]
    fn writing_modes_debounce_cancel_and_review(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = test_support::open(cx, |w, c| {
            c.new(|c| DraftEditor::new(Library::global(c), w, c))
        });
        cx.update_window(window.into(), |_, w, c| {
            editor.focus_handle(c).focus(w, c);
            w.input("teh", c);
        })
        .expect("type");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        let (tx, rx) = async_channel::bounded(1);
        editor.update(cx, |ed, _| {
            assert!(ed.proof.worker.is_none() && ed.proof.task.is_none());
            ed.proof.worker = Some(tx);
        });
        cx.update(|c| {
            Preferences {
                writing_checks: WritingChecks::Always,
                ..Preferences::default()
            }
            .save(c)
            .expect("save mode");
            Preferences::load(c);
            assert!(Preferences::current(c).writing_checks == WritingChecks::Always);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(850));
        cx.run_until_parked();
        assert!(rx.is_empty());
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        let first: Job = rx.try_recv().expect("initial automatic check");
        cx.update_window(window.into(), |_, w, c| w.press("f7", c))
            .expect("review pending check");
        cx.run_until_parked();
        assert!(rx.is_empty() && !first.reply.is_closed());
        cx.update_window(window.into(), |_, w, c| w.input("!", c))
            .expect("edit");
        cx.run_until_parked();
        assert!(first.reply.is_closed());
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        let next = rx.try_recv().expect("new check");
        assert_eq!(next.text.as_ref(), "teh!");
        next.reply.try_send(typo()).expect("result");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert!(!w.has_active_dialog(c));
            assert!(editor.read(c).proof_label().is_some());
            w.press("f7", c);
        })
        .expect("review");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert!(w.has_active_dialog(c));
            w.press("enter", c);
        })
        .expect("apply");
        cx.run_until_parked();
        assert_eq!(cx.update(|c| editor.read(c).action_text(c)), "the!");
        assert!(cx.update(|c| {
            editor
                .read(c)
                .proof
                .marks
                .as_ref()
                .expect("marks")
                .get_ranges(c)
                .is_empty()
        }));
        cx.update_window(window.into(), |_, w, c| w.press("secondary-z", c))
            .expect("undo");
        cx.run_until_parked();
        assert_eq!(cx.update(|c| editor.read(c).action_text(c)), "teh!");
        cx.update(|c| c.set_global(Preferences::default()));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        assert!(rx.is_closed() && rx.is_empty());
        let (tx, rx) = async_channel::bounded(1);
        editor.update(cx, |ed, _| ed.proof.worker = Some(tx));
        cx.update_window(window.into(), |_, w, c| w.press("f7", c))
            .expect("manual check");
        cx.run_until_parked();
        rx.try_recv()
            .expect("explicit request")
            .reply
            .try_send(typo())
            .expect("reply");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert!(w.has_active_dialog(c));
            w.press("escape", c);
        })
        .expect("cancel");
        cx.run_until_parked();
        assert_eq!(cx.update(|c| editor.read(c).action_text(c)), "teh!");
    }

    #[gpui_kit::test]
    fn long_edits_coalesce_without_delaying_manual_checks(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = test_support::open(cx, |w, c| {
            c.new(|c| DraftEditor::new(Library::global(c), w, c))
        });
        let (tx, rx) = async_channel::bounded(1);
        let mut expected = "A paragraph of Markdown.\n\n".repeat(1500);
        cx.update_window(window.into(), |_, w, c| {
            editor.update(c, |ed, c| {
                ed.restore(expected.clone(), w, c);
                ed.input.update(c, |input, c| {
                    input.focus(w, c);
                    input.set_selected_range(expected.len()..expected.len(), c);
                });
                ed.proof.worker = Some(tx);
            });
            c.set_global(Preferences {
                writing_checks: WritingChecks::Always,
                ..Preferences::default()
            });
        })
        .expect("seed draft");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        let initial = rx.try_recv().expect("initial check");
        for word in ["We ", "will ", "go."] {
            cx.update_window(window.into(), |_, w, c| w.input(word, c))
                .expect("type");
            expected.push_str(word);
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
            assert!(rx.is_empty());
        }
        assert!(initial.reply.is_closed());
        cx.executor().advance_clock(Duration::from_millis(1600));
        cx.run_until_parked();
        let settled = rx.try_recv().expect("one full check after idle");
        assert_eq!(settled.text.as_ref(), expected);
        cx.update_window(window.into(), |_, w, c| w.input("!", c))
            .expect("edit");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| w.press("f7", c))
            .expect("manual check");
        cx.run_until_parked();
        let manual = rx.try_recv().expect("F7 bypasses the idle timer");
        assert_eq!(manual.text.as_ref(), format!("{expected}!"));
        cx.executor().advance_clock(Duration::from_secs(3));
        cx.run_until_parked();
        assert!(settled.reply.is_closed() && !manual.reply.is_closed() && rx.is_empty());
    }

    #[gpui_kit::test]
    fn review_ignores_one_and_learns_only_spelling(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = test_support::open(cx, |w, c| {
            c.new(|c| DraftEditor::new(Library::global(c), w, c))
        });
        let text = "🐙 Zorp zorp Zorp zorp";
        cx.update_window(window.into(), |_, w, c| {
            editor.read(c).input.clone().update(c, |input, c| {
                input.focus(w, c);
                input.replace(text, w, c);
            });
        })
        .expect("seed");
        cx.run_until_parked();
        let marks = cx
            .update_window(window.into(), |_, w, c| {
                editor.update(c, |ed, c| {
                    let findings = [5, 10, 15, 20]
                        .map(|start| Finding {
                            spelling: start != 20,
                            range: start..start + 4,
                            line: 1,
                            message: "Example".into(),
                            replacement: None,
                        })
                        .to_vec();
                    let report = Report {
                        id: ed.writable().expect("draft"),
                        text: text.into(),
                        findings,
                    };
                    ed.mark_report(Rc::new(report), c);
                    ed.review_proof(w, c);
                    ed.proof.marks.clone().expect("underlines")
                })
            })
            .expect("review");
        cx.run_until_parked();
        assert_eq!(
            cx.update(|c| marks.get_ranges(c)),
            [5..9, 10..14, 15..19, 20..24]
        );
        for key in ["down", "i"] {
            cx.update_window(window.into(), |_, w, c| w.press(key, c))
                .expect("ignore");
            cx.run_until_parked();
        }
        assert_eq!(cx.update(|c| marks.get_ranges(c)), [5..9, 15..19, 20..24]);
        assert!(cx.update(|c| editor.read(c).dictionary(c).expect("read").is_empty()));
        for _ in 0..2 {
            cx.update_window(window.into(), |_, w, c| w.press("d", c))
                .expect("learn");
            cx.run_until_parked();
            cx.update(|c| {
                assert_eq!(
                    marks.get_ranges(c),
                    std::iter::once(20..24).collect::<Vec<_>>()
                );
                assert_eq!(
                    editor.read(c).dictionary(c).expect("persisted"),
                    BTreeSet::from(["zorp".into()])
                );
                assert_eq!(editor.read(c).action_text(c), text);
            });
        }
        cx.update_window(window.into(), |_, w, c| w.press("i", c))
            .expect("ignore last");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert!(!w.has_active_dialog(c));
            assert!(marks.get_ranges(c).is_empty());
            assert!(editor.read(c).proof_label().is_none());
            assert_eq!(editor.read(c).action_text(c), text);
        })
        .expect("closed");
    }

    #[gpui_kit::test]
    fn review_filters_selection_and_rejects_changed_text(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = test_support::open(cx, |w, c| {
            c.new(|c| DraftEditor::new(Library::global(c), w, c))
        });
        cx.update_window(window.into(), |_, w, c| {
            editor.read(c).input.clone().update(c, |input, c| {
                input.focus(w, c);
                input.replace("teh word", w, c);
            });
        })
        .expect("seed");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            editor.update(c, |ed, c| {
                ed.proof.result = Some(Rc::new(Report {
                    id: ed.writable().expect("draft"),
                    text: "teh word".into(),
                    findings: typo(),
                }));
                ed.input
                    .update(c, |input, c| input.set_selected_range(4..8, c));
                ed.review_proof(w, c);
                assert!(!w.has_active_dialog(c));
                ed.input
                    .update(c, |input, c| input.set_selected_range(0..3, c));
                ed.review_proof(w, c);
                assert!(w.has_active_dialog(c));
            });
        })
        .expect("review selection");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            editor.update(c, |ed, c| ed.restore("new text".into(), w, c));
            w.press("enter", c);
        })
        .expect("changed during review");
        cx.run_until_parked();
        assert_eq!(cx.update(|c| editor.read(c).action_text(c)), "new text");
    }
}
