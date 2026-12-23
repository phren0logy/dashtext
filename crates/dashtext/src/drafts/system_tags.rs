//! System assignments are independent of Dashtext tags, even when names overlap.
use std::cell::Cell;
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::WindowId;
use gpui_kit::base::Root;
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputState;

use super::tools::buttons;
use super::tools::field;
use super::*;
use crate::heddly;
use crate::i18n::tr;

struct Editor {
    legacy: bool,
    picker: Option<crate::tag_completion::DialogSuggestions>,
    original: Option<Vec<String>>,
    input: Entity<InputState>,
    saving: bool,
    status: &'static str,
}

pub(super) fn edit_current(
    owner: &mut DraftsWindow,
    _: &commands::EditSystemTags,
    window: &mut Window,
    cx: &mut Context<DraftsWindow>,
) {
    if !owner.save_pending(cx) {
        return;
    }
    if let Some(draft) = owner
        .current_draft(cx)
        .filter(|d| d.folder() != Folder::Trash)
    {
        open(draft.id(), window, cx);
    }
}

pub(super) fn open(id: DraftId, window: &mut Window, cx: &mut App) {
    show(id, None, window, cx);
}

pub(crate) fn after_capture(id: DraftId, names: String, window: &mut Window, cx: &mut App) {
    show(id, Some(names), window, cx);
}

fn show(id: DraftId, seed: Option<String>, window: &mut Window, cx: &mut App) {
    // Test windows must never dispatch into the user's running desktop.
    if cfg!(test) {
        compatibility_editor(id, seed, window, cx);
        return;
    }
    let text = if crate::preferences::Preferences::current(cx).draft_suggestions
        == crate::preferences::DraftSuggestions::Off
    {
        String::new()
    } else {
        Library::global(cx)
            .read(cx)
            .draft(id)
            .ok()
            .flatten()
            .map_or_default(|draft| heddly::excerpt(draft.content()))
    };
    let names = seed.clone().unwrap_or_default();
    launch(
        window,
        cx,
        async move { heddly::summon(id, &text, &names).is_ok() },
        move |w, c| {
            if Library::global(c)
                .read(c)
                .draft(id)
                .ok()
                .flatten()
                .is_some_and(|draft| draft.folder() != Folder::Trash)
            {
                compatibility_editor(id, seed, w, c);
            }
        },
    );
}

// Both commands share the same overlay. A weak entry expires on completion,
// including when the originating window disappears during the request.
#[derive(Default)]
struct Openings(Vec<std::rc::Weak<WindowId>>);

impl gpui_kit::Global for Openings {}

pub(super) fn launch(
    window: &mut Window,
    cx: &mut App,
    summon: impl Future<Output = bool> + Send + 'static,
    fallback: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    let id = window.window_handle().window_id();
    let openings = &mut cx.default_global::<Openings>().0;
    openings.retain(|entry| entry.strong_count() > 0);
    if openings
        .iter()
        .any(|entry| entry.upgrade().as_deref() == Some(&id))
    {
        return;
    }
    let token = Rc::new(id);
    openings.push(Rc::downgrade(&token));
    // The Tags dialog can itself launch Heddly. Keep that dialog and its
    // unsaved local edits in place, but never cover a different modal.
    // Most launches are immediate. Give feedback only if the local model
    // or shell takes long enough for a second key press to be tempting.
    let changed = Rc::new(Cell::new(false));
    let stale = Rc::clone(&changed);
    let progress = window.spawn(cx, async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
        if !stale.get() {
            _ = cx.update(|w, c| {
                w.push_notification(
                    Notification::info(tr("Loading system tags…"))
                        .id::<Openings>()
                        .autohide(false),
                    c,
                );
            });
        }
    });
    let focus = window.focused(cx);
    let dialog = window.has_active_dialog(cx);
    window
        .spawn(cx, async move |cx| {
            // Wait for the initiating action (including clearing a saved capture)
            // to finish before observing subsequent changes.
            let Ok(Some(_watch)) = cx.update(|w, c| watch_origin(w, c, Rc::clone(&changed))) else {
                return;
            };
            let opened = cx.background_spawn(summon).await;
            drop(progress);
            _ = cx.update(gpui_kit::component::WindowExt::remove_notification::<Openings>);
            drop(token);
            if !opened && !changed.get() {
                _ = cx.update(|w, c| {
                    if w.focused(c) == focus
                        && w.has_active_dialog(c) == dialog
                        && !w.has_active_sheet(c)
                    {
                        fallback(w, c);
                    }
                });
            }
        })
        .detach();
}

fn watch_origin(window: &Window, cx: &mut App, changed: Rc<Cell<bool>>) -> Option<Subscription> {
    let view = Root::read(window, cx).view().clone();
    if let Ok(owner) = view.clone().downcast::<DraftsWindow>() {
        let editor = owner.read(cx).editor.clone();
        let draft = editor.read(cx).draft_id();
        return Some(cx.observe(&editor, move |editor, c| {
            if editor.read(c).draft_id() != draft {
                changed.set(true);
            }
        }));
    }
    // Body, tag and flag edits all notify the capture view, even if focus
    // never leaves the original text field.
    let capture = view.downcast::<crate::capture::CaptureWindow>().ok()?;
    Some(cx.observe(&capture, move |_, _| changed.set(true)))
}

fn compatibility_editor(id: DraftId, seed: Option<String>, window: &mut Window, cx: &mut App) {
    let title = if seed.is_some() {
        tr("Saved to Inbox · Heddly")
    } else {
        "Heddly"
    };
    let editor = Rc::new(RefCell::new(Editor {
        legacy: false,
        picker: None,
        original: None,
        input: field("", "Work, Travel", window, cx),
        saving: false,
        status: tr("Loading system tags…"),
    }));
    let weak = Rc::downgrade(&editor);
    window.show_dialog(cx, move |dialog, _, cx| {
        let state = editor.borrow();
        let editor = Rc::clone(&editor);
        dialog
            .title(title)
            .keyboard(!state.saving)
            .overlay_closable(!state.saving)
            .close_button(!state.saving)
            .child(LiveRegion::new("heddly-status", state.status))
            .map(|dialog| match &state.picker {
                Some(picker) => dialog
                    .child(picker.render(state.saving, cx))
                    .when(!state.saving, |d| d.footer(buttons(picker.label(cx)))),
                None => dialog.child(Input::new(&state.input).disabled(true)),
            })
            .on_ok(move |_, w, c| save(id, &editor, w, c))
    });
    window
        .spawn(cx, async move |cx| {
            let result = cx.background_spawn(async move { heddly::load(id) }).await;
            _ = cx.update(|w, c| {
                let Some(editor) = weak.upgrade() else { return };
                let mut state = editor.borrow_mut();
                if let Ok((tags, choices)) = result {
                    state.input.update(c, |input, c| {
                        let mut value = tags.join(", ");
                        if !value.is_empty() {
                            value.push_str(", ");
                        }
                        if let Some(seed) = seed.as_ref().filter(|s| !s.trim().is_empty()) {
                            value.push_str(seed);
                        }
                        input.set_value(value, w, c);
                        input.focus(w, c);
                    });
                    state.original = Some(tags);
                    state.legacy = choices.legacy;
                    state.picker = Some(crate::tag_completion::DialogSuggestions::new(
                        &state.input,
                        None,
                        Some(choices),
                        w,
                        c,
                    ));
                    state.status =
                        tr("Separate system tags with commas. Dashtext tags stay unchanged.");
                } else {
                    state.status =
                        tr("Couldn’t load tags. Check that Heddly is installed and initialized.");
                }
                w.refresh();
            });
        })
        .detach();
}

fn save(id: DraftId, editor: &Rc<RefCell<Editor>>, window: &mut Window, cx: &mut App) -> bool {
    let mut state = editor.borrow_mut();
    let Some(original) = &state.original else {
        return false;
    };
    if state.saving
        || state
            .picker
            .as_ref()
            .is_some_and(|picker| picker.accept(window, cx))
    {
        return false;
    }
    let Some(request) = heddly::edit(state.legacy, id, original, &state.input.read(cx).value())
    else {
        return true;
    };
    state.saving = true;
    state.status = tr("Saving system tags…");
    window.refresh();
    let weak = Rc::downgrade(editor);
    window
        .spawn(cx, async move |cx| {
            let result = cx
                .background_spawn(async move { heddly::apply(&request) })
                .await;
            _ = cx.update(|w, c| {
                let Some(editor) = weak.upgrade() else { return };
                if result.is_ok() {
                    w.close_dialog(c);
                } else {
                    let mut state = editor.borrow_mut();
                    state.saving = false;
                    state.status = tr("Couldn’t save system tags. Check the names and retry.");
                    w.refresh();
                }
            });
        })
        .detach();
    false
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::WindowHandle;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::capture::CaptureWindow;
    use crate::test_support;

    fn delayed_failure(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
    ) -> async_channel::Sender<()> {
        let (send, receive) = async_channel::bounded(1);
        cx.update_window(window.into(), |_, w, c| {
            launch(
                w,
                c,
                async move {
                    receive.recv().await.expect("release picker");
                    false
                },
                |w, c| {
                    w.show_dialog(c, |dialog, _, _| dialog.title("Fallback"));
                },
            );
        })
        .expect("window");
        cx.run_until_parked();
        send
    }

    #[gpui_kit::test]
    fn only_one_launch_until_completion_and_retry_is_allowed(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Draft"]);
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let first = delayed_failure(cx, window);
        let duplicate = delayed_failure(cx, window);
        assert!(duplicate.is_closed());
        first.try_send(()).expect("finish");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert!(w.has_active_dialog(c));
            w.close_dialog(c);
        })
        .expect("window");
        let retry = delayed_failure(cx, window);
        retry.try_send(()).expect("retry");
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn fallback_can_open_over_the_original_local_tags_dialog(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Draft"]);
        let (window, owner) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update_window(window.into(), |_, w, c| {
            owner.update(c, |owner, c| owner.edit_tags(w, c));
            w.input("Work", c);
        })
        .expect("local tags");
        cx.run_until_parked();
        let request = delayed_failure(cx, window);
        request.try_send(()).expect("finish");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            w.close_dialog(c);
            assert!(w.has_active_dialog(c), "local tags still open");
            w.press("enter", c);
        })
        .expect("save local tags");
        cx.run_until_parked();
        cx.update(|c| {
            assert_eq!(
                owner.read(c).current_draft(c).expect("draft").tags(),
                ["work"]
            );
        });
    }

    #[gpui_kit::test]
    fn late_failure_does_not_cover_another_draft_or_dialog(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Draft"]);
        let (window, owner) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        for modal in [false, true] {
            let request = delayed_failure(cx, window);
            cx.update_window(window.into(), |_, w, c| {
                if modal {
                    w.show_dialog(c, |dialog, _, _| dialog.title("Other"));
                } else {
                    owner.update(c, |owner, c| owner.new_draft(w, c));
                }
            })
            .expect("window");
            request.try_send(()).expect("finish");
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                if modal {
                    w.close_dialog(c);
                }
                assert!(!w.has_active_dialog(c));
            })
            .expect("window");
        }
    }

    #[gpui_kit::test]
    fn late_failure_leaves_new_capture_alone(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        let (window, capture) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        cx.update_window(window.into(), |_, w, c| {
            capture.update(c, |capture, c| capture.focus_input(w, c));
        })
        .expect("window");
        let request = delayed_failure(cx, window);
        cx.update_window(window.into(), |_, w, c| w.input("Next thought", c))
            .expect("type");
        request.try_send(()).expect("finish");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert!(!w.has_active_dialog(c));
            assert!(capture.focus_handle(c).is_focused(w));
        })
        .expect("window");
    }
}
