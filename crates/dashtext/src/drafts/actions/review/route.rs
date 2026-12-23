//! Review a result before applying it. AI replies default to a non-editing copy.
mod edits;
mod panel;

use std::cell::Cell;
use std::ops::Range;

use edits::Edits;
use gpui_kit::Action as _;
use gpui_kit::Div;
use gpui_kit::FontWeight;
use gpui_kit::Pixels;
use gpui_kit::ScrollHandle;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::h_flex;

use super::*;
use crate::drafts::actions::assist::Source;

pub(in crate::drafts::actions) type Refine = Rc<dyn Fn(History, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Replace,
    Copy,
    Append,
    New,
}

struct ResultText {
    source: Rc<Source>,
    range: Range<usize>,
    text: String,
    edits: Option<Edits>,
    filename: Option<String>,
    title: String,
    refine: Option<Refine>,
    scroll: ScrollHandle,
}

// A refinement keeps its predecessors in memory only. Each suggestion owns
// its own change decisions, scroll position and instruction. No entry owns
// the history, so closing the last dialog drops the whole session.
#[derive(Clone, Default)]
pub(in crate::drafts::actions) struct History {
    entries: Vec<Rc<ResultText>>,
    current: Cell<usize>,
}

impl History {
    pub(in crate::drafts::actions) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn output(&self) -> &ResultText {
        &self.entries[self.current.get()]
    }

    fn push(&mut self, output: ResultText) {
        if self.entries.len() == 8 {
            self.entries.remove(0);
        }
        self.current.set(self.entries.len());
        self.entries.push(Rc::new(output));
    }

    fn step(&self, next: bool) {
        let len = self.entries.len();
        self.current
            .set((self.current.get() + if next { 1 } else { len - 1 }) % len);
    }
}

pub(in crate::drafts::actions) fn check_source(
    snapshot: &Snapshot,
    this: &DraftsWindow,
    cx: &App,
) -> anyhow::Result<()> {
    let draft = &snapshot.draft;
    let editor = this.editor.read(cx);
    // Opening a draft updates accessed_at on disk without an editor event.
    // The result only depends on the source text, selection and location.
    let selection = editor.selection(cx);
    ensure!(
        editor.draft() == Some(draft)
            && editor.action_text(cx) == draft.content()
            && (selection == snapshot.selection
                || (selection.is_empty() && snapshot.selection.is_empty()))
            && this
                .library
                .read(cx)
                .draft(draft.id())?
                .is_some_and(|current| {
                    current.folder() == draft.folder() && current.content() == draft.content()
                }),
        "{}",
        tr("Draft changed. Preview the action again.")
    );
    Ok(())
}

impl ResultText {
    fn destination(&self, route: Route) -> &'static str {
        match route {
            Route::Replace if self.range != (0..self.source.text().len()) => {
                tr("Replace Selection")
            }
            Route::Replace if matches!(*self.source, Source::Capture(_)) => tr("Replace Capture"),
            Route::Replace => tr("Replace Draft"),
            Route::Copy => tr("Copy"),
            Route::Append => tr("Append to This Draft"),
            Route::New => tr("New Inbox Draft"),
        }
    }

    fn original(&self) -> &str {
        &self.source.text()[self.range.clone()]
    }

    fn apply_and_log(&self, route: Route, window: &mut Window, cx: &mut App) -> anyhow::Result<()> {
        match &*self.source {
            Source::Draft(owner, snapshot) => owner.update(cx, |this, cx| {
                let result = self.commit(snapshot, route, this, window, cx);
                if let Some(filename) = &self.filename
                    && let Err(err) = this.library.read(cx).record_action(
                        snapshot.draft.id(),
                        filename,
                        result.is_ok(),
                    )
                {
                    log::warn!("Could not record action outcome: {err}");
                }
                result
            })?,
            Source::Capture(source) => {
                let text = self.compose()?;
                match route {
                    Route::Copy if source.should_return(&text, cx) => {
                        source.copy_back(&text, window, cx);
                    }
                    Route::Copy => crate::drafts::navigation::copy_text(&text, window, cx),
                    Route::Replace => source.replace(self.range.clone(), &text, window, cx)?,
                    Route::Append | Route::New => anyhow::bail!("invalid capture destination"),
                }
                Ok(())
            }
        }
    }

    fn compose(&self) -> anyhow::Result<String> {
        let text = self.edits.as_ref().map_or_else(
            || self.text.clone(),
            |edits| edits.compose(self.original(), &self.text).0,
        );
        ensure!(
            !text.trim().is_empty() || self.edits.is_none(),
            "{}",
            tr("Empty draft")
        );
        Ok(text)
    }

    fn commit(
        &self,
        snapshot: &Snapshot,
        route: Route,
        this: &mut DraftsWindow,
        window: &mut Window,
        cx: &mut Context<DraftsWindow>,
    ) -> anyhow::Result<()> {
        // A staged AI suggestion can be copied without touching the current draft.
        if route != Route::Copy || self.edits.is_none() {
            check_source(snapshot, this, cx)?;
        }
        let draft = &snapshot.draft;
        let text = self.compose()?;
        let mut out = Outcome::default();
        match route {
            Route::Copy => {
                crate::drafts::navigation::copy_text(&text, window, cx);
                return Ok(());
            }
            Route::New => {
                this.library
                    .update(cx, |lib, cx| lib.create(&text, false, cx))?;
            }
            Route::Append => out.insertion = Some((draft.id(), text, false)),
            Route::Replace => {
                let mut updated = draft.content().to_owned();
                updated.replace_range(self.range.clone(), &text);
                ensure!(!updated.trim().is_empty(), "{}", tr("Empty draft"));
                out.replacement = Some(updated);
            }
        }
        if route != Route::New {
            apply(this, draft, out, window, cx)?;
        }
        window.push_notification(Notification::success(tr("Done")), cx);
        Ok(())
    }
}

fn scroll_preview(key: &str, scroll: &ScrollHandle, window: &mut Window) -> bool {
    let mut offset = scroll.offset();
    let page = scroll.bounds().size.height * 0.9;
    let end = -scroll.max_offset().y;
    offset.y = match key {
        "pageup" => offset.y + page,
        "pagedown" => offset.y - page,
        "up" => offset.y + window.line_height(),
        "down" => offset.y - window.line_height(),
        "home" => Pixels::default(),
        "end" => end,
        _ => return false,
    }
    .clamp(end, Pixels::default());
    scroll.set_offset(offset);
    window.refresh();
    true
}

fn destinations(
    output: &ResultText,
    selected: &Rc<Cell<Route>>,
    keys: &gpui_kit::FocusHandle,
    scroll: ScrollHandle,
) -> Div {
    let capture = matches!(*output.source, Source::Capture(_));
    let choices = [
        ("1", Route::Replace),
        ("2", Route::Copy),
        ("3", Route::Append),
        ("4", Route::New),
    ];
    let count = if capture { 2 } else { choices.len() };
    let key_choice = Rc::clone(selected);
    h_flex()
        .mt_2()
        .flex_wrap()
        .gap_1()
        .key_context("ReviewResult")
        .track_focus(keys)
        .on_key_down(move |event, window, cx| {
            if event.keystroke.modifiers != gpui_kit::Modifiers::default() {
                return;
            }
            if event.keystroke.key == "enter" {
                window.prevent_default();
                cx.stop_propagation();
                if !event.is_held {
                    window.dispatch_action(Confirm { secondary: false }.boxed_clone(), cx);
                }
            } else if scroll_preview(&event.keystroke.key, &scroll, window) {
                cx.stop_propagation();
            } else if let Some((_, route)) = choices[..count]
                .iter()
                .find(|(key, _)| *key == event.keystroke.key)
            {
                key_choice.set(*route);
                cx.stop_propagation();
                window.refresh();
            }
        })
        .children(choices.into_iter().take(count).map(|(key, route)| {
            let label = output.destination(route);
            let selected = Rc::clone(selected);
            Button::new(key)
                .small()
                .ghost()
                .label(format!("{key}  {label}"))
                .selected(selected.get() == route)
                .toggled(selected.get() == route)
                .on_click(move |_, window, _| {
                    selected.set(route);
                    window.refresh();
                })
        }))
}

pub(in crate::drafts::actions) fn show(
    script: Option<&Script>,
    owner: WeakEntity<DraftsWindow>,
    snapshot: Snapshot,
    (range, text): (Range<usize>, String),
    window: &mut Window,
    cx: &mut App,
) {
    History::default().open(
        script,
        Rc::new(Source::Draft(owner, Box::new(snapshot))),
        (range, text),
        None,
        window,
        cx,
    );
}

impl History {
    pub(in crate::drafts::actions) fn show_ai(
        self,
        script: Option<&Script>,
        source: Rc<Source>,
        result: (Range<usize>, String),
        refine: Refine,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.open(script, source, result, Some(refine), window, cx);
    }

    fn open(
        mut self,
        script: Option<&Script>,
        source: Rc<Source>,
        (range, text): (Range<usize>, String),
        refine: Option<Refine>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let ai = script.is_none_or(Script::is_ai);
        let title = if ai {
            tr("Review AI edit")
        } else {
            tr("Preview")
        };
        let title = script.map_or_else(|| title.to_owned(), |s| format!("{title} · {}", s.name));
        let edits = ai.then(|| Edits::new(&source.text()[range.clone()], &text));
        self.push(ResultText {
            title,
            refine,
            scroll: ScrollHandle::new(),
            source,
            range,
            text,
            edits,
            filename: script.map(|s| favorites::key(s).to_owned()),
        });
        let history = Rc::new(self);
        let initial = if ai { Route::Copy } else { Route::Replace };
        let selected = Rc::new(Cell::new(initial));
        let focus = cx.focus_handle();
        let keys = focus.clone();
        window.show_dialog(cx, move |dialog, w, cx| {
            let output = history.output();
            let scroll = &output.scroll;
            let body = div()
                .id("transform-output")
                .max_h_64()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .text_sm();
            let reviewed = Rc::clone(&history);
            let send = move |w: &mut Window, cx: &mut App| match reviewed.output().compose() {
                Ok(text) => {
                    let exclude = match reviewed.output().source.as_ref() {
                        Source::Draft(_, snapshot) => Some(snapshot.draft.id()),
                        Source::Capture(_) => None,
                    };
                    crate::drafts::send::show(text, exclude, tr("Result"), w, cx);
                }
                Err(err) => {
                    w.push_notification(Notification::error(err.to_string()), cx);
                }
            };
            let shortcut = send.clone();
            let routes = destinations(output, &selected, &keys, scroll.clone())
                .on_action(move |_: &crate::commands::SendTo, w, cx| shortcut(w, cx))
                .child(
                    Button::new("send-result")
                        .small()
                        .ghost()
                        .label(tr("Send To…"))
                        .on_click(move |_, w, cx| send(w, cx)),
                );
            let dialog = if let Some(edits) = &output.edits {
                let (comparison, controls) = panel::compare(edits, &history, &selected, w, cx);
                let (dialog, height) = if matches!(*output.source, Source::Capture(_)) {
                    (dialog.py_2(), w.viewport_size().height * 0.32)
                } else {
                    (dialog, w.viewport_size().height * 0.42)
                };
                dialog
                    .w(w.rem_size() * 56.)
                    .max_w(w.viewport_size().width * 0.94)
                    .child(body.max_h(height).child(comparison))
                    .child(controls.child(routes))
            } else {
                dialog
                    .child(body.child(automation::excerpt(&output.text)))
                    .child(routes)
            };
            let current = Rc::clone(&history);
            let selected = Rc::clone(&selected);
            dialog
                .title(output.title.clone())
                .footer(buttons(output.destination(selected.get())))
                .on_ok(move |_, window, cx| {
                    let output = current.output();
                    let route = selected.get();
                    if let Err(err) = output.apply_and_log(route, window, cx) {
                        let mut message = format!("{} {err}", tr("Couldn’t apply the result."));
                        if route != Route::Copy
                            && output.edits.is_some()
                            && output.compose().is_ok()
                        {
                            message.push(' ');
                            message.push_str(tr("Press 2 then Enter to copy the result instead."));
                        }
                        window.push_notification(Notification::error(message), cx);
                        return false;
                    }
                    true
                })
        });
        focus.focus(window, cx);
    }
}
#[cfg(test)]
mod tests {
    use dashtext_core::Scope;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn capture_review_preserves_recovery_and_never_saves_a_draft(cx: &mut TestAppContext) {
        use crate::capture::CaptureWindow;
        use crate::capture::assist::CaptureSource;
        use crate::library::Library;

        let _dir = test_support::init(cx, &[]);
        let original = "β note  ";
        cx.update(|c| {
            Library::global(c)
                .read(c)
                .stash_capture(original, "work", true)
                .expect("stash");
        });
        let (window, view) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        let review = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, w, c| {
                let source = view.update(c, |this, c| CaptureSource::new(this, c));
                History::default().show_ai(
                    None,
                    Rc::new(Source::Capture(source)),
                    (3..7, "draft".into()),
                    Rc::new(|_, _, _| {}),
                    w,
                    c,
                );
            })
            .expect("review");
            cx.run_until_parked();
        };
        let press = |cx: &mut TestAppContext, key: &str| {
            cx.update_window(window.into(), |_, w, c| w.press(key, c))
                .expect("key");
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        };
        let buffer = |cx: &mut TestAppContext| {
            cx.update(|c| Library::global(c).read(c).capture_buffer().expect("buffer"))
        };
        review(cx);
        press(cx, "4");
        press(cx, "enter");
        assert_eq!(
            cx.update(|c| c.read_from_clipboard().and_then(|i| i.text()))
                .as_deref(),
            Some("draft")
        );
        assert_eq!(buffer(cx), original);
        review(cx);
        press(cx, "1");
        press(cx, "escape");
        assert_eq!(buffer(cx), original);
        review(cx);
        press(cx, "1");
        press(cx, "enter");
        assert_eq!(buffer(cx), "β draft  ");
        cx.update(|c| {
            let library = Library::global(c);
            assert_eq!(
                library.read(c).setting("capture.tags").as_deref(),
                Some("work")
            );
            assert_eq!(
                library.read(c).setting("capture.flag").as_deref(),
                Some("1")
            );
        });
        review(cx);
        cx.update_window(window.into(), |_, w, c| {
            view.update(c, |this, c| this.append("more", w, c));
        })
        .expect("external edit");
        press(cx, "1");
        press(cx, "enter");
        assert_eq!(buffer(cx), "β draft  \n\nmore");
        cx.update_window(window.into(), |_, w, c| {
            assert!(w.has_active_dialog(c));
            c.write_to_clipboard(gpui_kit::ClipboardItem::new_string("old".into()));
        })
        .expect("failed replace keeps review");
        press(cx, "2");
        press(cx, "enter");
        assert_eq!(
            cx.update(|c| c.read_from_clipboard().and_then(|i| i.text()))
                .as_deref(),
            Some("draft")
        );
        assert_eq!(buffer(cx), "β draft  \n\nmore");
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
    }

    #[gpui_kit::test]
    fn choose_each_edit_before_copy_replace_or_refine(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Before: red and big. After."]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let reopened = Rc::new(Cell::new(false));
        let begin = |cx: &mut TestAppContext| {
            let reopened = Rc::clone(&reopened);
            cx.update_window(window.into(), |_, w, c| {
                drafts.update(c, |this, c| {
                    let source = snapshot(this, w, c).expect("snapshot");
                    History::default().show_ai(
                        None,
                        Rc::new(Source::Draft(c.weak_entity(), Box::new(source))),
                        (8..19, "blue and small".into()),
                        Rc::new(move |_, _, _| reopened.set(true)),
                        w,
                        c,
                    );
                });
            })
            .expect("open");
            cx.run_until_parked();
        };
        let press = |cx: &mut TestAppContext, keys: &[&str]| {
            for key in keys {
                cx.update_window(window.into(), |_, w, c| w.press(key, c))
                    .expect("key");
                cx.executor()
                    .advance_clock(std::time::Duration::from_secs(1));
                cx.run_until_parked();
            }
        };
        begin(cx);
        // Key repeat must neither confirm nor change the staged choices.
        cx.update_window(window.into(), |_, w, c| {
            use gpui_kit::InputEvent as _;
            w.render_frame(c);
            for key in ["enter", "shift-space"] {
                w.dispatch_event(
                    gpui_kit::KeyDownEvent {
                        keystroke: gpui_kit::Keystroke::parse(key).expect("key"),
                        is_held: true,
                        prefer_character_input: false,
                    }
                    .to_platform_input(),
                    c,
                );
                assert!(w.has_active_dialog(c));
            }
        })
        .expect("review");
        press(cx, &["space", "secondary-shift-d", "1"]);
        assert_eq!(
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
                .as_deref(),
            Some("red and small")
        );
        press(cx, &["enter"]);
        assert_eq!(
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
                .as_deref(),
            Some("red and small")
        );
        begin(cx);
        // Reject the first change and advance, then reject the second in place.
        press(cx, &["shift-space", "space", "enter"]);
        assert_eq!(
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
                .as_deref(),
            Some("red and big")
        );
        begin(cx);
        press(cx, &["right", "space", "1", "r"]);
        assert!(reopened.get());
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Before: red and big. After."]
        );
        begin(cx);
        press(cx, &["left", "space", "1", "enter"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Before: blue and big. After."]
        );
        drop(dir);
    }

    #[gpui_kit::test]
    fn failed_ai_replace_can_still_copy_after_an_external_edit(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Original"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update_window(window.into(), |_, w, c| {
            drafts.update(c, |this, c| {
                let source = snapshot(this, w, c).expect("snapshot");
                show(
                    None,
                    c.weak_entity(),
                    source,
                    (0..8, "Suggestion".into()),
                    w,
                    c,
                );
            });
        })
        .expect("review");
        rusqlite::Connection::open(dir.path().join("library.db"))
            .expect("db")
            .execute("UPDATE drafts SET content='Newer text'", [])
            .expect("external edit");
        for key in ["1", "enter", "2", "enter"] {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                assert!(w.has_active_dialog(c));
                w.press(key, c);
            })
            .expect("review key");
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
        }
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert!(!w.has_active_dialog(c));
            assert_eq!(
                c.read_from_clipboard().and_then(|i| i.text()).as_deref(),
                Some("Suggestion")
            );
        })
        .expect("copy");
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Newer text"]);
    }

    #[gpui_kit::test]
    fn ai_review_in_processing_defaults_to_copy_and_keeps_source_focused(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Earlier", "Source"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let handoff = all_scripts(dir.path(), |_| {})
            .expect("actions")
            .into_iter()
            .find(|s| favorites::key(s) == ".builtin-ai-handoff")
            .expect("handoff");
        let press = |cx: &mut TestAppContext, keys: &[&str]| {
            for key in keys {
                cx.update_window(window.into(), |_, w, c| w.press(key, c))
                    .expect("key");
                cx.executor()
                    .advance_clock(std::time::Duration::from_secs(1));
                cx.run_until_parked();
            }
        };
        let review = |cx: &mut TestAppContext, script: Option<&Script>| {
            cx.update_window(window.into(), |_, w, c| {
                drafts.update(c, |this, c| {
                    assert!(this.processing.is_focused(w));
                    let source = snapshot(this, w, c).expect("snapshot");
                    let end = source.draft.content().len();
                    let id = source.draft.id();
                    show(
                        script,
                        c.weak_entity(),
                        source,
                        (0..end, "Suggestion".into()),
                        w,
                        c,
                    );
                    id
                })
            })
            .expect("review")
        };
        let clipboard = |cx: &mut TestAppContext| {
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
        };
        press(cx, &["secondary-alt-i"]);
        cx.update(|c| c.write_to_clipboard(gpui_kit::ClipboardItem::new_string("old".into())));
        let id = review(cx, None);
        press(cx, &["1", "escape"]);
        assert_eq!(clipboard(cx).as_deref(), Some("old"));
        assert_eq!(review(cx, Some(&handoff)), id);
        press(cx, &["enter"]);
        assert_eq!(clipboard(cx).as_deref(), Some("Suggestion"));
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Source", "Earlier"]
        );
        assert_eq!(review(cx, None), id);
        press(cx, &["4", "enter"]);
        assert_eq!(review(cx, Some(&handoff)), id);
        press(cx, &["1"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Suggestion", "Source", "Earlier"]
        );
        // A failing log write must not discard the user's confirmed edit.
        rusqlite::Connection::open(dir.path().join("library.db"))
            .expect("db")
            .execute_batch("CREATE TRIGGER fail BEFORE INSERT ON action_runs BEGIN SELECT RAISE(ABORT,'busy'); END;")
            .expect("trigger");
        press(cx, &["enter", "a"]);
        assert_eq!(test_support::contents(cx, Scope::Archive), ["Suggestion"]);
        cx.update(|c| {
            let lib = drafts.read(c).library.read(c);
            assert_eq!(
                lib.draft(id).expect("source").expect("draft").folder(),
                Folder::Archive
            );
            let runs = lib.action_runs(id).expect("log");
            assert_eq!(runs.len(), 1);
            assert_eq!(runs[0].filename, favorites::key(&handoff));
            assert!(runs[0].succeeded);
        });
    }

    #[gpui_kit::test]
    fn route_keys_stage_until_confirm_and_preserve_history(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["β\na"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let open = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, w, c| {
                drafts.update(c, |this, c| {
                    let source = snapshot(this, w, c).expect("snapshot");
                    let id = source.draft.id();
                    let sort = all_scripts(dir.path(), |_| {})
                        .expect("actions")
                        .into_iter()
                        .find(|s| favorites::key(s) == ".builtin-sort-lines")
                        .expect("sort");
                    preview(sort, source, c.weak_entity(), false, w, c);
                    id
                })
            })
            .expect("open")
        };
        let press = |cx: &mut TestAppContext, key: &str| {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                assert!(w.has_active_dialog(c), "missing dialog before {key}");
                w.press(key, c);
            })
            .expect("key");
            cx.run_until_parked();
        };
        let clipboard = |cx: &mut TestAppContext| {
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
        };
        cx.update(|c| c.write_to_clipboard(gpui_kit::ClipboardItem::new_string("old".into())));
        let id = open(cx);
        press(cx, "2");
        assert_eq!(clipboard(cx).as_deref(), Some("old"));
        press(cx, "escape");
        assert_eq!(clipboard(cx).as_deref(), Some("old"));
        open(cx);
        press(cx, "2");
        press(cx, "enter");
        assert_eq!(clipboard(cx).as_deref(), Some("a\nβ"));
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["β\na"]);
        open(cx);
        press(cx, "4");
        press(cx, "enter");
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["a\nβ", "β\na"]);
        open(cx);
        press(cx, "3");
        press(cx, "enter");
        assert!(
            test_support::contents(cx, Scope::Inbox)
                .iter()
                .any(|s| s == "β\na\na\nβ")
        );
        open(cx);
        press(cx, "enter");
        assert!(
            test_support::contents(cx, Scope::Inbox)
                .iter()
                .any(|s| s == "a\na\nβ\nβ")
        );
        cx.update(|c| {
            let lib = drafts.read(c).library.read(c);
            assert_eq!(
                lib.history(id).expect("history").first().expect("prior").2,
                "β\na\na\nβ"
            );
            assert_eq!(lib.action_runs(id).expect("log").len(), 4);
        });
        open(cx);
        press(cx, "2");
        dashtext_core::Store::open(&dir.path().join("library.db"))
            .expect("writer")
            .extend_draft(id, "later", false)
            .expect("concurrent edit");
        press(cx, "enter");
        assert_eq!(clipboard(cx).as_deref(), Some("a\nβ"));
        assert!(
            test_support::contents(cx, Scope::Inbox)
                .iter()
                .any(|s| s.ends_with("later"))
        );
    }
}
