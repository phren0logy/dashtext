//! Look up bindings in their owning context, even when the search field has focus.
use gpui_kit::Action;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::AsKeystroke as _;
use gpui_kit::Context;
use gpui_kit::Div;
use gpui_kit::Focusable as _;
use gpui_kit::InteractiveElement as _;
use gpui_kit::IntoElement;
use gpui_kit::KeyContext;
use gpui_kit::MenuItem;
use gpui_kit::ParentElement as _;
use gpui_kit::Styled as _;
use gpui_kit::Task;
use gpui_kit::Window;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::list::List;
use gpui_kit::component::list::ListDelegate;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::list::ListState;
use gpui_kit::div;

use crate::commands;
use crate::dialogs::Dialogs as _;
use crate::i18n::tr;

pub fn binding(action: &dyn Action, context: &str, w: &Window) -> Option<String> {
    let binding = w.highest_precedence_binding_for_action_in_context(
        action,
        KeyContext::parse(context).ok()?,
    )?;
    let keys = binding
        .keystrokes()
        .iter()
        .map(|k| Kbd::format(k.as_keystroke()))
        .collect::<Vec<_>>();
    (!keys.is_empty()).then(|| keys.join(" "))
}

pub fn label(text: &str, command: &dyn Action, context: &str, window: &Window) -> String {
    binding(command, context, window)
        .map_or_else(|| text.to_owned(), |key| format!("{text}  {key}"))
}

pub fn cap(key: String, cx: &App) -> Div {
    div()
        .flex_none()
        .text_xs()
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(cx.theme().foreground)
        .bg(cx.theme().muted)
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius)
        .px_1()
        .child(key)
}

pub fn hint(label: &'static str, key: String, cx: &App) -> Div {
    h_flex()
        .gap_1()
        .text_xs()
        .text_color(cx.theme().foreground)
        .child(cap(key, cx))
        .child(label)
}

pub fn action(
    label: &'static str,
    command: &dyn Action,
    context: &str,
    w: &Window,
    cx: &App,
) -> Option<Div> {
    Some(hint(label, binding(command, context, w)?, cx))
}

struct Row {
    group: &'static str,
    name: String,
    key: String,
}

fn add_context_keys(result: &mut Vec<Row>, cx: &App) {
    for (key, label) in crate::drafts::processing_keys() {
        result.push(Row {
            group: tr("Process Inbox"),
            name: label.to_owned(),
            key: key.to_owned(),
        });
    }
    for (name, key) in [
        (tr("Save as Action…"), crate::drafts::SAVE_AS_KEY),
        (tr("Update Action…"), "F2"),
        (tr("Next provider"), "F6"),
        (tr("Test and list models"), "F7"),
        (tr("Test CLI"), "F7"),
        (tr("Writing preferences…"), "F8"),
        (tr("Include once"), "Shift+F8"),
        (tr("Next profile"), "F9"),
        (tr("Generate"), "Enter"),
        (tr("Cancel"), "Esc"),
    ] {
        result.push(Row {
            group: tr("Edit with AI…"),
            name: name.to_owned(),
            key: key.to_owned(),
        });
    }
    for (name, key) in [
        (tr("Previous change"), "←"),
        (tr("Next change"), "→"),
        (tr("Reject or accept change"), "Space"),
        (tr("Toggle change and advance"), "Shift+Space"),
        (tr("Refine instruction"), "R"),
        (tr("Previous suggestion"), "P"),
        (tr("Next suggestion"), "N"),
        (tr("Apply"), "Enter"),
        (tr("Cancel"), "Esc"),
    ] {
        result.push(Row {
            group: tr("Review AI edit"),
            name: name.to_owned(),
            key: key.to_owned(),
        });
    }
    for (name, key) in crate::drafts::action_keys(cx) {
        result.push(Row {
            group: tr("Run Action"),
            name,
            key,
        });
    }
}

fn menu_rows(w: &Window) -> Vec<Row> {
    use commands::DRAFTS_CONTEXT as drafts;
    use commands::EDITOR_CONTEXT as editor;
    let mut result = Vec::new();
    for menu in crate::menus::build(crate::menus::MenuState {
        draft: Some((dashtext_core::Folder::Inbox, false)),
        trash_is_empty: true,
    }) {
        for item in menu.items {
            if let MenuItem::Action { name, action, .. } = item {
                for (context, group) in [
                    (drafts, tr("Library")),
                    (editor, tr("Editor")),
                    ("Input", tr("Edit")),
                ] {
                    if let Some(key) = binding(&*action, context, w) {
                        result.push(Row {
                            group,
                            name: name.to_string(),
                            key,
                        });
                        break;
                    }
                }
            }
        }
    }
    result
}

fn list_commands() -> [(&'static str, &'static str, &'static dyn Action); 5] {
    use gpui_kit::base::actions;
    [
        (
            "List",
            tr("Edit selected draft"),
            &actions::Confirm { secondary: false },
        ),
        (
            "List",
            tr("Clear search, then return to editor"),
            &actions::Cancel,
        ),
        (
            commands::LIST_CONTEXT,
            tr("Select all drafts"),
            &commands::SelectAllDrafts,
        ),
        ("List", tr("Extend selection"), &actions::ExtendSelectionUp),
        (
            "List",
            tr("Extend selection"),
            &actions::ExtendSelectionDown,
        ),
    ]
}

fn rows(w: &Window, cx: &App) -> Vec<Row> {
    use commands::CAPTURE_CONTEXT as capture;
    use commands::EDITOR_CONTEXT as editor;
    let mut result = menu_rows(w);
    let mut add = |group, context, label: &'static str, command: &dyn Action| {
        if let Some(key) = binding(command, context, w) {
            result.push(Row {
                group,
                name: label.to_owned(),
                key,
            });
        }
    };
    for (context, label, command) in list_commands() {
        add(tr("Search"), context, label, command);
    }
    add(
        tr("Editor"),
        editor,
        tr("Markdown Preview"),
        &commands::ToggleSplitPreview,
    );
    let review = tr("Review AI edit");
    add(review, "ReviewResult", tr("Send To…"), &commands::SendTo);
    add(tr("Editor"), editor, tr("Focus list"), &commands::FocusList);
    for (label, command) in [
        (tr("Save to Inbox"), &commands::SaveCapture as &dyn Action),
        (tr("Send To…"), &commands::SendTo),
        (tr("Edit with AI…"), &commands::AssistText),
        (tr("Tags"), &commands::EditTags),
        (tr("Flag"), &commands::ToggleFlag),
        (tr("Append to Today’s Note"), &commands::CaptureToday),
        (tr("Append to draft"), &commands::AppendCapture),
        (tr("Prepend to draft"), &commands::PrependCapture),
        (
            tr("Save to Inbox and edit Heddly"),
            &commands::CaptureWithTags,
        ),
        (
            tr("Close and keep the text for later"),
            &commands::DismissCapture,
        ),
    ] {
        add(tr("Quick Capture"), capture, label, command);
    }
    for (label, command) in [
        (tr("Choose tag"), &input::MoveUp as &dyn Action),
        (tr("Choose tag"), &input::MoveDown),
        (tr("Add tag"), &input::IndentInline),
        (
            tr("Add tag"),
            &input::Enter {
                secondary: false,
                shift: false,
            },
        ),
    ] {
        add(tr("Quick Capture"), "Input", label, command);
    }
    add(
        tr("Scratchpad"),
        "Scratchpad",
        tr("Send to Inbox"),
        &commands::SaveCapture,
    );
    add(
        tr("Scratchpad"),
        "Scratchpad",
        tr("Close and keep the text for later"),
        &commands::CloseWindow,
    );
    add(
        tr("Scratchpad"),
        "Scratchpad",
        tr("Save Draft"),
        &commands::SaveDraft,
    );
    add_context_keys(&mut result, cx);
    let contexts = w.context_stack();
    if let Some((_, group)) = [
        (capture, tr("Quick Capture")),
        ("Scratchpad", tr("Scratchpad")),
        (editor, tr("Editor")),
    ]
    .into_iter()
    .find(|(name, _)| contexts.iter().any(|ctx| ctx.contains(name)))
    {
        result.sort_by_key(|row| row.group != group);
    }
    result
}

// Keep the native keycaps visible, but let people type and hear their names.
fn key_names(key: &str) -> String {
    if key.is_ascii() {
        return key.to_owned();
    }
    key.replace('⌃', "Ctrl+")
        .replace('⌥', "Option+")
        .replace('⇧', "Shift+")
        .replace('⌘', "Command+")
        .replace('⏎', "Enter")
        .replace('⎋', "Escape")
        .replace('←', "Left")
        .replace('→', "Right")
        .replace('↑', "Up")
        .replace('↓', "Down")
}

// Keycaps follow platform order. Search also accepts e.g. Cmd-Shift-M for ⇧⌘M.
fn chord_matches(word: &str, names: &str) -> bool {
    if !word.contains(['+', '-']) {
        return false;
    }
    let mut query = word.split(['+', '-']).collect::<Vec<_>>();
    let key = names.to_lowercase().replace("command", "cmd");
    let mut parts = key.split('+').collect::<Vec<_>>();
    for part in &mut query {
        if *part == "command" {
            *part = "cmd";
        }
    }
    query.sort_unstable();
    parts.sort_unstable();
    query == parts
}

struct Guide {
    rows: Vec<Row>,
    visible: Vec<usize>,
}

impl Guide {
    fn filter(&mut self, query: &str) {
        let query = query.to_lowercase();
        self.visible = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let names = key_names(&row.key);
                let short = names.replace("Command", "Cmd");
                let aliases = if [
                    tr("Check Writing…"),
                    tr("Next writing suggestion"),
                    tr("Previous writing suggestion"),
                ]
                .contains(&row.name.as_str())
                {
                    format!(
                        "Harper spelling grammar {}",
                        tr("Spelling and grammar (English)")
                    )
                } else {
                    String::new()
                };
                let text = format!(
                    "{} {} {} {names} {short} {aliases}",
                    row.group, row.name, row.key
                )
                .to_lowercase();
                query
                    .split_whitespace()
                    .all(|word| text.contains(word) || chord_matches(word, &names))
                    .then_some(index)
            })
            .collect();
    }
}

pub fn open(_: &commands::KeyboardShortcuts, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let rows = rows(window, cx);
    let visible = (0..rows.len()).collect();
    let list = cx.new(|cx| ListState::new(Guide { rows, visible }, window, cx).searchable(true));
    let focus = list.focus_handle(cx);
    window.show_dialog(cx, move |dialog, w, cx| {
        let rem = w.rem_size();
        let height = (w.viewport_size().height - rem * 9.).clamp(rem * 6., rem * 16.);
        dialog
            .title(
                h_flex()
                    .gap_2()
                    .child(tr("Keyboard shortcuts"))
                    .child(cap("Esc".to_owned(), cx)),
            )
            .child(
                div()
                    .on_action(|_: &commands::KeyboardShortcuts, w, c| w.close_dialog(c))
                    .child(
                        List::new(&list)
                            .search_placeholder(tr("Search commands or keys…"))
                            .h(height),
                    ),
            )
    });
    focus.focus(window, cx);
}

impl ListDelegate for Guide {
    type Item = ListItem;
    fn items_count(&self, _: usize, _: &App) -> usize {
        self.visible.len()
    }
    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.filter(query);
        cx.notify();
        Task::ready(())
    }
    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }
    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let row = self.rows.get(*self.visible.get(ix.row)?)?;
        Some(
            ListItem::new(format!("{}-{}-{}", row.group, row.name, row.key))
                .accessibility_label(format!(
                    "{} · {} · {}",
                    row.group,
                    row.name,
                    key_names(&row.key)
                ))
                .py_1()
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(row.group),
                                )
                                .child(div().truncate().child(row.name.clone())),
                        )
                        .child(cap(row.key.clone(), cx)),
                ),
        )
    }
    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div().p_3().child(tr("No matching shortcuts"))
    }
    fn cancel(&mut self, w: &mut Window, c: &mut Context<ListState<Self>>) {
        w.close_dialog(c);
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::capture::CaptureWindow;
    use crate::test_support;

    #[gpui_kit::test]
    fn guide_returns_to_capture_tags(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, capture) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        cx.update_window(window.into(), |_, w, c| w.press("secondary-shift-t", c))
            .expect("focus tags");
        cx.run_until_parked();
        let tags = cx
            .update_window(window.into(), |_, w, c| {
                let focus = w.focused(c).expect("tags");
                assert_ne!(focus, capture.focus_handle(c));
                let rows = rows(w, c);
                let (enter, esc) = if cfg!(target_os = "macos") {
                    ("⏎", "⎋")
                } else {
                    ("Enter", "Esc")
                };
                for (group, name, key) in [
                    (tr("Quick Capture"), tr("Add tag"), "Tab"),
                    (tr("Search"), tr("Edit selected draft"), enter),
                    (tr("Search"), tr("Clear search, then return to editor"), esc),
                    (tr("Edit with AI…"), tr("Include once"), "Shift+F8"),
                    (tr("Review AI edit"), tr("Refine instruction"), "R"),
                    (
                        tr("Review AI edit"),
                        tr("Toggle change and advance"),
                        "Shift+Space",
                    ),
                ] {
                    assert!(
                        rows.iter()
                            .any(|r| r.group == group && r.name == name && r.key == key),
                        "{group} {name} {key}"
                    );
                }
                focus
            })
            .expect("guide rows");
        for dismiss in ["f1", "escape"] {
            cx.update_window(window.into(), |_, w, c| w.press("f1", c))
                .expect("open guide");
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                assert!(w.has_active_dialog(c));
                w.input("review", c);
                w.press(dismiss, c);
            })
            .expect("dismiss guide");
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                assert!(!w.has_active_dialog(c));
                assert!(tags.is_focused(w));
            })
            .expect("restored focus");
        }
    }

    #[test]
    fn native_keys_are_searchable_by_name_and_symbol() {
        let mut guide = Guide {
            rows: vec![Row {
                group: "Quick Capture",
                name: "Save".into(),
                key: "⌘⏎".into(),
            }],
            visible: Vec::new(),
        };
        for query in ["cmd+enter", "command+enter", "⌘⏎"] {
            guide.filter(query);
            assert_eq!(guide.visible, [0]);
        }
        guide.rows[0].key = "⇧⌘M".into();
        for query in ["cmd-shift-m", "Command+Shift+M", "shift+cmd+m"] {
            guide.filter(query);
            assert_eq!(guide.visible, [0]);
        }
        guide.rows[0].name = tr("Check Writing…").into();
        guide.rows[0].key = "F7".into();
        guide.filter("Harper grammar spelling");
        assert_eq!(guide.visible, [0]);
        assert_eq!(key_names("⌥⇧⌘→"), "Option+Shift+Command+Right");
    }

    #[test]
    fn words_match_across_context_key_and_command() {
        let mut guide = Guide {
            rows: vec![
                Row {
                    group: "Quick Capture",
                    name: "Prepend to draft".into(),
                    key: "Ctrl+Shift+P".into(),
                },
                Row {
                    group: "Library",
                    name: "Run Action".into(),
                    key: "Ctrl+Shift+P".into(),
                },
            ],
            visible: Vec::new(),
        };
        guide.filter("shift+p");
        assert_eq!(guide.visible, [0, 1]);
        guide.filter("PREPEND  capture Ctrl");
        assert_eq!(guide.visible, [0]);
        guide.filter("nothing");
        assert!(guide.visible.is_empty());
        guide.filter("");
        assert_eq!(guide.visible, [0, 1]);
    }
}
