use dashtext_core::Sort;
use dashtext_core::SortDirection;
use dashtext_core::SortKey;
use gpui_kit::App;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::SearchableVec;
use gpui_kit::component::select::Select;
use gpui_kit::component::select::SelectState;
use gpui_kit::component::text::TextView;

use super::*;
use crate::i18n::tr;

pub(super) type Choice = Entity<SelectState<SearchableVec<&'static str>>>;

pub(super) fn choice(
    items: Vec<&'static str>,
    index: usize,
    window: &mut Window,
    cx: &mut App,
) -> Choice {
    cx.new(|cx| {
        SelectState::new(
            SearchableVec::new(items),
            Some(IndexPath::new(index)),
            window,
            cx,
        )
    })
}
pub(super) fn selected(choice: &Choice, cx: &App) -> usize {
    choice.read(cx).selected_index(cx).map_or(0, |ix| ix.row)
}
pub(super) fn field(
    value: &str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(value.to_owned())
            .placeholder(placeholder)
    })
}
pub(super) fn buttons(label: &'static str) -> DialogFooter {
    DialogFooter::new()
        .child(
            Button::new("cancel")
                .label(format!("{}  Esc", tr("Cancel")))
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            Button::new("ok")
                .primary()
                .label(format!("{label}  ↵"))
                .on_click(|_, window, cx| {
                    window.dispatch_action(Confirm { secondary: false }.boxed_clone(), cx);
                }),
        )
}

impl DraftsWindow {
    pub(super) fn workspace_menu(&self, cx: &mut Context<Self>) -> SidebarGroup<SidebarMenu> {
        let items = self.workspaces.iter().map(|workspace| {
            let id = workspace.id();
            SidebarMenuItem::new(workspace.name().to_owned())
                .active(self.workspace.id() == id)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(view) = this.workspaces.iter().find(|w| w.id() == id).cloned() {
                        this.switch_workspace(view, window, cx);
                    }
                }))
        });
        SidebarGroup::new(tr("Workspaces")).child(SidebarMenu::new().children(items).child(
            SidebarMenuItem::new("+ New workspace").on_click(|_, window, cx| {
                window.dispatch_action(commands::NewWorkspace.boxed_clone(), cx);
            }),
        ))
    }

    pub(super) fn switch_workspace(
        &mut self,
        view: Workspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.save_pending(cx) {
            return;
        }
        if let Err(error) = self
            .library
            .read(cx)
            .set_setting("workspace", &view.id().to_string())
        {
            report(window, cx, tr("Couldn’t remember workspace."), &error);
        }
        if self.processing.is_focused(window) {
            self.focus_editor(window, cx);
        }
        self.workspace = view;
        self.list
            .update(cx, |list, cx| list.set_query("", window, cx));
        self.reload(window, cx);
        self.open_first(window, cx);
    }

    fn workspace_filter(&self, new: bool, cx: &App) -> String {
        let saved = self.workspace.filter();
        if new {
            dashtext_core::SearchQuery::combine(saved, &self.list.read(cx).delegate().search_text)
        } else {
            saved.to_owned()
        }
    }

    pub(super) fn edit_workspace(&self, new: bool, window: &mut Window, cx: &mut Context<Self>) {
        let current = &self.workspace;
        let name = field(
            if new { "" } else { current.name() },
            tr("Workspace name"),
            window,
            cx,
        );
        let filter = field(
            &self.workspace_filter(new, cx),
            tr("Search terms, -tag:later, is:untagged"),
            window,
            cx,
        );
        let editable_filter = new
            || !self
                .workspaces
                .first()
                .is_some_and(|v| v.id() == current.id());
        let (key, order, preview) = view_options(current, window, cx);
        let focus = name.focus_handle(cx);
        let this = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let inputs = (
                name.clone(),
                filter.clone(),
                key.clone(),
                order.clone(),
                preview.clone(),
            );
            let this = this.clone();
            dialog
                .title(if new {
                    tr("New Workspace")
                } else {
                    tr("Edit Workspace")
                })
                .child(Input::new(&name))
                .when(editable_filter, |dialog| dialog.child(Input::new(&filter)))
                .child(Select::new(&key))
                .child(Select::new(&order))
                .child(Select::new(&preview))
                .footer(buttons(tr("Save")))
                .on_ok(move |_, window, cx| {
                    let (name, filter, key, order, preview) = &inputs;
                    let title = name.read(cx).value().trim().to_owned();
                    this.update(cx, |this, cx| {
                        let mut view = if new {
                            Workspace::new(&title)
                        } else {
                            this.workspace.clone()
                        };
                        if title.is_empty()
                            || this.workspaces.iter().any(|v| {
                                v.id() != view.id() && v.name().eq_ignore_ascii_case(&title)
                            })
                        {
                            window.push_notification(
                                Notification::error(tr("Choose a unique workspace name.")),
                                cx,
                            );
                            return false;
                        }
                        view.rename(&title);
                        view.set_scope(this.scope());
                        view.set_filter(&filter.read(cx).value());
                        view.set_hide_previews(selected(preview, cx) == 1);
                        view.set_sort(Sort {
                            key: match selected(key, cx) {
                                1 => SortKey::Created,
                                2 => SortKey::Accessed,
                                _ => SortKey::Modified,
                            },
                            direction: if selected(order, cx) == 1 {
                                SortDirection::Ascending
                            } else {
                                SortDirection::Descending
                            },
                        });
                        if let Err(error) = this.library.read(cx).save_workspace(&view) {
                            report(window, cx, tr("Couldn’t save workspace."), &error);
                            return false;
                        }
                        if new {
                            this.workspaces.push(view.clone());
                        } else if let Some(old) =
                            this.workspaces.iter_mut().find(|v| v.id() == view.id())
                        {
                            *old = view.clone();
                        }
                        this.switch_workspace(view, window, cx);
                        true
                    })
                    .unwrap_or(false)
                })
        });
        focus.focus(window, cx);
    }

    pub(super) fn delete_workspace(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(default) = self.workspaces.first().cloned() else {
            return;
        };
        let view = self.workspace.clone();
        if view.id() == default.id() {
            window.push_notification(
                Notification::info(tr("The default workspace is always available.")),
                cx,
            );
            return;
        }
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (this, view, default) = (this.clone(), view.clone(), default.clone());
            dialog
                .title(format!("Delete {}?", view.name()))
                .description(tr("All drafts will be kept."))
                .show_cancel(true)
                .ok_text(tr("Delete workspace"))
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        if let Err(e) = this.library.read(cx).delete_workspace(&view) {
                            report(window, cx, tr("Couldn’t delete workspace."), &e);
                            return false;
                        }
                        this.workspaces.retain(|v| v.id() != view.id());
                        this.switch_workspace(default.clone(), window, cx);
                        true
                    })
                    .unwrap_or(false)
                })
        });
    }

    pub(super) fn edit_tags(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self
            .current_draft(cx)
            .filter(|d| d.folder() != Folder::Trash)
        else {
            return;
        };
        let id = draft.id();
        let mut value = draft.tags().join(", ");
        if !value.is_empty() {
            value.push_str(", ");
        }
        let tags = field(&value, "work, projects/dashtext", window, cx);
        let end = value.len();
        tags.update(cx, |input, cx| input.set_selected_range(end..end, cx));
        let known = self.library.read(cx).tags().unwrap_or_default();
        let picker = std::rc::Rc::new(crate::tag_completion::DialogSuggestions::new(
            &tags,
            Some(known),
            None,
            window,
            cx,
        ));
        let focus = tags.focus_handle(cx);
        let library = self.library.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let library = library.clone();
            let input = tags.clone();
            let picker = std::rc::Rc::clone(&picker);
            dialog
                .title(tr("Tags"))
                .child(tr("Separate tags with commas. Use / for nested tags."))
                .child(picker.render(false, cx))
                .child(
                    Button::new("system-tags")
                        .small()
                        .ghost()
                        .label(tr("Edit in Omatags…"))
                        .on_click(move |_, w, c| super::system_tags::open(id, w, c)),
                )
                .footer(buttons(picker.label(cx)))
                .on_ok(move |_, w, c| {
                    if picker.accept(w, c) {
                        return false;
                    }
                    let value = input.read(c).value();
                    if let Err(e) = library.update(c, |l, c| l.set_tags(id, &value, c)) {
                        report(w, c, tr("Couldn’t save tags."), &e);
                        return false;
                    }
                    true
                })
        });
        focus.focus(window, cx);
    }

    pub(super) fn preview(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = SharedString::from(self.editor.read(cx).action_text(cx));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.title(tr("Markdown Preview")).child(
                div().h_96().child(
                    TextView::markdown("draft-preview", text.clone())
                        .selectable(true)
                        .scrollable(true),
                ),
            )
        });
    }

    pub(super) fn history(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, DraftEditor::save);
        let Some(draft) = self
            .current_draft(cx)
            .filter(|d| d.folder() != Folder::Trash)
        else {
            return;
        };
        if self.editor.read(cx).error().is_some() {
            window.push_notification(
                Notification::error(tr("Save the draft before restoring history.")),
                cx,
            );
            return;
        }
        let versions = match self.library.read(cx).history(draft.id()) {
            Ok(v) if v.is_empty() => {
                window.push_notification(Notification::info(tr("No previous versions yet.")), cx);
                return;
            }
            Ok(v) => v,
            Err(e) => {
                report(window, cx, tr("Couldn’t read history."), &e);
                return;
            }
        };
        let id = draft.id();
        let editor = self.editor.clone();
        let labels: Vec<String> = versions
            .iter()
            .map(|(revision, date, _)| {
                let time = chrono::DateTime::from_timestamp_millis(date.as_millis()).map_or_else(
                    || date.as_millis().to_string(),
                    |d| {
                        d.with_timezone(&chrono::Local)
                            .format("%b %-d, %Y  %H:%M:%S")
                            .to_string()
                    },
                );
                format!("{time}  ·  Revision {revision}")
            })
            .collect();
        let picker = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(labels),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let versions = std::rc::Rc::new(versions);
        window.open_dialog(cx, move |dialog, _, cx| {
            let editor = editor.clone();
            let versions = std::rc::Rc::clone(&versions);
            let picker = picker.clone();
            let revision = picker
                .read(cx)
                .selected_index(cx)
                .and_then(|ix| versions.get(ix.row));
            let preview = revision.map(|(rev, _, text)| {
                div()
                    .id(SharedString::from(format!("revision-{rev}")))
                    .h_64()
                    .overflow_y_scroll()
                    .child(text.clone())
            });
            dialog
                .title(tr("Version History"))
                .child(Select::new(&picker))
                .children(preview)
                .child(tr("Restoring keeps the current text in history."))
                .footer(buttons(tr("Restore")))
                .on_ok(move |_, window, cx| {
                    if editor.read(cx).draft_id() != Some(id) {
                        return false;
                    }
                    let Some((_, _, text)) = picker
                        .read(cx)
                        .selected_index(cx)
                        .and_then(|ix| versions.get(ix.row))
                    else {
                        return false;
                    };
                    editor.update(cx, |editor, cx| editor.restore(text.clone(), window, cx));
                    editor.read(cx).error().is_none()
                })
        });
    }
}

#[path = "settings.rs"]
mod settings;

fn view_options(
    current: &Workspace,
    window: &mut Window,
    cx: &mut App,
) -> (Choice, Choice, Choice) {
    let sort = current.sort();
    let key = choice(
        vec![tr("Modified"), tr("Created"), tr("Accessed")],
        match sort.key {
            SortKey::Modified => 0,
            SortKey::Created => 1,
            SortKey::Accessed => 2,
        },
        window,
        cx,
    );
    let order = choice(
        vec![tr("Newest first"), tr("Oldest first")],
        usize::from(sort.direction == SortDirection::Ascending),
        window,
        cx,
    );
    let preview = choice(
        vec![tr("Show previews"), tr("Hide previews")],
        usize::from(current.hide_previews()),
        window,
        cx,
    );
    (key, order, preview)
}

#[cfg(unix)]
impl DraftsWindow {
    pub(super) fn manage_actions(window: &mut Window, cx: &mut App) {
        use crate::automation;
        use crate::automation::Management;
        let library = crate::paths::Paths::actions()
            .and_then(|dir| Ok((automation::definitions(&dir)?, dir)));
        let (names, dir) = match library {
            Ok(pair) => pair,
            Err(error) => {
                report(
                    window,
                    cx,
                    tr("Couldn’t read the actions directory."),
                    &error,
                );
                return;
            }
        };
        let mut labels = vec![String::from(tr("New action…"))];
        labels.extend(names);
        let picker = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(labels.clone()),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let name = field("", tr("New action name"), window, cx);
        let focus = name.focus_handle(cx);
        window.open_dialog(cx, move |dialog, _, cx| {
            let index = picker.read(cx).selected_index(cx).map_or(0, |ix| ix.row);
            let name = name.clone();
            let picker = picker.clone();
            let labels = labels.clone();
            let dir = dir.clone();
            let folder = Button::new("open-actions")
                .label(tr("Open Actions Folder"))
                .on_click(|_, window, cx| {
                    if let Err(error) = automation::open_folder() {
                        report(window, cx, tr("Couldn’t open the actions folder."), &error);
                    }
                });
            let import = Button::new("collection-import")
                .label(tr("Import Collection…"))
                .on_click(|_, window, cx| {
                    window.close_dialog(cx);
                    window.defer(cx, actions::import);
                });
            let export = Button::new("collection-export")
                .label(tr("Export All…"))
                .on_click(|_, window, cx| {
                    window.close_dialog(cx);
                    window.defer(cx, actions::export);
                });
            dialog
                .title(tr("Manage Actions"))
                .child(Select::new(&picker))
                .when(index == 0, |this| this.child(Input::new(&name)))
                .child(tr(
                    "Edit the JSON in your default editor. Save to update the picker.",
                ))
                .child(folder)
                .child(tr(
                    "Exports include secrets saved in JSON definitions. Scripts stay separate.",
                ))
                .child(h_flex().gap_2().child(import).child(export))
                .footer(buttons(if index == 0 { tr("Create") } else { tr("Edit") }))
                .on_ok(move |_, window, cx| {
                    let command = match picker.read(cx).selected_index(cx).map_or(0, |ix| ix.row) {
                        0 => Management::New {
                            name: name.read(cx).value().trim().to_owned(),
                        },
                        row => Management::Edit {
                            name: labels[row].clone(),
                        },
                    };
                    if let Err(err) = command.execute(&dir) {
                        let message = format!("Couldn’t open action ({err:#})");
                        window.push_notification(Notification::error(message), cx);
                        return false;
                    }
                    true
                })
        });
        focus.focus(window, cx);
    }
}
