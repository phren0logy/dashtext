//! System assignments are independent of Dashtext tags, even when names overlap.
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputState;

use super::tools::buttons;
use super::tools::field;
use super::*;
use crate::omatags;

struct Editor {
    original: Option<Vec<String>>,
    choices: Vec<String>,
    input: Entity<InputState>,
    saving: bool,
    status: &'static str,
}

pub(super) fn open(id: DraftId, window: &mut Window, cx: &mut App) {
    let editor = Rc::new(RefCell::new(Editor {
        original: None,
        choices: Vec::new(),
        input: field("", "Work, Travel", window, cx),
        saving: false,
        status: "Loading system tags…",
    }));
    let weak = Rc::downgrade(&editor);
    window.open_dialog(cx, move |dialog, _, cx| {
        let state = editor.borrow();
        let editor = Rc::clone(&editor);
        dialog
            .title("Omatags")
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
                        cx,
                    )),
            )
            .when(!state.saving, |dialog| dialog.footer(buttons("Save")))
            .on_ok(move |_, w, c| save(id, &editor, w, c))
    });
    window
        .spawn(cx, async move |cx| {
            let result = cx
                .background_spawn(async move {
                    omatags::get(id).map(|tags| (tags, omatags::vocabulary().unwrap_or_default()))
                })
                .await;
            _ = cx.update(|w, c| {
                let Some(editor) = weak.upgrade() else { return };
                let mut state = editor.borrow_mut();
                if let Ok((tags, choices)) = result {
                    state.input.update(c, |input, c| {
                        input.set_value(tags.join(", "), w, c);
                        input.focus(w, c);
                    });
                    state.original = Some(tags);
                    state.choices = choices;
                    state.status =
                        "Separate system tags with commas. Dashtext tags stay unchanged.";
                } else {
                    state.status =
                        "Couldn’t load tags. Check that Omatags is installed and initialized.";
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
    let Some(request) = omatags::edit(id, original, &state.input.read(cx).value()) else {
        return true;
    };
    state.saving = true;
    state.status = "Saving system tags…";
    state.choices.clear();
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
                    state.status = "Couldn’t save system tags. Check the names and retry.";
                    w.refresh();
                }
            });
        })
        .detach();
    false
}
