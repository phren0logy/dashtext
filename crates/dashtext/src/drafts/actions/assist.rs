//! A single explicit request, scoped to the current selection or draft.
mod cli;
mod client;
mod provider;
mod save;
mod writing;
use std::cell::RefCell;
use std::rc::Rc;

use client::Request;
use gpui_kit::Entity;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::IndentInline;
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputState;
use gpui_kit::component::input::OutdentInline;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::input::TextareaState;
use gpui_kit::component::v_flex;
use provider::Provider;
pub(crate) use save::SAVE_AS_KEY;

use super::review::route::History;
use super::*;
use crate::capture::assist::CaptureSource;
use crate::drafts::tools;
use crate::library::Library;

const SETTING: &str = "assist.server";
pub(super) enum Source {
    Draft(WeakEntity<DraftsWindow>, Box<Snapshot>),
    Capture(CaptureSource),
}

impl Source {
    pub(super) fn text(&self) -> &str {
        match self {
            Self::Draft(_, source) => source.draft.content(),
            Self::Capture(source) => &source.text,
        }
    }

    fn selection(&self) -> &std::ops::Range<usize> {
        match self {
            Self::Draft(_, source) => &source.selection,
            Self::Capture(source) => &source.selection,
        }
    }

    fn check(&self, cx: &App) -> anyhow::Result<()> {
        match self {
            Self::Draft(owner, source) => {
                let entity = owner
                    .upgrade()
                    .context(tr("Draft changed. Preview the action again."))?;
                review::route::check_source(source, entity.read(cx), cx)
            }
            Self::Capture(source) => source.check(cx),
        }
    }
}

struct Form {
    prompt: Entity<TextareaState>,
    script: RefCell<Option<Script>>,
    provider: Provider,
    writing: writing::Writing,
    source: Rc<Source>,
    history: History,
    waiting_focus: gpui_kit::FocusHandle,
    pending: RefCell<Option<async_channel::Sender<()>>>,
}

pub(in crate::drafts) fn open(this: &DraftsWindow, w: &mut Window, c: &mut Context<DraftsWindow>) {
    let Some(source) = snapshot(this, w, c) else {
        return;
    };
    show(None, Source::Draft(c.weak_entity(), Box::new(source)), w, c);
}

pub(crate) fn assist_capture(source: CaptureSource, w: &mut Window, c: &mut App) {
    show(None, Source::Capture(source), w, c);
}

pub(super) fn open_script(
    script: Script,
    source: Snapshot,
    owner: WeakEntity<DraftsWindow>,
    w: &mut Window,
    c: &mut App,
) {
    show(Some(script), Source::Draft(owner, Box::new(source)), w, c);
}

fn show(script: Option<Script>, source: Source, w: &mut Window, c: &mut App) {
    let instruction = script
        .as_ref()
        .and_then(|s| s.action.as_ref())
        .and_then(automation::Action::instruction)
        .unwrap_or_default()
        .to_owned();
    start(
        script,
        Rc::new(source),
        &instruction,
        History::default(),
        w,
        c,
    );
}

// Only restore the instruction. Previous replies and one-use writing
// preferences never become implicit inputs to the next request.
fn start(
    script: Option<Script>,
    source: Rc<Source>,
    instruction: &str,
    history: History,
    w: &mut Window,
    c: &mut App,
) -> Rc<Form> {
    let setting = Library::global(c).read(c).setting(SETTING);
    let provider = Provider::new(setting.as_deref(), w, c);
    let prompt = c.new(|cx| {
        TextareaState::new(w, cx)
            .soft_wrap(true)
            .auto_grow(2, 5)
            .submit_on_enter(true)
            .placeholder(tr("How should this text change?"))
            .default_value(instruction.to_owned())
    });
    let form = Rc::new(Form {
        prompt,
        provider,
        writing: writing::Writing::load(c),
        source,
        history,
        script: RefCell::new(script),
        waiting_focus: c.focus_handle(),
        pending: RefCell::new(None),
    });
    form.detect_clis(w, c);

    let focus = form.prompt.focus_handle(c);
    let dialog_form = Rc::clone(&form);
    w.open_dialog(c, move |dialog, w, c| {
        let form = Rc::clone(&dialog_form);
        let waiting = form.pending.borrow().is_some();
        let mut title = tr("Edit with AI…").to_owned();
        if let Some(script) = form.script.borrow().as_ref() {
            title.push_str(" · ");
            title.push_str(&script.name);
        }
        let dialog = if matches!(*form.source, Source::Capture(_)) {
            dialog.py_2()
        } else {
            dialog
        };
        let dialog = dialog
            .title(title)
            .w(w.rem_size() * 36.)
            .max_w(w.viewport_size().width * 0.94);
        if waiting {
            return dialog
                .child(
                    gpui_kit::div()
                        .track_focus(&form.waiting_focus)
                        .child(tr("Waiting for the model…")),
                )
                .footer(
                    Button::new("stop")
                        .label(format!("{}  Esc", tr("Cancel")))
                        .on_click({
                            let form = Rc::clone(&form);
                            move |_, w, c| {
                                form.pending.take();
                                w.close_dialog(c);
                            }
                        }),
                )
                .on_close(move |_, _, _| {
                    form.pending.take();
                })
                .on_ok(|_, _, _| false);
        }
        dialog
            .child(form.fields(c))
            .footer(tools::buttons(tr("Generate")))
            .on_ok(move |_, w, c| {
                if let Err(err) = form.submit(w, c) {
                    w.push_notification(Notification::error(err.to_string()), c);
                }
                false
            })
    });
    focus.focus(w, c);
    form
}

impl Form {
    fn range(&self) -> std::ops::Range<usize> {
        if self.source.selection().is_empty() {
            0..self.source.text().len()
        } else {
            self.source.selection().clone()
        }
    }

    fn fields(self: &Rc<Self>, c: &App) -> gpui_kit::Div {
        let mut presets = h_flex().flex_wrap().gap_1();
        for (label, instruction) in automation::ai_presets().into_iter().take(3) {
            let field = self.prompt.clone();
            presets = presets.child(Button::new(label).small().label(label).on_click(
                move |_, w, c| {
                    field.update(c, |f, c| f.set_value(instruction, w, c));
                    field.focus_handle(c).focus(w, c);
                },
            ));
        }
        let scope = if !self.source.selection().is_empty() {
            tr("Selected text")
        } else if matches!(*self.source, Source::Capture(_)) {
            tr("Whole capture")
        } else {
            tr("Whole draft")
        };
        let size = tr("%1 bytes").replace("%1", &self.range().len().to_string());
        // In Quick Capture the provider controls may be below the fold.
        let mut summary = format!("{scope} · {size}");
        if matches!(*self.source, Source::Capture(_)) && !flatpak() {
            summary.push_str(" · ");
            summary.push_str(&self.provider.destination(c));
        }
        let form = Rc::clone(self);
        v_flex()
            .gap_2()
            .child(gpui_kit::div().text_sm().child(summary))
            // Keep Tab for navigation, even when the instruction spans several lines.
            .child(
                gpui_kit::div()
                    .capture_action(|_: &IndentInline, w, c| {
                        c.stop_propagation();
                        w.focus_next(c);
                    })
                    .capture_action(|_: &OutdentInline, w, c| {
                        c.stop_propagation();
                        w.focus_prev(c);
                    })
                    .child(Textarea::new(&self.prompt)),
            )
            .child(presets)
            .child(self.writing_buttons().child(self.save_buttons()))
            .child(self.provider_fields())
            .capture_key_down(move |event, w, c| {
                if !form.writing_key(event, w, c) && !form.provider_key(event, w, c) {
                    form.save_shortcut(event, w, c);
                }
            })
    }

    fn submit(self: &Rc<Self>, w: &mut Window, c: &mut App) -> anyhow::Result<()> {
        if self.pending.borrow().is_some() {
            return Ok(());
        }
        ensure!(
            !flatpak(),
            "{}",
            tr("AI editing requires a native installation.")
        );
        let request = Request {
            server: self.provider.read(c)?,
            instruction: self.writing.instruction(&self.prompt.read(c).value(), c)?,
            source: self
                .source
                .text()
                .get(self.range())
                .context("invalid selection")?
                .to_owned(),
        };
        request.validate()?;
        // Do not send a stale selection if the draft changed during review.
        self.source.check(c)?;
        Library::global(c)
            .read(c)
            .set_setting(SETTING, &serde_json::to_string(&request.server)?)?;
        let (tx, rx) = async_channel::bounded(1);
        self.pending.replace(Some(tx));
        self.writing.reset();
        let weak = Rc::downgrade(self);
        self.waiting_focus.focus(w, c);
        w.refresh();
        w.spawn(c, async move |cx| {
            let result = cx.background_spawn(async move { request.run(&rx) }).await;
            _ = cx.update(|w, c| {
                let Some(form) = weak.upgrade() else { return };
                if form.pending.take().is_none() {
                    return;
                }
                if let Ok(text) = result {
                    form.review(text, w, c);
                } else {
                    w.refresh();
                    let message = form.provider.failure();
                    w.push_notification(Notification::error(message), c);
                    form.prompt.focus_handle(c).focus(w, c);
                }
            });
        })
        .detach();
        Ok(())
    }

    fn review(&self, text: String, w: &mut Window, c: &mut App) {
        // Keep the previous review under the refinement dialog until success.
        // Esc, including during a pending request, simply uncovers it.
        w.close_dialog(c);
        if !self.history.is_empty() {
            w.close_dialog(c);
        }
        let source = Rc::clone(&self.source);
        let script = self.script.borrow().clone();
        let instruction = self.prompt.read(c).value();
        let range = self.range();
        let history = self.history.clone();
        w.defer(c, move |w, c| {
            let refine_script = script.clone();
            history.show_ai(
                script.as_ref(),
                Rc::clone(&source),
                (range, text),
                Rc::new(move |previous, w, c| {
                    start(
                        refine_script.clone(),
                        Rc::clone(&source),
                        &instruction,
                        previous,
                        w,
                        c,
                    );
                }),
                w,
                c,
            );
        });
    }
}

fn flatpak() -> bool {
    std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists()
}

#[cfg(test)]
mod tests {
    use dashtext_core::Scope;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn capture_can_return_to_an_earlier_partial_edit(cx: &mut TestAppContext) {
        use crate::capture::CaptureWindow;

        let _dir = test_support::init(cx, &[]);
        let original = "red and big";
        cx.update(|c| {
            Library::global(c)
                .read(c)
                .stash_capture(original, "", false)
                .expect("stash");
        });
        let (window, view) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        cx.update_window(window.into(), |_, w, c| {
            let source = view.update(c, |this, c| {
                Rc::new(Source::Capture(CaptureSource::new(this, c)))
            });
            History::default().show_ai(
                None,
                Rc::clone(&source),
                (0..original.len(), "blue and small".into()),
                Rc::new(move |previous, w, c| {
                    let form = start(None, Rc::clone(&source), "Try again", previous, w, c);
                    form.review("another option".into(), w, c);
                }),
                w,
                c,
            );
        })
        .expect("open");
        cx.run_until_parked();
        // N wraps from the newest suggestion to the oldest, retaining the rejection.
        for key in ["space", "r", "n", "1", "enter"] {
            cx.update_window(window.into(), |_, w, c| w.press(key, c))
                .expect("key");
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
        assert_eq!(
            cx.update(|c| Library::global(c).read(c).capture_buffer().expect("buffer")),
            "red and small"
        );
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
    }

    #[gpui_kit::test]
    fn refine_restores_each_suggestion_and_keeps_typing_in_the_prompt(cx: &mut TestAppContext) {
        let original = "red and big";
        let dir = test_support::init(cx, &[original]);
        let (window, view) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update_window(window.into(), |_, w, c| {
            let source = view.update(c, |this, c| {
                Source::Draft(
                    c.weak_entity(),
                    Box::new(snapshot(this, w, c).expect("snapshot")),
                )
            });
            let source = Rc::new(source);
            // Stand in for a second successful provider call without sending any text.
            History::default().show_ai(
                None,
                Rc::clone(&source),
                (0..original.len(), "blue and small".into()),
                Rc::new(move |previous, w, c| {
                    let form = start(None, Rc::clone(&source), "Shorten", previous, w, c);
                    form.review("gold and tiny".into(), w, c);
                }),
                w,
                c,
            );
        })
        .expect("open");
        cx.run_until_parked();
        let press = |cx: &mut TestAppContext, keys: &[&str]| {
            for key in keys {
                cx.update_window(window.into(), |_, w, c| w.press(key, c))
                    .expect("key");
                cx.executor()
                    .advance_clock(std::time::Duration::from_secs(1));
                cx.run_until_parked();
            }
        };
        // Reject blue in the first suggestion, tiny in the second.
        press(cx, &["space", "1", "r", "right", "space", "p", "n"]);
        // Typing in the nested refinement must never switch the review.
        press(cx, &["r", "secondary-a", "n", "p", "secondary-shift-s"]);
        cx.update_window(window.into(), |_, w, c| w.input("My edit", c))
            .expect("name");
        press(cx, &["enter", "escape", "1", "p", "n", "enter"]);
        let files = discover(&dir.path().join("actions"), |_| {}).expect("actions");
        assert_eq!(
            files[0].action.as_ref().expect("saved").instruction(),
            Some("np")
        );
        assert_eq!(
            cx.update(|c| c.read_from_clipboard().and_then(|i| i.text()))
                .as_deref(),
            Some("gold and big")
        );
        assert_eq!(test_support::contents(cx, Scope::Inbox), [original]);
        cx.update_window(window.into(), |_, w, c| assert!(!w.has_active_dialog(c)))
            .expect("closed");
    }
}
