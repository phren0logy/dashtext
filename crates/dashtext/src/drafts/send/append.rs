//! Append a snapshot without committing the source capture or its metadata.
use dashtext_core::DraftId;
use gpui_kit::App;
use gpui_kit::ParentElement as _;
use gpui_kit::Window;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;

use crate::dialogs::Dialogs as _;
use crate::i18n::tr;
use crate::library::Library;
use crate::picker;

const STARS: &str = "send.starred-drafts";
const RECENTS: &str = "send.recent-drafts";

fn ids(lib: &Library, key: &str) -> Vec<DraftId> {
    lib.setting(key)
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|s| s.parse().ok())
        .collect()
}

fn save(lib: &Library, key: &str, ids: &[DraftId]) -> anyhow::Result<()> {
    lib.set_setting(
        key,
        &ids.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

pub(super) struct Shortcut {
    pub(super) key: &'static str,
    pub(super) id: DraftId,
    pub(super) title: String,
    pub(super) starred: bool,
    modified: dashtext_core::Timestamp,
}

// Keep the shortcut list stable for this invocation. Never enumerate the
// library just to show Send To, including on a cold Quick Capture.
pub(super) fn shortcuts(lib: &Library, exclude: Option<DraftId>) -> Vec<Shortcut> {
    let stars = ids(lib, STARS);
    let recent = ids(lib, RECENTS);
    let mut results = Vec::new();
    let mut keys = ["7", "8", "9"].into_iter();
    for id in stars.iter().chain(&recent).copied() {
        if Some(id) == exclude || results.iter().any(|s: &Shortcut| s.id == id) {
            continue;
        }
        if let Ok(Some(d)) = lib.draft(id)
            && d.folder() != dashtext_core::Folder::Trash
            && !d.title().is_empty()
        {
            let Some(key) = keys.next() else { break };
            results.push(Shortcut {
                key,
                id,
                title: d.title().chars().take(80).collect(),
                starred: stars.contains(&id),
                modified: d.modified_at(),
            });
            if results.len() == 3 {
                break;
            }
        }
    }
    results
}

fn entries(exclude: Option<DraftId>, cx: &App) -> anyhow::Result<Vec<picker::Entry>> {
    let library = Library::global(cx);
    let lib = library.read(cx);
    let stars = ids(lib, STARS).into_iter().collect();
    let recent = ids(lib, RECENTS);
    picker::append_entries(lib, exclude, &stars, &recent)
}

pub(super) fn manage(exclude: Option<DraftId>, w: &mut Window, cx: &mut App) {
    let Ok(rows) = entries(exclude, cx) else {
        w.push_notification(Notification::error(tr("Couldn’t load drafts.")), cx);
        return;
    };
    picker::choose(tr("Favorite drafts"), rows, w, cx, move |id, w, cx| {
        let library = Library::global(cx);
        let lib = library.read(cx);
        let mut stars = ids(lib, STARS);
        if stars.contains(&id) {
            stars.retain(|other| *other != id);
        } else if lib
            .draft(id)
            .is_ok_and(|draft| draft.is_some_and(|d| d.folder() != dashtext_core::Folder::Trash))
        {
            stars.insert(0, id);
        } else {
            w.push_notification(
                Notification::error(tr("Draft changed. Choose it again.")),
                cx,
            );
            return;
        }
        let notice = if save(lib, STARS, &stars).is_ok() {
            Notification::success(tr("Done"))
        } else {
            Notification::error(tr("Couldn’t save favorites."))
        };
        w.push_notification(notice, cx);
    });
}

pub(super) fn confirm(shortcut: &Shortcut, text: &str, w: &mut Window, cx: &mut App) {
    if text.trim().is_empty() {
        w.push_notification(Notification::info(tr("Empty draft")), cx);
        return;
    }
    let id = shortcut.id;
    let modified = shortcut.modified;
    let title = shortcut.title.clone();
    let text = text.to_owned();
    w.show_dialog(cx, move |dialog, _, _| {
        let title = title.clone();
        let text = text.clone();
        dialog
            .title(tr("Append to…"))
            .child(title.clone())
            .footer(crate::drafts::tools::buttons(tr("Append to draft")))
            .on_ok(move |_, w, cx| {
                let current = Library::global(cx).read(cx).draft(id);
                if current.is_ok_and(|draft| {
                    draft.is_some_and(|d| {
                        d.folder() != dashtext_core::Folder::Trash
                            && d.modified_at() == modified
                            && d.title().chars().take(80).eq(title.chars())
                    })
                }) {
                    append(id, &text, w, cx);
                } else {
                    w.push_notification(
                        Notification::error(tr("Draft changed. Choose it again.")),
                        cx,
                    );
                }
                true
            })
    });
}

pub(super) fn choose(text: &str, exclude: Option<DraftId>, w: &mut Window, cx: &mut App) {
    if text.trim().is_empty() {
        w.push_notification(Notification::info(tr("Empty draft")), cx);
        return;
    }
    let Ok(rows) = entries(exclude, cx) else {
        w.push_notification(Notification::error(tr("Couldn’t load drafts.")), cx);
        return;
    };
    let text = text.to_owned();
    picker::choose(tr("Append to…"), rows, w, cx, move |id, w, cx| {
        append(id, &text, w, cx);
    });
}

fn append(id: DraftId, text: &str, w: &mut Window, cx: &mut App) {
    let library = Library::global(cx);
    // Capture can target the open editor during its autosave delay. Then
    // extend the latest stored revision atomically, refusing trashed IDs.
    let saved = crate::app::flush_for_sync(id, cx)
        && library
            .update(cx, |lib, cx| lib.extend_draft(id, text, false, cx))
            .is_ok();
    let message = if saved {
        let lib = library.read(cx);
        let mut recent = ids(lib, RECENTS);
        recent.retain(|other| *other != id);
        recent.insert(0, id);
        recent.truncate(3);
        if let Err(err) = save(lib, RECENTS, &recent) {
            log::warn!("Could not remember append destination: {err}");
        }
        Notification::success(tr("Done"))
    } else {
        Notification::error(tr("Couldn’t append to draft."))
    };
    w.push_notification(message, cx);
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
    fn favorite_shortcut_requires_confirmation_and_remembers_only_ids(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["Orchid"]);
        cx.update(app::init);
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        let show = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, w, c| {
                super::super::show("β  ".into(), None, tr("Result"), w, c);
            })
            .expect("show");
            cx.run_until_parked();
        };
        let press = |cx: &mut TestAppContext, keys: &[&str]| {
            for key in keys {
                cx.update_window(window.into(), |_, w, c| w.press(key, c))
                    .expect("key");
                cx.run_until_parked();
            }
        };
        show(cx);
        press(cx, &["f2", "d", "enter"]);
        let target = cx.update(|c| {
            let library = Library::global(c);
            let lib = library.read(c);
            let starred = ids(lib, STARS);
            assert_eq!(starred.len(), 1);
            assert!(shortcuts(lib, Some(starred[0])).is_empty());
            assert!(ids(lib, RECENTS).is_empty());
            starred[0]
        });
        show(cx);
        press(cx, &["7", "escape"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Orchid"]);
        show(cx);
        press(cx, &["7", "enter"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Orchid\nβ  "]);
        show(cx);
        press(cx, &["f2", "d", "enter"]);
        cx.update(|c| {
            let lib = Library::global(c);
            assert!(ids(lib.read(c), STARS).is_empty());
            assert_eq!(ids(lib.read(c), RECENTS), [target]);
            assert!(!shortcuts(lib.read(c), None)[0].starred);
        });
        show(cx);
        press(cx, &["7"]);
        cx.update(|c| {
            Library::global(c)
                .update(c, |lib, c| lib.extend_draft(target, "changed", false, c))
                .expect("edit");
        });
        press(cx, &["enter"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Orchid\nβ  \nchanged"]
        );
        show(cx);
        press(cx, &["7"]);
        cx.update(|c| {
            Library::global(c)
                .update(c, |lib, c| lib.move_to(target, Folder::Trash, c))
                .expect("trash");
        });
        press(cx, &["enter"]);
        assert_eq!(
            test_support::contents(cx, Scope::Trash),
            ["Orchid\nβ  \nchanged"]
        );
        cx.update(|c| assert!(shortcuts(Library::global(c).read(c), None).is_empty()));
    }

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
