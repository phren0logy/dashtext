//! Append a snapshot without committing the source capture or its metadata.
use dashtext_core::DraftId;
use gpui_kit::App;
use gpui_kit::Window;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;

use crate::i18n::tr;
use crate::library::Library;
use crate::picker;

pub(super) fn choose(text: &str, exclude: Option<DraftId>, w: &mut Window, cx: &mut App) {
    if text.trim().is_empty() {
        w.push_notification(Notification::info(tr("Empty draft")), cx);
        return;
    }
    let library = Library::global(cx);
    let Ok((notes, pins)) = picker::recent(library.read(cx)) else {
        w.push_notification(Notification::error(tr("Couldn’t load drafts.")), cx);
        return;
    };
    let entries = notes
        .iter()
        .filter(|d| Some(d.id()) != exclude)
        .map(|d| picker::Entry::new(d, if pins.contains(&d.id()) { "★  " } else { "" }))
        .collect();
    let text = text.to_owned();
    picker::choose(tr("Append to…"), entries, w, cx, move |id, w, cx| {
        // Capture can target the open editor during its autosave delay. Then
        // extend the latest stored revision atomically, refusing trashed IDs.
        let saved = crate::app::flush_for_sync(id, cx)
            && library
                .update(cx, |lib, cx| lib.extend_draft(id, &text, false, cx))
                .is_ok();
        let message = if saved {
            Notification::success(tr("Done"))
        } else {
            Notification::error(tr("Couldn’t append to draft."))
        };
        w.push_notification(message, cx);
    });
}

#[cfg(test)]
mod tests {
    use dashtext_core::Folder;
    use dashtext_core::Scope;
    use gpui_kit::AppContext as _;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::app;
    use crate::capture::CaptureWindow;
    use crate::instance::Request;
    use crate::test_support;

    #[gpui_kit::test]
    fn append_excludes_source_and_preserves_pending_target(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["Target", "Source"]);
        let source = cx.update(|c| {
            app::init(c);
            let (notes, _) = picker::recent(Library::global(c).read(c)).expect("drafts");
            // If the source isn't filtered it will be the first (pinned) choice.
            Library::global(c)
                .read(c)
                .toggle_pin(notes[0].id())
                .expect("pin");
            app::handle(Request::Draft(notes[1].id()), c);
            notes[0].id()
        });
        cx.run_until_parked();
        let editor = cx.update(|c| c.windows()[0]);
        cx.update_window(editor, |_, w, c| {
            w.press("secondary-end", c);
            w.input(" pending", c);
        })
        .expect("edit");
        cx.run_until_parked();
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        cx.update_window(window.into(), |_, w, c| {
            super::super::show("β  ".into(), Some(source), tr("Result"), w, c);
        })
        .expect("open Send To");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| w.press("5", c))
            .expect("choose append");
        cx.run_until_parked();
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Source", "Target"]
        );
        cx.update_window(window.into(), |_, w, c| w.press("enter", c))
            .expect("append");
        cx.run_until_parked();
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Target pending\nβ  ", "Source"]
        );
    }

    #[gpui_kit::test]
    fn append_refuses_destination_trashed_while_choosing(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["Target"]);
        cx.update(app::init);
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        cx.update_window(window.into(), |_, w, c| choose("skip", None, w, c))
            .expect("choose");
        cx.run_until_parked();
        cx.update(|c| {
            let library = Library::global(c);
            let (notes, _) = picker::recent(library.read(c)).expect("target");
            library
                .update(c, |lib, c| lib.move_to(notes[0].id(), Folder::Trash, c))
                .expect("trash");
        });
        cx.update_window(window.into(), |_, w, c| w.press("enter", c))
            .expect("confirm");
        cx.run_until_parked();
        assert_eq!(test_support::contents(cx, Scope::Trash), ["Target"]);
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
    }
}
