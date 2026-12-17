//! The pinned macOS backend dispatches native menu clicks to mainWindow.
//! A floating capture can be key while the library behind it remains main.
//! Use panel-only actions so a native command can never edit that library.
use gpui_kit::Action;
use gpui_kit::AnyWindowHandle;
use gpui_kit::App;
use gpui_kit::Menu;
use gpui_kit::MenuItem;
use gpui_kit::Window;
use gpui_kit::WindowId;
use gpui_kit::component::input;

use super::MenuState;
use super::clipboard_item;
use super::native_menus;
use crate::commands;
use crate::i18n::tr;

#[derive(Clone, Action)]
#[action(no_json, no_register)]
struct PanelAction(AnyWindowHandle, &'static (dyn Action + Sync));

impl PartialEq for PanelAction {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 && self.1.partial_eq(other.1)
    }
}

// AppKit can change keyWindow before GPUI delivers the activation event
// that swaps the menu. Ignore stale library commands during that interval.
#[cfg(target_os = "macos")]
pub(crate) fn guard_library(root: gpui_kit::Div) -> gpui_kit::Div {
    use gpui_kit::InteractiveElement as _;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    fn guard<A>(_: &A, _: &mut Window, cx: &mut App) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        if let Some(key) = app.keyWindow()
            && app.mainWindow().as_deref() != Some(&*key)
        {
            cx.stop_propagation();
        }
    }

    root.capture_action(guard::<input::Undo>)
        .capture_action(guard::<input::Redo>)
        .capture_action(guard::<input::Cut>)
        .capture_action(guard::<input::Copy>)
        .capture_action(guard::<input::Paste>)
        .capture_action(guard::<input::SelectAll>)
        .capture_action(guard::<commands::CloseWindow>)
        .capture_action(guard::<commands::ToggleFlag>)
        .capture_action(guard::<commands::SendTo>)
        .capture_action(guard::<commands::EditTags>)
        .capture_action(guard::<commands::AssistText>)
        .capture_action(guard::<commands::ToggleTrash>)
        .capture_action(guard::<commands::ToggleArchive>)
}

#[derive(Default)]
struct Menus {
    library: MenuState,
    panel: Option<AnyWindowHandle>,
}

impl gpui_kit::Global for Menus {}

pub(super) fn init(cx: &mut App) {
    cx.set_global(Menus {
        library: MenuState {
            draft: None,
            trash_is_empty: true,
        },
        panel: None,
    });
    cx.on_action(|command: &PanelAction, cx| {
        let PanelAction(target, action) = *command;
        cx.defer(move |cx| {
            if cx.global::<Menus>().panel == Some(target) {
                _ = target.update(cx, |_, w, cx| {
                    if w.is_window_active() && w.is_action_available(action, cx) {
                        w.dispatch_action(action.boxed_clone(), cx);
                    }
                });
            }
        });
    });
    cx.on_window_closed(|cx, id| restore(id, cx)).detach();
}

pub(super) fn install_library(state: MenuState, cx: &mut App) {
    let menus = cx.default_global::<Menus>();
    menus.library = state;
    if menus.panel.is_none() {
        cx.set_menus(native_menus(state));
    }
}

fn restore(id: WindowId, cx: &mut App) {
    let menus = cx.default_global::<Menus>();
    if menus.panel.is_some_and(|panel| panel.window_id() == id) {
        menus.panel = None;
        let state = menus.library;
        cx.set_menus(native_menus(state));
    }
}

pub(crate) fn activation(window: &Window, flagged: bool, cx: &mut App) {
    let target = window.window_handle();
    if !window.is_window_active() {
        restore(target.window_id(), cx);
        return;
    }
    cx.default_global::<Menus>().panel = Some(target);
    let item = |label: &'static str, action: &'static (dyn Action + Sync)| {
        MenuItem::action(label, PanelAction(target, action))
    };
    cx.set_menus([
        Menu::new("Dashtext").items([MenuItem::action(tr("Quit"), commands::Quit)]),
        Menu::new(tr("File")).items([
            MenuItem::action(tr("Quick Capture…"), commands::QuickCapture),
            clipboard_item(),
            item(tr("Save to Inbox"), &commands::SaveCapture),
            item(tr("Keyboard shortcuts"), &commands::KeyboardShortcuts),
            item(tr("Close Window"), &commands::CloseWindow),
        ]),
        Menu::new(tr("Edit")).items([
            item(tr("Undo"), &input::Undo),
            item(tr("Redo"), &input::Redo),
            MenuItem::separator(),
            item(tr("Cut"), &input::Cut),
            item(tr("Copy"), &input::Copy),
            item(tr("Paste"), &input::Paste),
            item(tr("Select All"), &input::SelectAll),
        ]),
        Menu::new(tr("Draft")).items([
            item(tr("Send To…"), &commands::SendTo),
            item(tr("Tags…"), &commands::EditTags),
            item(
                if flagged { tr("Unflag") } else { tr("Flag") },
                &commands::ToggleFlag,
            ),
            item(tr("Edit with AI…"), &commands::AssistText),
        ]),
    ]);
}

#[cfg(test)]
mod tests {
    use dashtext_core::Folder;
    use gpui_kit::AppContext as _;
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::capture::CaptureWindow;
    use crate::test_support;

    #[gpui_kit::test]
    fn capture_menu_survives_inbox_updates_and_rejects_stale_commands(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        cx.update(init);
        let (handle, _) = test_support::open(cx, |w, c| c.new(|cx| CaptureWindow::new(w, cx)));
        cx.update_window(handle.into(), |_, w, _| w.activate_window())
            .expect("activate");
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, c| activation(w, false, c))
            .expect("menu");
        let target = handle.into();
        let close = PanelAction(target, &commands::CloseWindow);
        cx.update(|c| {
            install_library(
                MenuState {
                    draft: Some((Folder::Inbox, true)),
                    trash_is_empty: true,
                },
                c,
            );
            assert_eq!(c.global::<Menus>().panel, Some(target));
            restore(target.window_id(), c);
            c.dispatch_action(&close);
        });
        cx.run_until_parked();
        assert_eq!(cx.update(|c| c.windows().len()), 1);
        cx.update_window(target, |_, w, c| activation(w, true, c))
            .expect("reactivate");
        cx.update(|c| c.dispatch_action(&close));
        cx.run_until_parked();
        assert!(cx.update(|c| c.windows().is_empty()));
        assert!(cx.update(|c| c.global::<Menus>().panel.is_none()));
    }
}
