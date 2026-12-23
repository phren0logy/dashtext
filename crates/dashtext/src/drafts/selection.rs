//! Several drafts selected in the list. Commands that change drafts apply to
//! all of them while the list is in use. Editing always means one draft.
use std::collections::HashSet;

use dashtext_core::Batch;
use gpui_kit::base::actions::Cancel;

use super::processing::LastMove;
use super::*;
use crate::i18n::tr;

impl DraftsWindow {
    /// The selected drafts in display order, or none unless there are several.
    pub(super) fn selected_many(&self, cx: &gpui_kit::App) -> Vec<DraftId> {
        let ids = self.selected_ids(cx);
        if ids.len() > 1 { ids } else { Vec::new() }
    }

    fn selected_ids(&self, cx: &gpui_kit::App) -> Vec<DraftId> {
        let list = self.list.read(cx);
        list.selected_indices(cx)
            .into_iter()
            .filter_map(|ix| list.delegate().draft_at(ix).map(Draft::id))
            .collect()
    }

    pub(super) fn count_selected(&mut self, cx: &mut Context<Self>) {
        let count = self.selected_ids(cx).len();
        if self.selected_count != count {
            self.selected_count = count;
            cx.notify();
        }
    }

    /// Selects the listed drafts that are still shown, keeping the open one
    /// as the end that Shift extends from.
    pub(super) fn select_many(
        &mut self,
        ids: &[DraftId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.editor.read(cx).draft_id();
        let ids: HashSet<_> = ids.iter().copied().collect();
        self.list.update(cx, |list, cx| {
            let rows = list.delegate();
            let mut indices: Vec<_> = (0..rows.len())
                .map(IndexPath::new)
                .filter(|ix| rows.draft_at(*ix).is_some_and(|d| ids.contains(&d.id())))
                .collect();
            let lead = open.and_then(|id| rows.position_of(id));
            // The list extends from the first index and moves from the last.
            if let Some(at) = indices.iter().position(|ix| Some(*ix) == lead) {
                if at == 0 {
                    indices.reverse();
                } else {
                    let lead = indices.remove(at);
                    indices.push(lead);
                }
            }
            if indices.len() > 1 {
                list.set_selected_indices(indices, window, cx);
            }
            cx.notify();
        });
        self.count_selected(cx);
    }

    /// Goes back to one selected row, the open draft's.
    pub(super) fn select_open_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_many(cx).is_empty() {
            return;
        }
        let open = self.editor.read(cx).draft_id();
        self.list.update(cx, |list, cx| {
            let ix = open.and_then(|id| list.delegate().position_of(id));
            list.set_selected_index(ix, window, cx);
            cx.notify();
        });
    }

    /// Ctrl-click took a draft out of the selection. Keep showing one that is
    /// still selected.
    pub(super) fn deselected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selected_ids(cx);
        let open = self.editor.read(cx).draft_id();
        let show = open
            .filter(|id| ids.is_empty() || ids.contains(id))
            .or_else(|| ids.first().copied());
        let Some(show) = show else { return };
        if Some(show) != open {
            let draft = self
                .list
                .read(cx)
                .delegate()
                .position_of(show)
                .and_then(|ix| self.list.read(cx).delegate().draft_at(ix).cloned());
            if let Some(draft) = draft {
                self.editor
                    .update(cx, |editor, cx| editor.open(draft, window, cx));
                self.sync_menus(cx);
            }
        }
        if ids.len() > 1 {
            self.select_many(&ids, window, cx);
        } else if let Some(open) = self.editor.read(cx).draft_id() {
            self.select_in_list(open, window, cx);
        }
        cx.notify();
    }

    /// Esc first goes back to one draft. The next Esc works as usual.
    pub(super) fn cancel_selection(
        &mut self,
        _: &Cancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selected_many(cx).is_empty() {
            self.select_open_draft(window, cx);
            cx.stop_propagation();
        }
    }

    /// Ctrl+A in the list. With text in the search field it selects the text.
    pub(super) fn select_all_drafts(
        &mut self,
        _: &commands::SelectAllDrafts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.list.read(cx).delegate();
        if !rows.search_text.is_empty() {
            cx.propagate();
            return;
        }
        let ids: Vec<_> = rows.visible_ids().collect();
        self.select_many(&ids, window, cx);
    }

    /// The draft to show once `ids` leave the list: the one after them, or
    /// the one before.
    fn neighbor_of_many(&self, ids: &[DraftId], cx: &gpui_kit::App) -> Option<DraftId> {
        let gone: HashSet<_> = ids.iter().copied().collect();
        let rows: Vec<_> = self.list.read(cx).delegate().visible_ids().collect();
        let last = rows.iter().rposition(|id| gone.contains(id))?;
        let (before, after) = rows.split_at(last);
        after
            .get(1)
            .or_else(|| before.iter().rev().find(|id| !gone.contains(id)))
            .copied()
    }

    fn drafts_of(&self, ids: &[DraftId], cx: &gpui_kit::App) -> Vec<Draft> {
        let ids: HashSet<_> = ids.iter().collect();
        let mut drafts = self.list.read(cx).delegate().visible_drafts();
        drafts.retain(|draft| ids.contains(&draft.id()));
        drafts
    }

    pub(super) fn archive_many(
        &mut self,
        ids: &[DraftId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scope() == Scope::Trash {
            return;
        }
        let archived = self
            .drafts_of(ids, cx)
            .iter()
            .all(|draft| draft.folder() == Folder::Archive);
        let to = if archived {
            Folder::Inbox
        } else {
            Folder::Archive
        };
        self.move_many(ids, to, window, cx);
    }

    pub(super) fn trash_many(
        &mut self,
        ids: &[DraftId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = if self.scope() == Scope::Trash {
            Folder::Inbox
        } else {
            Folder::Trash
        };
        self.move_many(ids, to, window, cx);
    }

    fn move_many(
        &mut self,
        ids: &[DraftId],
        to: Folder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.save_pending(cx) {
            return;
        }
        let next = self.neighbor_of_many(ids, cx);
        let moves = match self
            .library
            .update(cx, |library, cx| library.move_many(ids, to, cx))
        {
            Ok(moves) => moves,
            Err(error) => {
                if error
                    .downcast_ref::<dashtext_core::StoreError>()
                    .is_some_and(dashtext_core::StoreError::requires_move_review)
                {
                    window.push_notification(
                        Notification::warning(tr(
                            "Nothing moved. Review the sync conflicts in these drafts first.",
                        )),
                        cx,
                    );
                } else {
                    report(window, cx, tr("Couldn’t move the drafts."), &error);
                }
                return;
            }
        };
        self.reload(window, cx);
        let list = self.list.read(cx).delegate();
        let stays = self
            .editor
            .read(cx)
            .draft_id()
            .is_some_and(|id| list.position_of(id).is_some());
        if stays {
            self.select_open_draft(window, cx);
        } else {
            let next = next
                .and_then(|id| list.position_of(id))
                .and_then(|ix| list.draft_at(ix).cloned());
            match next {
                Some(draft) => self.open(draft, window, cx),
                None => self.open_first(window, cx),
            }
        }
        if moves.is_empty() {
            return;
        }
        let count = moves.len();
        let message = match to {
            Folder::Inbox => crate::i18n::count_label(
                count,
                "Moved %1 draft to Inbox",
                "Moved %1 drafts to Inbox",
            ),
            Folder::Archive => {
                crate::i18n::count_label(count, "Archived %1 draft", "Archived %1 drafts")
            }
            Folder::Trash => crate::i18n::count_label(
                count,
                "Moved %1 draft to Trash",
                "Moved %1 drafts to Trash",
            ),
        };
        self.offer_undo(message, LastMove { moves, to }, window, cx);
    }

    pub(super) fn flag_many(
        &mut self,
        ids: &[DraftId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scope() == Scope::Trash || !self.save_pending(cx) {
            return;
        }
        let flagged = !self.drafts_of(ids, cx).iter().all(Draft::is_flagged);
        let next = self.neighbor_of_many(ids, cx);
        if let Err(error) = self
            .library
            .update(cx, |library, cx| library.flag_many(ids, flagged, cx))
        {
            report(window, cx, tr("Couldn’t change the flag."), &error);
            return;
        }
        self.reload(window, cx);
        // Unflagging takes drafts out of the Flagged view.
        let list = self.list.read(cx).delegate();
        if ids.iter().all(|id| list.position_of(*id).is_none()) {
            let next = next
                .and_then(|id| list.position_of(id))
                .and_then(|ix| list.draft_at(ix).cloned());
            match next {
                Some(draft) => self.open(draft, window, cx),
                None => self.open_first(window, cx),
            }
        }
    }

    pub(super) fn tag_many(
        &mut self,
        ids: Vec<DraftId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scope() == Scope::Trash || !self.save_pending(cx) {
            return;
        }
        let tags = tools::field("", "work, projects/dashtext", window, cx);
        let known = self.library.read(cx).tags().unwrap_or_default();
        let picker = std::rc::Rc::new(crate::tag_completion::DialogSuggestions::new(
            &tags,
            Some(known),
            None,
            window,
            cx,
        ));
        let focus = tags.focus_handle(cx);
        let owner = cx.weak_entity();
        let title = tr("Add tags to %1 drafts").replace("%1", &ids.len().to_string());
        window.show_dialog(cx, move |dialog, _, cx| {
            let owner = owner.clone();
            let input = tags.clone();
            let ids = ids.clone();
            let picker = std::rc::Rc::clone(&picker);
            dialog
                .title(title.clone())
                .child(tr("Separate tags with commas. Use / for nested tags."))
                .child(picker.render(false, cx))
                .footer(tools::buttons(picker.label(cx)))
                .on_ok(move |_, w, c| {
                    if picker.accept(w, c) {
                        return false;
                    }
                    let value = input.read(c).value();
                    owner
                        .update(c, |this, c| {
                            let result = this.library.update(c, |library, c| {
                                library.batch(&ids, Batch::AddTags(&value), c)
                            });
                            if let Err(error) = result {
                                report(w, c, tr("Couldn’t save tags."), &error);
                                return false;
                            }
                            this.reload(w, c);
                            true
                        })
                        .unwrap_or(true)
                })
        });
        focus.focus(window, cx);
    }

    fn confirm_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selected_many(cx);
        if ids.is_empty() || !self.save_pending(cx) {
            return;
        }
        let owner = cx.weak_entity();
        let title = tr("Merge %1 drafts?").replace("%1", &ids.len().to_string());
        window.show_alert(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let ids = ids.clone();
            dialog
                .title(title.clone())
                .description(tr(
                    "This creates a new draft in list order. The originals move to Archive.",
                ))
                .ok_text(tr("Merge"))
                .show_cancel(true)
                .on_ok(move |_, w, c| {
                    owner
                        .update(c, |this, c| {
                            match this
                                .library
                                .update(c, |library, c| library.batch(&ids, Batch::Merge, c))
                            {
                                Ok(Some(draft)) => this.open_id(draft.id(), w, c),
                                Ok(None) => {}
                                Err(error) => {
                                    report(w, c, tr("Couldn’t merge the drafts."), &error);
                                    return false;
                                }
                            }
                            true
                        })
                        .unwrap_or(true)
                })
        });
    }

    pub(super) fn render_selection_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let scope = self.scope();
        let trash = scope == Scope::Trash;
        let command = |id, label, action: &dyn Action, icon| {
            let run = action.boxed_clone();
            toolbar_button(id, label, action, window)
                .icon(icon)
                .on_click(move |_, w, c| w.dispatch_action(run.boxed_clone(), c))
        };
        h_flex()
            .h_12()
            .flex_none()
            .px_4()
            .gap_1()
            .map(title_bar_area)
            .id("selection-bar")
            .bg(cx.theme().accent)
            .text_color(cx.theme().accent_foreground)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                LiveRegion::new(
                    "selected-count",
                    tr("%1 selected").replace("%1", &self.selected_count.to_string()),
                )
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD),
            )
            .when(!trash, |bar| {
                bar.child(if scope == Scope::Archive {
                    command(
                        "selection-archive",
                        tr("Move to Inbox"),
                        &commands::ToggleArchive,
                        IconName::Inbox,
                    )
                } else {
                    command(
                        "selection-archive",
                        tr("Archive"),
                        &commands::ToggleArchive,
                        IconName::Archive,
                    )
                })
                .child(command(
                    "selection-flag",
                    tr("Flag"),
                    &commands::ToggleFlag,
                    IconName::Flag,
                ))
                .child(command(
                    "selection-tags",
                    tr("Add tags"),
                    &commands::EditTags,
                    IconName::Tags,
                ))
                .child(
                    Button::new("selection-merge")
                        .ghost()
                        .small()
                        .icon(IconName::Merge)
                        .accessibility_label(tr("Merge into new draft and archive originals"))
                        .tooltip(tr("Merge into new draft and archive originals"))
                        .on_click(cx.listener(|this, _, w, c| this.confirm_merge(w, c))),
                )
            })
            .child(command(
                "selection-trash",
                if trash {
                    tr("Restore")
                } else {
                    tr("Move to Trash")
                },
                &commands::ToggleTrash,
                if trash {
                    IconName::Inbox
                } else {
                    IconName::Trash
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use dashtext_core::Sort;
    use gpui_kit::Modifiers;
    use gpui_kit::TestAppContext;
    use gpui_kit::WindowHandle;
    use gpui_kit::base::Root;
    use gpui_kit::test::ClickOptions;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    type Opened = (WindowHandle<Root>, Entity<DraftsWindow>);

    fn open(cx: &mut TestAppContext) -> Opened {
        let opened = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.run_until_parked();
        opened
    }

    fn press(cx: &mut TestAppContext, (window, _): &Opened, keys: &[&str]) {
        for key in keys {
            cx.update_window((*window).into(), |_, w, c| {
                match key.strip_prefix("text:") {
                    Some(text) => w.input(text, c),
                    None => w.press(key, c),
                }
            })
            .expect("drafts window");
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
        }
    }

    fn click(cx: &mut TestAppContext, (window, _): &Opened, row: usize, keys: Modifiers) {
        let id = SharedString::from(format!("list-item-{}", IndexPath::new(row)));
        cx.update_window((*window).into(), |_, w, c| {
            w.render_frame(c);
            w.click_with_options(id, ClickOptions::new().with_modifiers(keys), c);
        })
        .expect("drafts window");
        cx.run_until_parked();
    }

    fn editing(cx: &mut TestAppContext, (window, view): &Opened) -> bool {
        cx.update_window((*window).into(), |_, w, c| {
            let editor = view.read(c).editor.focus_handle(c);
            editor.contains_focused(w, c)
        })
        .expect("drafts window")
    }

    const PLAIN: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: false,
        platform: false,
        function: false,
    };

    /// Titles of the selected drafts, and the open draft's.
    fn state(cx: &mut TestAppContext, (_, view): &Opened) -> (Vec<String>, String) {
        cx.update(|c| {
            let this = view.read(c);
            let titles = this
                .selected_ids(c)
                .iter()
                .map(|id| {
                    let draft = this.library.read(c).draft(*id).expect("read");
                    draft.expect("draft").title().to_owned()
                })
                .collect();
            let open = this.current_draft(c).map(|d| d.title().to_owned());
            (titles, open.unwrap_or_default())
        })
    }

    #[gpui_kit::test]
    fn plain_clicks_edit_and_modified_clicks_select(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["e", "d", "c", "b", "a"]);
        let app = open(cx);
        click(cx, &app, 1, PLAIN);
        assert_eq!(state(cx, &app), (vec!["b".into()], "b".into()));
        assert!(editing(cx, &app), "a click still starts editing");

        cx.update_window(app.0.into(), |_, w, c| {
            app.1.update(c, |this, c| this.focus_library(w, c));
        })
        .expect("focus list");
        click(cx, &app, 3, Modifiers::shift());
        assert_eq!(
            state(cx, &app),
            (vec!["b".into(), "c".into(), "d".into()], "d".into())
        );
        assert!(!editing(cx, &app));
        let secondary = cx.update(|c| Modifiers::secondary_key(c));
        click(cx, &app, 0, secondary);
        click(cx, &app, 2, secondary);
        // Taking a draft out keeps the last selected one open.
        assert_eq!(
            state(cx, &app),
            (vec!["a".into(), "b".into(), "d".into()], "a".into())
        );
        cx.update(|c| assert_eq!(app.1.read(c).selected_count, 3));

        click(cx, &app, 4, PLAIN);
        assert_eq!(state(cx, &app), (vec!["e".into()], "e".into()));
        assert!(editing(cx, &app));
    }

    #[gpui_kit::test]
    fn keys_extend_select_all_and_escape_in_steps(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["d", "c", "b", "a"]);
        let app = open(cx);
        cx.update_window(app.0.into(), |_, w, c| {
            app.1.update(c, |this, c| this.focus_library(w, c));
        })
        .expect("focus list");
        press(cx, &app, &["shift-down", "shift-down"]);
        assert_eq!(state(cx, &app).0, ["a", "b", "c"]);
        press(cx, &app, &["shift-up"]);
        assert_eq!(state(cx, &app), (vec!["a".into(), "b".into()], "b".into()));
        press(cx, &app, &["escape"]);
        assert_eq!(state(cx, &app), (vec!["b".into()], "b".into()));
        assert!(!editing(cx, &app));
        press(cx, &app, &["secondary-a"]);
        assert_eq!(state(cx, &app).0, ["a", "b", "c", "d"]);
        // Enter edits one draft.
        press(cx, &app, &["enter"]);
        assert_eq!(state(cx, &app), (vec!["b".into()], "b".into()));
        assert!(editing(cx, &app));
    }

    #[gpui_kit::test]
    fn moving_several_advances_and_one_undo_restores_them(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["e", "d", "c", "b", "a"]);
        let app = open(cx);
        click(cx, &app, 1, PLAIN);
        click(cx, &app, 2, Modifiers::shift());
        cx.dispatch_action(app.0.into(), commands::ToggleArchive);
        cx.run_until_parked();
        assert_eq!(test_support::contents(cx, Scope::Archive), ["b", "c"]);
        assert_eq!(state(cx, &app), (vec!["d".into()], "d".into()));
        cx.dispatch_action(app.0.into(), commands::UndoMove);
        cx.run_until_parked();
        assert!(test_support::contents(cx, Scope::Archive).is_empty());
        assert_eq!(state(cx, &app).0, ["b", "c"]);

        // The end of the list falls back to the draft before it.
        click(cx, &app, 3, PLAIN);
        click(cx, &app, 4, Modifiers::shift());
        cx.dispatch_action(app.0.into(), commands::ToggleTrash);
        cx.run_until_parked();
        assert_eq!(test_support::contents(cx, Scope::Trash), ["d", "e"]);
        assert_eq!(state(cx, &app), (vec!["c".into()], "c".into()));

        cx.dispatch_action(app.0.into(), commands::ShowTrash);
        cx.run_until_parked();
        assert_eq!(state(cx, &app).0.len(), 1, "a new view selects one draft");
        click(cx, &app, 0, PLAIN);
        click(cx, &app, 1, Modifiers::shift());
        cx.dispatch_action(app.0.into(), commands::ToggleTrash);
        cx.run_until_parked();
        assert!(test_support::contents(cx, Scope::Trash).is_empty());
    }

    #[gpui_kit::test]
    fn flags_and_tags_apply_to_every_selected_draft(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["c", "b", "a"]);
        let app = open(cx);
        click(cx, &app, 0, PLAIN);
        click(cx, &app, 1, Modifiers::shift());
        cx.dispatch_action(app.0.into(), commands::ToggleFlag);
        cx.run_until_parked();
        assert_eq!(test_support::contents(cx, Scope::Flagged), ["a", "b"]);
        assert_eq!(state(cx, &app).0, ["a", "b"], "still selected");
        cx.dispatch_action(app.0.into(), commands::EditTags);
        cx.run_until_parked();
        press(cx, &app, &["text:work, home", "enter"]);
        let tagged = cx.update(|c| {
            let drafts = app.1.read(c).list.read(c).delegate().visible_drafts();
            drafts.iter().filter(|d| d.has_tag("work")).count()
        });
        assert_eq!(tagged, 2);
        assert_eq!(state(cx, &app).0, ["a", "b"]);
    }

    #[gpui_kit::test]
    fn selection_follows_drafts_and_search_never_hides_a_target(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["d", "c", "b", "a"]);
        let app = open(cx);
        click(cx, &app, 0, PLAIN);
        click(cx, &app, 1, Modifiers::shift());
        // Another device edits a draft, which moves it to the top.
        cx.update(|c| {
            Library::global(c).update(c, |library, c| {
                let id = library.drafts(Scope::Inbox, Sort::default()).expect("list")[3].id();
                library.update_content(id, "d", "d2", c).expect("edit");
            });
        });
        cx.run_until_parked();
        assert_eq!(state(cx, &app).0, ["a", "b"]);
        // The next Shift+arrow still extends from the same draft.
        cx.update_window(app.0.into(), |_, w, c| {
            app.1.update(c, |this, c| this.focus_library(w, c));
        })
        .expect("focus list");
        press(cx, &app, &["shift-down"]);
        assert_eq!(state(cx, &app).0, ["a", "b", "c"]);

        press(cx, &app, &["text:b"]);
        assert_eq!(state(cx, &app).0, ["b"]);
        cx.dispatch_action(app.0.into(), commands::FocusSearch);
        press(cx, &app, &["escape"]);
        assert_eq!(state(cx, &app).0.len(), 1);
    }
}
