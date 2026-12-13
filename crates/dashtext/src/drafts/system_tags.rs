//! System assignments are independent of Dashtext tags, even when names overlap.
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputState;

use super::tools::buttons;
use super::tools::field;
use super::*;
use crate::i18n::tr;
use crate::omatags;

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
            .map(|draft| omatags::excerpt(draft.content()))
            .unwrap_or_default()
    };
    if !text.is_empty() {
        window.push_notification(
            Notification::info(tr("Opening Omatags with local draft suggestions…")),
            cx,
        );
    }
    let names = seed.clone().unwrap_or_default();
    window
        .spawn(cx, async move |cx| {
            let opened = cx
                .background_spawn(async move { omatags::summon(id, &text, &names).is_ok() })
                .await;
            if !opened {
                _ = cx.update(|w, c| compatibility_editor(id, seed, w, c));
            }
        })
        .detach();
}

fn compatibility_editor(id: DraftId, seed: Option<String>, window: &mut Window, cx: &mut App) {
    let title = if seed.is_some() {
        tr("Saved to Inbox · Omatags")
    } else {
        "Omatags"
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
    window.open_dialog(cx, move |dialog, _, cx| {
        let state = editor.borrow();
        let editor = Rc::clone(&editor);
        dialog
            .title(title)
            .keyboard(!state.saving)
            .overlay_closable(!state.saving)
            .close_button(!state.saving)
            .child(state.status)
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
            let result = cx.background_spawn(async move { omatags::load(id) }).await;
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
    if state.saving
        || state
            .picker
            .as_ref()
            .is_some_and(|picker| picker.accept(window, cx))
    {
        return false;
    }
    let Some(request) = omatags::edit(state.legacy, id, original, &state.input.read(cx).value())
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
