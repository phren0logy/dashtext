//! Shared between Quick Capture and both tag dialogs.
mod dialog;
pub use dialog::DialogSuggestions;
use gpui_kit::App;
use gpui_kit::Entity;
use gpui_kit::EntityInputHandler as _;
use gpui_kit::SharedString;
use gpui_kit::Window;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::InputState;

use crate::omatags;

fn token(query: &str, cursor: usize) -> std::ops::Range<usize> {
    let (before, after) = query.split_at_checked(cursor).unwrap_or((query, ""));
    let start = before.rfind(',').map_or(0, |i| i + 1);
    let end = after.find(',').map_or(query.len(), |i| before.len() + i);
    start..end
}

fn matches<'a>(
    query: &str,
    cursor: usize,
    known: &'a [String],
) -> impl Iterator<Item = &'a String> {
    let prefix = query
        .get(token(query, cursor))
        .unwrap_or_default()
        .trim()
        .trim_start_matches('#')
        .to_lowercase();
    let active = dashtext_core::parse_tags(query);
    known
        .iter()
        .filter(move |tag| tag.starts_with(&prefix) && !active.contains(tag))
        .take(5)
}

pub fn complete(input: &Entity<InputState>, tag: &str, window: &mut Window, cx: &mut App) {
    input.update(cx, |state, cx| {
        let value = state.value();
        let range = token(&value, state.cursor());
        let space = if range.start == 0 { "" } else { " " };
        let suffix = if range.end == value.len() { ", " } else { "" };
        state.set_selected_range(range, cx);
        state.replace_text_in_range(None, &format!("{space}{tag}{suffix}"), window, cx);
        state.focus(window, cx);
    });
}

pub fn local_choices(query: &str) -> anyhow::Result<omatags::Choices> {
    let mut result = omatags::suggest(query)?;
    let mut seen = std::collections::HashSet::new();
    result.names = result
        .names
        .into_iter()
        .filter(|s| !s.contains(','))
        .flat_map(|s| dashtext_core::parse_tags(&s))
        .filter(|s| seen.insert(omatags::key(s)))
        .collect();
    Ok(result)
}

fn merged<'a>(
    value: &str,
    cursor: usize,
    known: &'a [String],
    system: Option<&'a omatags::Choices>,
) -> Vec<&'a String> {
    let mut local: Vec<_> = matches(value, cursor, known).collect();
    let Some(system) = system else { return local };
    let prefix = omatags::key(
        value
            .get(token(value, cursor))
            .unwrap_or_default()
            .trim()
            .trim_start_matches('#'),
    );
    if !system.legacy && system.prefix != prefix {
        return local;
    }
    let mut seen = dashtext_core::parse_tags(value)
        .iter()
        .chain(local.iter().copied())
        .map(|s| omatags::key(s))
        .collect::<std::collections::HashSet<_>>();
    let mut additional = system
        .names
        .iter()
        .filter(|name| {
            let key = omatags::key(name);
            (!system.legacy || key.starts_with(&prefix)) && seen.insert(key)
        })
        .peekable();
    // Preserve the first local match and reserve room for system-only names.
    if additional.peek().is_some() {
        local.truncate(4);
        local.extend(additional.take(5 - local.len()));
    }
    local
}

pub fn suggestions<'a>(
    input: &Entity<InputState>,
    known: &'a [String],
    system: Option<&'a omatags::Choices>,
    cx: &App,
) -> Vec<&'a String> {
    let state = input.read(cx);
    merged(&state.value(), state.cursor(), known, system)
}

pub fn suggestion_buttons(
    input: &Entity<InputState>,
    suggestions: Vec<&String>,
    selected: Option<usize>,
) -> Vec<Button> {
    suggestions
        .into_iter()
        .enumerate()
        .map(|(index, tag)| {
            let input = input.clone();
            let tag = tag.clone();
            Button::new(SharedString::from(tag.clone()))
                .small()
                .ghost()
                .selected(selected == Some(index))
                .label(tag.clone())
                .on_click(move |_, w, c| complete(&input, &tag, w, c))
        })
        .collect()
}

pub fn query(input: &Entity<InputState>, cx: &App) -> String {
    let state = input.read(cx);
    state
        .value()
        .get(token(&state.value(), state.cursor()))
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn system_suggestions<'a>(
    input: &Entity<InputState>,
    choices: &'a omatags::Choices,
    cx: &App,
) -> Vec<&'a String> {
    let state = input.read(cx);
    let value = state.value();
    let prefix = crate::omatags::key(value.get(token(&value, state.cursor())).unwrap_or_default());
    if !choices.legacy && choices.prefix != prefix {
        return vec![];
    }
    let active = value
        .split(',')
        .map(crate::omatags::key)
        .collect::<std::collections::HashSet<_>>();
    choices
        .names
        .iter()
        .filter(|name| {
            let key = crate::omatags::key(name);
            (!choices.legacy || key.starts_with(&prefix)) && !active.contains(&key)
        })
        .take(5)
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn system_names_get_a_slot_without_duplicate_unicode_or_alias_filtering() {
        let local = ["work", "work/a", "work/b", "work/c", "work/d"].map(str::to_owned);
        let mut system = super::omatags::Choices {
            legacy: false,
            prefix: "wo".to_owned(),
            names: vec!["WORK".into(), "STRASSE".into(), "Projects".into()],
        };
        let value = "Straße, wo";
        assert_eq!(
            super::merged(value, value.len(), &local, Some(&system)),
            ["work", "work/a", "work/b", "work/c", "Projects"]
        );
        assert!(super::merged(value, 1, &local, Some(&system)).is_empty());
        system.legacy = true;
        assert_eq!(
            super::merged(value, value.len(), &local, Some(&system)),
            local.iter().collect::<Vec<_>>()
        );
    }

    #[test]
    fn recent_order_and_nested_prefix_skip_existing_tags() {
        let known = ["work/calls", "travel", "work/today"].map(str::to_owned);
        let query = "café, wo, work/today";
        let cursor = "café, wo".len();
        assert_eq!(query.get(super::token(query, cursor)), Some(" wo"));
        assert_eq!(
            super::matches(query, cursor, &known).collect::<Vec<_>>(),
            ["work/calls"]
        );
        assert_eq!(
            super::matches("Travel, ", "Travel, ".len(), &known).collect::<Vec<_>>(),
            ["work/calls", "work/today"]
        );
        assert_eq!(
            super::matches("work/calls, #WORK/", "work/calls, #WORK/".len(), &known)
                .collect::<Vec<_>>(),
            ["work/today"]
        );
    }
}
