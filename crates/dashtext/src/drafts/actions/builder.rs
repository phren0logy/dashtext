//! Compose local filters without running installed actions or changing the editor.
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::Input;
use gpui_kit::component::v_flex;
use gpui_kit::div;

use super::*;
use crate::automation::recipe;
use crate::automation::recipe::FILTERS;
use crate::automation::recipe::LIMIT;
use crate::automation::recipe::Recipe;
use crate::drafts::tools;

pub(in crate::drafts) fn open(this: &DraftsWindow, window: &mut Window, cx: &mut App) {
    let editor = this.editor.read(cx);
    let text = editor.action_text(cx);
    let input = text
        .get(editor.selection(cx))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&text);
    let sample = if input.trim().is_empty() {
        tr("Pear\nApple\nPear").to_owned()
    } else {
        input.chars().take(1200).collect()
    };
    let result = Paths::actions().and_then(|dir| {
        let mut files = discover(&dir, |_| {})?;
        files.retain(|s| s.action.as_ref().is_some_and(|a| a.filters().is_some()));
        Ok((dir, files))
    });
    let (dir, files) = match result {
        Ok(pair) => pair,
        Err(err) => {
            window.push_notification(Notification::error(err.to_string()), cx);
            return;
        }
    };
    if files.is_empty() {
        edit(Recipe::new(), dir, sample, window, cx);
        return;
    }
    let mut labels = vec![tr("New action…").to_owned()];
    labels.extend(files.iter().map(|s| s.name.clone()));
    let picker = cx.new(|cx| {
        gpui_kit::component::select::SelectState::new(
            gpui_kit::component::select::SearchableVec::new(labels),
            Some(IndexPath::new(0)),
            window,
            cx,
        )
    });
    let focus = picker.focus_handle(cx);
    window.show_dialog(cx, move |dialog, _, _| {
        let (picker, dir, sample, files) =
            (picker.clone(), dir.clone(), sample.clone(), files.clone());
        dialog
            .title(tr("Text Actions"))
            .child(gpui_kit::component::select::Select::new(&picker))
            .footer(tools::buttons(tr("Edit")))
            .on_ok(move |_, w, c| {
                let Some(index) = picker.read(c).selected_index(c) else {
                    return false;
                };
                let action = if index.row == 0 {
                    Recipe::new()
                } else {
                    match Recipe::open(files[index.row - 1].path.clone()) {
                        Ok(r) => r,
                        Err(e) => {
                            w.push_notification(Notification::error(e.to_string()), c);
                            return false;
                        }
                    }
                };
                let (dir, sample) = (dir.clone(), sample.clone());
                w.defer(c, move |w, c| edit(action, dir, sample, w, c));
                true
            })
    });
    focus.focus(window, cx);
}

#[derive(Clone, Copy)]
enum Change {
    Select(usize),
    Add(usize),
    Remove(usize),
    Move(usize, usize),
}

struct Editor {
    action: Recipe,
    active: usize,
}

impl Editor {
    fn change(&mut self, change: Change) {
        let steps = &mut self.action.steps;
        self.active = match change {
            Change::Select(i) if i < steps.len() => i,
            Change::Add(i) if steps.len() < LIMIT => {
                steps.push(i);
                steps.len() - 1
            }
            Change::Remove(i) if i < steps.len() => {
                steps.remove(i);
                i.min(steps.len().saturating_sub(1))
            }
            Change::Move(i, j) if i < steps.len() && j < steps.len() => {
                steps.swap(i, j);
                j
            }
            Change::Select(_) | Change::Add(_) | Change::Remove(_) | Change::Move(_, _) => {
                self.active
            }
        };
    }

    fn shortcut(&self, e: &gpui_kit::KeyDownEvent) -> Option<Change> {
        let k = &e.keystroke;
        let mods = k.modifiers;
        if !mods.alt || mods.control || mods.platform || e.prefer_character_input {
            return None;
        }
        let i = self.active;
        match k.key.as_str() {
            "up" | "down" => {
                let j = if k.key == "up" {
                    i.saturating_sub(1)
                } else {
                    i + 1
                };
                Some(if mods.shift {
                    Change::Move(i, j)
                } else {
                    Change::Select(j)
                })
            }
            _ if mods.shift => None,
            "backspace" => Some(Change::Remove(i)),
            _ => match k.key.parse::<usize>() {
                Ok(n @ 1..=9) => Some(Change::Add(n - 1)),
                _ => None,
            },
        }
    }
}

type Model = Rc<RefCell<Editor>>;

fn control(
    model: &Model,
    id: (&'static str, usize),
    label: impl Into<SharedString>,
    action: Change,
) -> Button {
    let model = Rc::clone(model);
    Button::new(id)
        .small()
        .label(label)
        .on_click(move |_, w, _| {
            model.borrow_mut().change(action);
            w.refresh();
        })
}

fn flow(model: &Model, sample: &str, cx: &App) -> gpui_kit::Div {
    let state = model.borrow();
    let recipe = &state.action;
    let mut choices = h_flex().gap_1().flex_wrap();
    let modifier = if cfg!(target_os = "macos") {
        "⌥"
    } else {
        "Alt+"
    };
    for (i, (_, label)) in FILTERS.iter().enumerate() {
        choices = choices.child(
            control(
                model,
                ("add", i),
                format!("{modifier}{}  {}", i + 1, tr(label)),
                Change::Add(i),
            )
            .disabled(recipe.steps.len() >= LIMIT),
        );
    }
    let mut rows = v_flex().gap_1();
    if recipe.steps.is_empty() {
        rows = rows.child(tr("Add a step."));
    }
    for (i, &filter) in recipe.steps.iter().enumerate() {
        let mut row = h_flex()
            .gap_1()
            .child(
                control(
                    model,
                    ("step", i),
                    format!("{}.  {}", i + 1, tr(FILTERS[filter].1)),
                    Change::Select(i),
                )
                .ghost()
                .toggled(i == state.active),
            )
            .child(div().flex_1());
        if i > 0 {
            row = row.child(
                control(model, ("up", i), "↑", Change::Move(i, i - 1)).tooltip(tr("Move up")),
            );
        }
        if i + 1 < recipe.steps.len() {
            row = row.child(
                control(model, ("down", i), "↓", Change::Move(i, i + 1)).tooltip(tr("Move down")),
            );
        }
        rows = rows.child(row.child(
            control(model, ("remove", i), "×", Change::Remove(i)).tooltip(tr("Remove step")),
        ));
    }
    let preview = recipe::sample(&recipe.steps, sample)
        .map_or_else(|err| err.to_string(), |s| automation::excerpt(&s));
    v_flex()
        .gap_2()
        .child(choices)
        .child(rows)
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    tr("%1↑↓ select · %1Shift+↑↓ move · %1Backspace remove")
                        .replace("%1", modifier),
                ),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(tr("Sample preview")),
        )
        .child(
            div()
                .bg(cx.theme().muted)
                .rounded_md()
                .p_2()
                .text_sm()
                .child(preview),
        )
}

fn edit(action: Recipe, dir: PathBuf, sample: String, window: &mut Window, cx: &mut App) {
    let name = tools::field(&action.name, tr("New action name"), window, cx);
    let group = tools::field(&action.group, tr("Group"), window, cx);
    let focus = name.focus_handle(cx);
    let model = Rc::new(RefCell::new(Editor {
        active: action.steps.len().saturating_sub(1),
        action,
    }));
    window.show_dialog(cx, move |dialog, w, cx| {
        let (model, dir, name, group) =
            (Rc::clone(&model), dir.clone(), name.clone(), group.clone());
        let keys = Rc::clone(&model);
        let body = v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .text_sm()
                            .child(tr("Action name"))
                            .child(Input::new(&name)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .text_sm()
                            .child(tr("Group"))
                            .child(Input::new(&group)),
                    ),
            )
            .child(
                div()
                    .id("action-steps")
                    .max_h(w.viewport_size().height * 0.48)
                    .overflow_y_scroll()
                    .child(flow(&model, &sample, cx)),
            )
            .capture_key_down(move |e, w, c| {
                let Some(change_key) = keys.borrow().shortcut(e) else {
                    return;
                };
                c.stop_propagation();
                w.prevent_default();
                if !e.is_held {
                    keys.borrow_mut().change(change_key);
                    w.refresh();
                }
            });
        dialog
            .title(tr("Text Actions"))
            .w(w.rem_size() * 36.)
            .max_w(w.viewport_size().width * 0.94)
            .child(body)
            .footer(tools::buttons(tr("Save")))
            .on_ok(move |_, w, c| {
                let recipe = &mut model.borrow_mut().action;
                recipe.name = name.read(c).value().to_string();
                recipe.group = group.read(c).value().to_string();
                if let Err(err) = recipe.save(&dir) {
                    w.push_notification(Notification::error(err.to_string()), c);
                    return false;
                }
                w.push_notification(
                    Notification::success(tr("Action saved. Open Run Action to use it.")),
                    c,
                );
                true
            })
    });
    focus.focus(window, cx);
}
