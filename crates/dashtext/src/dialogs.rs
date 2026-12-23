//! Open dialogs that Enter confirms and Esc cancels, as their labels promise.
//!
//! GPUI Component moves focus to a new dialog's first button, usually Cancel,
//! where Enter would cancel. Leave focus on the dialog until Tab is pressed,
//! unless the dialog focuses a field itself.
use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::FocusHandle;
use gpui_kit::Window;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::AlertDialog;
use gpui_kit::component::dialog::Dialog;

pub(crate) trait Dialogs {
    fn show_dialog(
        &mut self,
        cx: &mut App,
        build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    );
    fn show_alert(
        &mut self,
        cx: &mut App,
        build: impl Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
    );
}

/// The dialog's own focus handle, until its first frame has been built.
type Pending = Rc<Cell<Option<FocusHandle>>>;

impl Dialogs for Window {
    fn show_dialog(
        &mut self,
        cx: &mut App,
        build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    ) {
        let pending = Pending::default();
        let first = Rc::clone(&pending);
        self.open_dialog(cx, move |dialog, window, cx| {
            keep_focus(&first, window, cx);
            build(dialog, window, cx)
        });
        pending.set(self.focused(cx));
    }

    fn show_alert(
        &mut self,
        cx: &mut App,
        build: impl Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
    ) {
        let pending = Pending::default();
        let first = Rc::clone(&pending);
        self.open_alert_dialog(cx, move |dialog, window, cx| {
            keep_focus(&first, window, cx);
            build(dialog, window, cx)
        });
        pending.set(self.focused(cx));
    }
}

fn keep_focus(pending: &Pending, window: &mut Window, cx: &mut App) {
    let Some(dialog) = pending.take() else { return };
    // This runs just before GPUI Component's own deferred focus change, and
    // the nested call just after it, before the next frame.
    window.defer(cx, move |window, cx| {
        if dialog.is_focused(window) {
            window.defer(cx, move |window, cx| {
                if dialog.contains_focused(window, cx) {
                    dialog.focus(window, cx);
                }
            });
        }
    });
}
