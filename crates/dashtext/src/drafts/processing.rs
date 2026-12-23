//! Single-key commands are scoped to a dedicated focus target. Clicking
//! back into the editor or search field immediately restores normal typing.
use gpui_kit::KeyDownEvent;

use super::*;
use crate::i18n::tr;

/// The drafts moved last, with the folders they came from.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct LastMove {
    pub(super) moves: Vec<(DraftId, Folder)>,
    pub(super) to: Folder,
}

const NAVIGATION: &str = "J/K · ↓/↑ · Home/End";

pub(crate) fn processing_keys() -> [(&'static str, &'static str); 9] {
    [
        (NAVIGATION, tr("Navigate")),
        ("A", tr("Archive")),
        ("T", tr("Trash")),
        ("F", tr("Flag")),
        ("G", tr("Tags")),
        ("O", "Heddly"),
        ("Enter", tr("Edit")),
        ("Z", tr("Undo")),
        ("Esc", tr("Exit")),
    ]
}
impl DraftsWindow {
    pub(super) fn offer_undo(
        &mut self,
        message: String,
        movement: LastMove,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_move = Some(movement.clone());
        let owner = cx.weak_entity();
        window.push_notification(
            Notification::new()
                .id::<LastMove>()
                .message(message)
                .action(move |_, _, _| {
                    let owner = owner.clone();
                    let movement = movement.clone();
                    Button::new("undo-move")
                        .label(tr("Undo"))
                        .small()
                        .tooltip_with_action(
                            tr("Undo last move"),
                            &commands::UndoMove,
                            Some(DRAFTS_CONTEXT),
                        )
                        .on_click(move |_, window, cx| {
                            _ = owner.update(cx, |this, cx| {
                                if this.last_move.as_ref() == Some(&movement) {
                                    this.undo_move(window, cx);
                                }
                            });
                        })
                })
                .autohide(true),
            cx,
        );
    }

    pub(super) fn undo_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(last) = self.last_move.clone() else {
            return;
        };
        if !self.save_pending(cx) {
            return;
        }
        let result = self.library.update(cx, |library, cx| {
            library.undo_moves(&last.moves, last.to, cx)
        });
        match result {
            Err(error) => {
                report(window, cx, tr("Couldn’t undo the move."), &error);
                return;
            }
            Ok(restored) => {
                let skipped = last.moves.len() - restored.len();
                if skipped > 0 {
                    let message = if last.moves.len() == 1 {
                        tr("This draft was moved again or deleted.").to_owned()
                    } else {
                        tr("Drafts moved again or deleted since: %1")
                            .replace("%1", &skipped.to_string())
                    };
                    window.push_notification(Notification::warning(message), cx);
                }
                self.show_restored(&restored, window, cx);
            }
        }
        self.last_move = None;
        window.remove_notification::<LastMove>(cx);
    }

    /// Opens the first restored draft in this view and selects the others.
    fn show_restored(&mut self, drafts: &[Draft], window: &mut Window, cx: &mut Context<Self>) {
        // The library's event is delivered only after this update.
        self.reload(window, cx);
        let list = self.list.read(cx).delegate();
        let shown = drafts
            .iter()
            .find(|draft| list.position_of(draft.id()).is_some());
        if let Some(draft) = shown.cloned() {
            self.open(draft, window, cx);
            if !self.processing.is_focused(window) {
                let ids: Vec<_> = drafts.iter().map(Draft::id).collect();
                self.select_many(&ids, window, cx);
            }
        } else if drafts
            .iter()
            .any(|draft| self.editor.read(cx).draft_id() == Some(draft.id()))
        {
            self.open_first(window, cx);
        }
    }

    pub(super) fn process_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.processing.is_focused(window) {
            self.focus_editor(window, cx);
            return;
        }
        if !self.save_pending(cx) {
            return;
        }
        self.show_scope(Scope::Inbox, window, cx);
        self.select_open_draft(window, cx);
        let selected = self.editor.read(cx).draft_id();
        if selected
            .and_then(|id| self.list.read(cx).delegate().position_of(id))
            .is_none()
        {
            self.open_first(window, cx);
        }
        self.library_focused = false;
        self.processing.focus(window, cx);
        cx.notify();
    }

    fn step(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.list.read(cx).delegate();
        let current = self
            .editor
            .read(cx)
            .draft_id()
            .and_then(|id| list.position_of(id))
            .map(|ix| ix.row);
        let row = match key {
            "home" => 0,
            "end" => list.len().saturating_sub(1),
            "j" | "down" => current.map_or(0, |ix| ix + 1),
            _ => current.unwrap_or(0).saturating_sub(1),
        };
        if current == Some(row) {
            return;
        }
        if let Some(draft) = list.draft_at(IndexPath::new(row)).cloned() {
            self.open(draft, window, cx);
        }
    }

    // Another writer can move the open draft out of the Inbox. The editor
    // still shows it after reload, but it is no longer a processing target.
    fn processing_draft<'a>(&self, cx: &'a gpui_kit::App) -> Option<&'a Draft> {
        let list = self.list.read(cx);
        let selected = list.delegate().draft_at(list.selected_index()?)?;
        let draft = self.editor.read(cx).draft()?;
        (draft.folder() == Folder::Inbox && selected.id() == draft.id()).then_some(draft)
    }

    fn process_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if !self.processing.is_focused(window)
            || key.modifiers != gpui_kit::Modifiers::default()
            || self.scope() != Scope::Inbox
        {
            return;
        }
        match key.key.as_str() {
            "escape" => self.focus_editor(window, cx),
            "z" if !event.is_held => self.undo_move(window, cx),
            "j" | "down" | "k" | "up" | "home" | "end" => self.step(&key.key, window, cx),
            _ if event.is_held || self.processing_draft(cx).is_none() => return,
            "enter" => self.focus_editor(window, cx),
            "a" => self.move_current(Folder::Archive, window, cx),
            "t" => self.move_current(Folder::Trash, window, cx),
            "f" => self.toggle_flag(window, cx),
            "g" => window.dispatch_action(commands::EditTags.boxed_clone(), cx),
            "o" => {
                window.dispatch_action(commands::EditSystemTags.boxed_clone(), cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn processing_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let count = self.list.read(cx).delegate().len();
        let target = self.processing_draft(cx);
        let assist = target.and_then(|draft| {
            if draft.content().trim().is_empty() {
                return None;
            }
            crate::guide::action(
                tr("Edit with AI…"),
                &commands::AssistText,
                DRAFTS_CONTEXT,
                window,
                cx,
            )
        });
        h_flex()
            .track_focus(&self.processing)
            .on_key_down(cx.listener(Self::process_key))
            .flex_none()
            .flex_wrap()
            .gap_x_3()
            .px_3()
            .py_2()
            .map(|bar| super::clear_window_buttons(bar, window))
            // Line the text up with those buttons.
            .when(super::has_window_buttons(window), gpui_kit::Styled::py_3)
            .text_xs()
            .bg(cx.theme().accent)
            .text_color(cx.theme().accent_foreground)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{} · {count}", tr("Process Inbox"))),
            )
            .gap_y_1()
            .children(assist)
            .children(
                processing_keys()
                    .into_iter()
                    .filter(|(key, _)| match *key {
                        "Esc" => true,
                        "Z" => self.last_move.is_some(),
                        NAVIGATION => count > 0,
                        _ => target.is_some(),
                    })
                    .map(|(key, label)| crate::guide::hint(label, key.to_owned(), cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::InputEvent as _;
    use gpui_kit::Keystroke;
    use gpui_kit::TestAppContext;
    use gpui_kit::WindowHandle;
    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    fn press(cx: &mut TestAppContext, window: WindowHandle<Root>, keys: &[&str]) {
        for key in keys {
            cx.update_window(window.into(), |_, w, c| match key.strip_prefix("text:") {
                Some(text) => w.input(text, c),
                None => w.press(key, c),
            })
            .expect("drafts window");
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn process_inbox_does_not_trash_an_externally_archived_draft(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["First"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        press(cx, window, &["secondary-alt-i"]);
        let id = cx.update(|c| drafts.read(c).current_draft(c).expect("draft").id());
        dashtext_core::Store::open(&dir.path().join("library.db"))
            .expect("second writer")
            .move_to(id, Folder::Archive)
            .expect("archive elsewhere");
        cx.update(|c| Library::global(c).update(c, Library::reload));
        cx.run_until_parked();
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
        press(cx, window, &["f", "t", "g"]);
        assert_eq!(test_support::contents(cx, Scope::Archive), ["First"]);
        assert!(test_support::contents(cx, Scope::Flagged).is_empty());
        cx.update_window(window.into(), |_, w, c| {
            assert!(!w.has_active_dialog(c));
            assert!(drafts.read(c).processing.is_focused(w));
        })
        .expect("no tag dialog");
        assert!(test_support::contents(cx, Scope::Trash).is_empty());

        // A new arrival must be selected before it can be processed. Undo
        // remains available even when moving it empties the Inbox again.
        cx.update(|c| {
            Library::global(c)
                .update(c, |library, c| library.create("Arrival", false, c))
                .expect("new draft");
        });
        cx.run_until_parked();
        press(cx, window, &["t"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Arrival"]);
        press(cx, window, &["j", "t"]);
        assert_eq!(test_support::contents(cx, Scope::Trash), ["Arrival"]);
        press(cx, window, &["z"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Arrival"]);
        assert_eq!(test_support::contents(cx, Scope::Archive), ["First"]);
    }

    #[gpui_kit::test]
    fn process_inbox_jumps_keep_navigation_focus(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["First", "Second", "Third"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        press(cx, window, &["secondary-alt-i"]);
        for (key, title) in [
            ("end", "First"),
            ("down", "First"),
            ("up", "Second"),
            ("home", "Third"),
            ("k", "Third"),
        ] {
            press(cx, window, &[key]);
            cx.update_window(window.into(), |_, w, c| {
                assert!(drafts.read(c).processing.is_focused(w));
                assert_eq!(
                    drafts.read(c).current_draft(c).expect("draft").content(),
                    title
                );
            })
            .expect("navigation");
        }
        press(cx, window, &["escape", "text:j"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Thirdj", "Second", "First"]
        );
    }

    #[gpui_kit::test]
    fn process_inbox_tag_keys_ignore_repeats_and_leave_typing_alone(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["First"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        press(cx, window, &["secondary-alt-i"]);
        for key in ["g", "o"] {
            cx.update_window(window.into(), |_, w, c| {
                w.render_frame(c);
                w.dispatch_event(
                    KeyDownEvent {
                        keystroke: Keystroke::parse(key).expect("tag key"),
                        is_held: true,
                        prefer_character_input: false,
                    }
                    .to_platform_input(),
                    c,
                );
            })
            .expect("drafts window");
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                assert!(!w.has_active_dialog(c));
                assert!(drafts.read(c).processing.is_focused(w));
            })
            .expect("drafts window");
        }
        press(cx, window, &["escape", "g", "o"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Firstgo"]);
    }

    #[gpui_kit::test]
    fn process_inbox_ai_cancel_returns_to_navigation(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["First", "Second"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        press(
            cx,
            window,
            &["secondary-alt-i", "secondary-j", "text:adjust"],
        );
        cx.update_window(window.into(), |_, w, c| {
            assert!(w.has_active_dialog(c));
        })
        .expect("AI dialog");
        press(cx, window, &["escape", "j"]);
        cx.update_window(window.into(), |_, w, c| {
            assert!(!w.has_active_dialog(c));
            assert!(drafts.read(c).processing.is_focused(w));
            assert_eq!(
                drafts.read(c).current_draft(c).expect("source").content(),
                "First"
            );
        })
        .expect("resume navigation");
        press(cx, window, &["a"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Second"]);
        assert_eq!(test_support::contents(cx, Scope::Archive), ["First"]);
    }

    #[gpui_kit::test]
    fn process_inbox_local_tags_resume_after_cancel_and_save(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["First", "Second"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let current = |cx: &mut TestAppContext| {
            cx.update(|c| drafts.read(c).current_draft(c).expect("draft"))
        };
        press(cx, window, &["secondary-alt-i", "g", "text:go", "escape"]);
        assert!(current(cx).tags().is_empty());
        press(cx, window, &["j"]);
        assert_eq!(current(cx).content(), "First");
        press(cx, window, &["g", "text:go, travel"]);
        assert!(current(cx).tags().is_empty());
        press(cx, window, &["enter"]);
        assert_eq!(current(cx).tags(), ["go", "travel"]);
        press(cx, window, &["f"]);
        assert_eq!(test_support::contents(cx, Scope::Flagged), ["First"]);
    }

    #[gpui_kit::test]
    #[ignore = "requires a new HEDDLY_DB path and heddly on PATH"]
    fn process_inbox_system_tags_require_confirmation(cx: &mut TestAppContext) {
        let path =
            std::path::PathBuf::from(std::env::var_os("HEDDLY_DB").expect("temporary database"));
        assert!(path.is_absolute() && !path.exists());
        assert!(
            std::process::Command::new("heddly")
                .arg("init")
                .output()
                .expect("init")
                .status
                .success()
        );
        let _dir = test_support::init(cx, &["First"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let id = cx.update(|c| drafts.read(c).current_draft(c).expect("draft").id());
        press(cx, window, &["secondary-alt-i", "o", "text:Work", "escape"]);
        assert!(crate::heddly::get(id).expect("system tags").is_empty());
        press(cx, window, &["o", "text:Travel", "enter"]);
        assert_eq!(crate::heddly::get(id).expect("system tags"), ["Travel"]);
        cx.update(|c| {
            assert!(
                drafts
                    .read(c)
                    .current_draft(c)
                    .expect("draft")
                    .tags()
                    .is_empty()
            );
        });
        press(cx, window, &["f"]);
        assert_eq!(test_support::contents(cx, Scope::Flagged), ["First"]);
    }
}
