//! Offline English checks. Only the saved editor starts a Harper worker.
//! The queue holds one waiting snapshot, even when linting trails typing.
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use async_channel::Sender;
use dashtext_core::DraftId;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Focusable as _;
use gpui_kit::ParentElement as _;
use gpui_kit::SharedString;
use gpui_kit::Styled as _;
use gpui_kit::Task;
use gpui_kit::WeakEntity;
use gpui_kit::Window;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;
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
use harper_core::linting::Linter;
use harper_core::linting::Suggestion;
use harper_core::remove_overlaps;
use harper_core::spell::FstDictionary;

use super::DraftEditor;
use super::EditorRole;
use super::Folder;
use crate::i18n::count_label;
use crate::i18n::tr;
use crate::preferences::Preferences;
use crate::preferences::WritingChecks;

const LIMIT: usize = 1024 * 1024;

#[derive(Default)]
pub(super) struct Proof {
    task: Option<Task<()>>,
    worker: Option<Sender<Job>>,
    result: Option<Rc<Report>>,
    checking: bool,
}

struct Job {
    text: SharedString,
    reply: Sender<Vec<Finding>>,
}

struct Report {
    id: DraftId,
    text: SharedString,
    findings: Vec<Finding>,
}

struct Finding {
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
                if !job.reply.is_closed() {
                    _ = job.reply.try_send(check(&mut group, &job.text));
                }
            }
        })?;
    Ok(tx)
}

fn check(group: &mut LintGroup, text: &str) -> Vec<Finding> {
    let doc = Document::new_markdown_default_curated(text);
    let mut lints = group.lint(&doc);
    remove_overlaps(&mut lints);
    lints.sort_by_key(|l| l.span.start);
    // Harper counts Unicode scalars. Editor selections use UTF-8 bytes.
    let offsets: Vec<_> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect();
    let mut line = 1;
    let mut previous = 0;
    lints
        .into_iter()
        .filter_map(|lint| {
            let range = *offsets.get(lint.span.start)?..*offsets.get(lint.span.end)?;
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
                range,
                line,
                message: lint.message,
                replacement,
            })
        })
        .collect()
}

impl DraftEditor {
    fn writable(&self) -> Option<DraftId> {
        self.draft()
            .filter(|d| d.folder() != Folder::Trash)
            .map(dashtext_core::Draft::id)
    }

    pub(super) fn schedule_proof(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.proof.task = None;
        self.proof.result = None;
        self.proof.checking = false;
        if Preferences::current(cx).writing_checks != WritingChecks::Always
            || self.role != EditorRole::Main
        {
            self.proof.worker = None;
            return;
        }
        if self.writable().is_none() {
            return;
        }
        self.proof.task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            _ = cx.update(|w, c| this.update(c, |editor, c| editor.start_check(false, w, c)));
        }));
    }

    pub(super) fn check_writing(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.proof.checking {
            return;
        }
        if self.proof.result.is_some() {
            self.review_proof(w, c);
        } else {
            self.start_check(true, w, c);
        }
    }

    fn start_check(&mut self, manual: bool, w: &mut Window, c: &mut Context<Self>) {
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
        let selection = self.selection(c);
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
        self.proof.checking = manual;
        c.notify();
        self.proof.task = Some(c.spawn_in(w, async move |this, cx| {
            let result = rx.recv().await;
            _ = cx.update(|w, c| {
                this.update(c, |editor, c| {
                    editor.proof.checking = false;
                    if Preferences::current(c).writing_checks != WritingChecks::Always {
                        editor.proof.worker = None;
                    }
                    c.notify();
                    if editor.writable() != Some(id) || editor.input.read(c).value() != text {
                        return;
                    }
                    let Ok(findings) = result else {
                        editor.proof.worker = None;
                        if manual {
                            w.push_notification(
                                Notification::error(tr("Writing check failed.")),
                                c,
                            );
                        }
                        return;
                    };
                    editor.proof.result = Some(Rc::new(Report { id, text, findings }));
                    if manual
                        && !w.has_active_dialog(c)
                        && editor.focus_handle(c).is_focused(w)
                        && editor.selection(c) == selection
                    {
                        editor.review_proof(w, c);
                    }
                })
            });
        }));
    }

    pub(in crate::drafts) fn proof_label(&self) -> Option<String> {
        self.writable()?;
        if self.proof.checking {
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
        let rows: Vec<_> = report
            .findings
            .iter()
            .enumerate()
            .filter_map(|(i, f)| {
                (selection.is_empty()
                    || (selection.start <= f.range.start && f.range.end <= selection.end))
                    .then_some(i)
            })
            .collect();
        if rows.is_empty() {
            w.push_notification(Notification::info(tr("No writing suggestions.")), c);
            return;
        }
        let review = Review {
            owner: c.weak_entity(),
            report,
            rows,
            selected: None,
        };
        let list = c.new(|c| {
            let mut state = ListState::new(review, w, c).searchable(false);
            state.set_selected_index(Some(IndexPath::new(0)), w, c);
            state
        });
        let focus = list.focus_handle(c);
        w.open_dialog(c, move |dialog, _, _| {
            dialog
                .title(tr("Check Writing…"))
                .child(
                    div()
                        .text_sm()
                        .child(tr("Enter to apply or select · Esc to cancel")),
                )
                .child(List::new(&list).h_56())
        });
        focus.focus(w, c);
    }
}

struct Review {
    owner: WeakEntity<DraftEditor>,
    report: Rc<Report>,
    rows: Vec<usize>,
    selected: Option<IndexPath>,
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
        let original = self.report.text.get(f.range.clone())?;
        let change = match f.replacement.as_deref() {
            Some("") => tr("Remove “%1”").replace("%1", original),
            Some(s) => format!("{original} → {s}"),
            None => tr("Select “%1”").replace("%1", original),
        };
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
                if editor.writable() != Some(report.id)
                    || editor.input.read(c).value() != report.text
                {
                    w.push_notification(
                        Notification::info(tr("Draft changed. Check writing again.")),
                        c,
                    );
                    return;
                }
                let f = &report.findings[row];
                editor.input.update(c, |input, c| {
                    input.focus(w, c);
                    input.set_selected_range(f.range.clone(), c);
                    if let Some(s) = &f.replacement {
                        input.replace(s.clone(), w, c);
                    }
                });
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
        let text = "🐙 café.\n\nWe will definately go.\n\n`problmcode`\n\n```rust\nlet problmfence = 1;\n```\n";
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
        assert!(results.iter().all(|f| f.line <= 3));
    }

    fn typo() -> Vec<Finding> {
        vec![Finding {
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
            editor
                .read(c)
                .input
                .clone()
                .update(c, |input, c| input.focus(w, c));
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
