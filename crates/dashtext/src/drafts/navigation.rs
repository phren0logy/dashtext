use dashtext_core::Batch;
use gpui_kit::ClipboardItem;
use gpui_kit::component::input::Input;
use gpui_kit::component::list::List;
use gpui_kit::component::select::Select;

use super::*;
use crate::i18n::tr;
use crate::picker::Entry;
use crate::picker::Picker;
use crate::picker::{
    self,
};

#[derive(Clone, Copy)]
enum Mode {
    Recent,
    Links,
    Templates,
}

// Preserve whitespace, including a selection made entirely of spaces. An
// invalid selection must never cause more text to be copied than requested.
pub(super) fn copy_source(text: &str, selection: std::ops::Range<usize>) -> &str {
    if selection.is_empty() {
        text
    } else {
        text.get(selection).unwrap_or_default()
    }
}

pub(super) fn copy_text(text: &str, window: &mut Window, cx: &mut gpui_kit::App) {
    let message = if text.is_empty() {
        tr("Empty draft")
    } else {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
        tr("Copied")
    };
    window.push_notification(Notification::info(message), cx);
}

impl DraftsWindow {
    pub(super) fn navigation_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &commands::QuickOpen, w, c| {
            this.choose_draft(Mode::Recent, w, c);
        }))
        .on_action(cx.listener(|this, _: &commands::LinkedDrafts, w, c| {
            this.choose_draft(Mode::Links, w, c);
        }))
        .on_action(cx.listener(|this, _: &commands::FromTemplate, w, c| {
            this.choose_draft(Mode::Templates, w, c);
        }))
        .on_action(cx.listener(|this, _: &commands::BulkEdit, w, c| this.bulk(w, c)))
        .on_action(cx.listener(|this, _: &commands::DailyNote, w, c| {
            if !this.save_pending(c) {
                return;
            }
            match this.library.update(c, Library::daily) {
                Ok(d) => this.open_id(d.id(), w, c),
                Err(e) => report(w, c, tr("Couldn’t open today’s note."), &e),
            }
        }))
        .on_action(cx.listener(|this, _: &commands::TogglePin, w, c| {
            if !this.save_pending(c) {
                return;
            }
            let Some(d) = this.current_draft(c) else {
                return;
            };
            match this.library.read(c).toggle_pin(d.id()) {
                Ok(pinned) => {
                    this.update_list(w, c, |list| {
                        if pinned {
                            list.pins.insert(d.id());
                        } else {
                            list.pins.remove(&d.id());
                        }
                    });
                    w.push_notification(
                        Notification::info(if pinned {
                            tr("Pinned in Quick Open")
                        } else {
                            tr("Unpinned")
                        }),
                        c,
                    );
                }
                Err(e) => report(w, c, tr("Couldn’t change pin."), &e),
            }
        }))
        .on_action(cx.listener(|this, _: &commands::SendTo, w, c| {
            let editor = this.editor.read(c);
            send::source(
                &editor.action_text(c),
                editor.selection(c),
                editor.draft_id(),
                tr("Whole draft"),
                w,
                c,
            );
        }))
        .on_action(
            cx.listener(|this, _: &commands::CopySelectionOrDraft, w, c| {
                let editor = this.editor.read(c);
                copy_text(
                    copy_source(&editor.action_text(c), editor.selection(c)),
                    w,
                    c,
                );
            }),
        )
        .on_action(cx.listener(|this, _: &commands::CopyLink, w, c| {
            if !this.save_pending(c) {
                return;
            }
            if let Some(d) = this.current_draft(c) {
                c.write_to_clipboard(ClipboardItem::new_string(format!(
                    "dashtext://open/{}",
                    d.id()
                )));
                w.push_notification(Notification::info(tr("Copied draft link")), c);
            }
        }))
    }

    pub(crate) fn open_id(&mut self, id: DraftId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_pending(cx) {
            return;
        }
        match self.library.read(cx).draft(id) {
            Ok(Some(d)) => {
                self.show_scope(
                    if d.folder() == Folder::Trash {
                        Scope::Trash
                    } else {
                        Scope::All
                    },
                    window,
                    cx,
                );
                self.reload(window, cx);
                self.open(d, window, cx);
                self.focus_editor(window, cx);
            }
            _ => window.push_notification(Notification::error(tr("Draft unavailable.")), cx),
        }
    }

    fn choose_draft(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_pending(cx) {
            return;
        }
        let (drafts, pins) = match picker::recent(self.library.read(cx)) {
            Ok(notes) => notes,
            Err(e) => {
                report(window, cx, tr("Couldn’t load drafts."), &e);
                return;
            }
        };
        let current = self.current_draft(cx);
        let entries: Vec<_> = drafts
            .iter()
            .filter_map(|d| {
                let prefix = match mode {
                    Mode::Recent => {
                        if pins.contains(&d.id()) {
                            "★  "
                        } else {
                            ""
                        }
                    }
                    Mode::Templates if d.has_tag("template") => "",
                    Mode::Templates => return None,
                    Mode::Links => {
                        let open = current.as_ref()?;
                        if d.id() == open.id() {
                            return None;
                        }
                        let outgoing = open
                            .content()
                            .contains(&format!("dashtext://open/{}", d.id()));
                        let incoming = d
                            .content()
                            .contains(&format!("dashtext://open/{}", open.id()));
                        match (outgoing, incoming) {
                            (true, true) => "↔  ",
                            (true, false) => "→  ",
                            (false, true) => "←  ",
                            _ => return None,
                        }
                    }
                };
                Some(Entry::new(d, prefix))
            })
            .collect();
        if entries.is_empty() && matches!(mode, Mode::Templates) {
            window.push_notification(
                Notification::info(tr("Tag a draft “template” to reuse it here.")),
                cx,
            );
            return;
        }
        let owner = cx.weak_entity();
        let title = match mode {
            Mode::Recent => tr("Quick Open · Pinned and recent"),
            Mode::Templates => tr("New from Template"),
            Mode::Links => tr("Links → and backlinks ←"),
        };
        picker::choose(title, entries, window, cx, move |id, w, c| {
            _ = owner.update(c, |this, c| {
                if matches!(mode, Mode::Templates) {
                    let Ok(Some(d)) = this.library.read(c).draft(id) else {
                        return;
                    };
                    let now = chrono::Local::now();
                    let text = d
                        .content()
                        .replace("[[date]]", &now.format("%Y-%m-%d").to_string())
                        .replace("[[time]]", &now.format("%H:%M").to_string());
                    let tags = d
                        .tags()
                        .iter()
                        .filter(|tag| tag.as_str() != "template")
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(",");
                    match this
                        .library
                        .update(c, |lib, c| lib.create_tagged(&text, false, &tags, c))
                    {
                        Ok(new) => this.open_id(new.id(), w, c),
                        Err(e) => report(w, c, tr("Couldn’t create from template."), &e),
                    }
                } else {
                    this.open_id(id, w, c);
                }
            });
        });
    }

    fn bulk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_pending(cx) {
            return;
        }
        let rows = self.list.read(cx).delegate().visible_drafts();
        if rows.is_empty() || self.scope() == Scope::Trash {
            window.push_notification(
                Notification::info(tr("Select a view with drafts outside Trash.")),
                cx,
            );
            return;
        }
        let list = Picker::list(
            rows.iter().map(|d| Entry::new(d, "")).collect(),
            None,
            window,
            cx,
        );
        let action = bulk_choice(window, cx);
        let tags = tools::field("", tr("Comma-separated tags"), window, cx);
        let owner = cx.weak_entity();
        let focus = list.focus_handle(cx);
        window.show_dialog(cx, move |dialog, _, c| {
            let list = list.clone();
            let all = list.clone();
            let action = action.clone();
            let tags = tags.clone();
            let owner = owner.clone();
            let count = list.read(c).delegate().ids().len();
            dialog
                .title(format!("Select Drafts · {count} selected"))
                .child(
                    Button::new("batch-visible")
                        .small()
                        .label(tr("Toggle all matches"))
                        .on_click(move |_, _, c| {
                            all.update(c, |l, c| {
                                l.delegate_mut().select_matches();
                                c.notify();
                            });
                        }),
                )
                .child(
                    List::new(&list)
                        .search_placeholder(tr("Filter drafts…"))
                        .h_40(),
                )
                .child(Select::new(&action))
                .when(tools::selected(&action, c) == 0, |d| {
                    d.child(Input::new(&tags))
                })
                .footer(tools::buttons(tr("Apply")))
                .on_ok(move |_, w, c| {
                    let ids = list.read(c).delegate().ids();
                    let input = tags.read(c).value();
                    let op = match tools::selected(&action, c) {
                        1 => Batch::Archive,
                        2 => Batch::Inbox,
                        3 => Batch::Merge,
                        _ => Batch::AddTags(&input),
                    };
                    owner
                        .update(c, |this, c| {
                            match this.library.update(c, |lib, c| lib.batch(&ids, op, c)) {
                                Ok(merged) => {
                                    if let Some(d) = merged {
                                        this.open_id(d.id(), w, c);
                                    } else {
                                        this.reload(w, c);
                                        if this
                                            .current_draft(c)
                                            .is_some_and(|d| !this.scope().contains(&d))
                                        {
                                            this.open_first(w, c);
                                        }
                                    }
                                    w.push_notification(
                                        Notification::success(format!(
                                            "Updated {} drafts",
                                            ids.len()
                                        )),
                                        c,
                                    );
                                    true
                                }
                                Err(e) => {
                                    w.push_notification(Notification::error(e.to_string()), c);
                                    false
                                }
                            }
                        })
                        .unwrap_or(true)
                })
        });
        focus.focus(window, cx);
    }
}

fn bulk_choice(window: &mut Window, cx: &mut gpui_kit::App) -> tools::Choice {
    tools::choice(
        vec![
            tr("Add tags"),
            tr("Archive"),
            tr("Move to Inbox"),
            tr("Merge into new draft and archive originals"),
        ],
        0,
        window,
        cx,
    )
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn clipboard_copy_uses_live_selection_or_draft_without_saving(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update(|c| c.write_to_clipboard(ClipboardItem::new_string("unchanged".into())));
        for (input, keys, expected) in [
            ("", &[][..], "unchanged"),
            ("Hello", &[][..], "Hello"),
            (" β", &[][..], "Hello β"),
            ("", &["shift-left"][..], "β"),
            ("", &["left", "shift-left"][..], " "),
        ] {
            cx.update_window(window.into(), |_, w, c| {
                if !input.is_empty() {
                    w.input(input, c);
                }
                for key in keys {
                    w.press(key, c);
                }
                w.dispatch_action(Box::new(commands::CopySelectionOrDraft), c);
            })
            .expect("copy");
            cx.run_until_parked();
            let copied = cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()));
            assert_eq!(copied.as_deref(), Some(expected));
        }
        assert_eq!(
            cx.update(|c| drafts.read(c).editor.read(c).action_text(c)),
            "Hello β"
        );
        // The first keystroke creates a draft, subsequent edits are debounced.
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Hello"]);
    }
}
