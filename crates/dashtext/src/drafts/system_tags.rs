//! System assignments are independent of Dashtext tags, even when names overlap.
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::Task;
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::input::InputState;

use super::tools::buttons;
use super::tools::field;
use super::*;
use crate::i18n::tr;
use crate::omatags;

struct Editor {
    legacy: bool,
    lookup: Task<()>,
    subscription: Option<Subscription>,
    original: Option<Vec<String>>,
    choices: Vec<String>,
    input: Entity<InputState>,
    saving: bool,
    status: &'static str,
}

pub(super) fn open(id: DraftId, window: &mut Window, cx: &mut App) {
    show(id, None, window, cx);
}

pub(crate) fn after_capture(id: DraftId, names: String, window: &mut Window, cx: &mut App) {
    show(id, Some(names), window, cx);
}

fn show(id: DraftId, seed: Option<String>, window: &mut Window, cx: &mut App) {
    let title = if seed.is_some() {
        tr("Saved to Inbox · Omatags")
    } else {
        "Omatags"
    };
    let editor = Rc::new(RefCell::new(Editor {
        legacy: false,
        lookup: Task::ready(()),
        subscription: None,
        original: None,
        choices: Vec::new(),
        input: field("", "Work, Travel", window, cx),
        saving: false,
        status: tr("Loading system tags…"),
    }));
    let weak = Rc::downgrade(&editor);
    window.open_dialog(cx, move |dialog, _, cx| {
        let state = editor.borrow();
        let editor = Rc::clone(&editor);
        dialog
            .title(title)
            .keyboard(!state.saving)
            .overlay_closable(!state.saving)
            .close_button(!state.saving)
            .child(state.status)
            .child(Input::new(&state.input).disabled(state.original.is_none() || state.saving))
            .child(
                h_flex()
                    .flex_wrap()
                    .children(crate::tag_completion::system_buttons(
                        &state.input,
                        &state.choices,
                        state.legacy,
                        cx,
                    )),
            )
            .when(!state.saving, |dialog| dialog.footer(buttons(tr("Save"))))
            .on_ok(move |_, w, c| save(id, &editor, w, c))
    });
    window
        .spawn(cx, async move |cx| {
            let result = cx.background_spawn(async move { omatags::load(id) }).await;
            _ = cx.update(|w, c| {
                let Some(editor) = weak.upgrade() else { return };
                let mut state = editor.borrow_mut();
                if let Ok((tags, choices)) = result {
                    state.input.update(c, |input, c| {
                        let mut value = tags.join(", ");
                        if let Some(seed) = seed.as_ref().filter(|s| !s.trim().is_empty()) {
                            if !value.is_empty() {
                                value.push_str(", ");
                            }
                            value.push_str(seed);
                        }
                        input.set_value(value, w, c);
                        input.focus(w, c);
                    });
                    state.original = Some(tags);
                    state.legacy = choices.legacy;
                    state.choices = choices.names;
                    state.status =
                        tr("Separate system tags with commas. Dashtext tags stay unchanged.");
                    if !state.legacy {
                        state.subscription = Some(observe(&editor, &state.input, w, c));
                    }
                } else {
                    state.status =
                        tr("Couldn’t load tags. Check that Omatags is installed and initialized.");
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
    if state.saving {
        return false;
    }
    let Some(request) = omatags::edit(state.legacy, id, original, &state.input.read(cx).value())
    else {
        return true;
    };
    state.saving = true;
    state.status = tr("Saving system tags…");
    state.lookup = Task::ready(());
    window.refresh();
    let weak = Rc::downgrade(editor);
    window
        .spawn(cx, async move |cx| {
            let result = cx
                .background_spawn(async move { omatags::apply(&request) })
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

fn observe(
    editor: &Rc<RefCell<Editor>>,
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
) -> Subscription {
    let weak = Rc::downgrade(editor);
    window.subscribe(input, cx, move |input, event: &InputEvent, w, c| {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let Some(editor) = weak.upgrade() else { return };
        let mut state = editor.borrow_mut();
        if state.saving {
            return;
        }
        let query = crate::tag_completion::query(&input, c);
        state.choices.clear();
        w.refresh();
        let weak = std::rc::Weak::clone(&weak);
        state.lookup = w.spawn(c, async move |cx| {
            cx.background_executor().timer(omatags::DELAY).await;
            let Ok(result) = cx
                .background_spawn(async move { omatags::suggest(&query) })
                .await
            else {
                return;
            };
            _ = cx.update(|w, _| {
                if let Some(editor) = weak.upgrade() {
                    let mut state = editor.borrow_mut();
                    if result.legacy {
                        return;
                    }
                    state.choices = result.names;
                    w.refresh();
                }
            });
        });
    })
}
