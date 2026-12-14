//! Local picker preferences. Never modify or export the installed action definition.
use std::collections::BTreeMap;
use std::collections::BTreeSet;

use gpui_kit::Entity;
use gpui_kit::KeyDownEvent;
use serde::Deserialize;
use serde::Serialize;

use super::*;
use crate::library::Library;

const SETTING: &str = "actions.preferences";

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    favorites: BTreeSet<String>,
    shortcuts: BTreeMap<String, u8>,
}

// Discovery only accepts UTF-8 file names. Built-ins reserve the hidden .builtin-* namespace.
pub(super) fn key(script: &Script) -> &str {
    script
        .path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
}

pub(super) fn defined_slot(script: &Script) -> Option<u8> {
    script.action.as_ref().and_then(|action| action.shortcut)
}

impl Preferences {
    pub(super) fn load(cx: &App) -> anyhow::Result<Self> {
        Library::global(cx)
            .read(cx)
            .setting(SETTING)
            .map_or_else(|| Ok(Self::default()), |s| Ok(serde_json::from_str(&s)?))
    }

    pub(super) fn slot(&self, script: &Script) -> Option<u8> {
        defined_slot(script).or_else(|| self.shortcuts.get(key(script)).copied())
    }

    pub(super) fn label(&self, script: &Script) -> String {
        let star = if self.favorites.contains(key(script)) {
            "★ "
        } else {
            ""
        };
        format!("{star}{}", script.name)
    }
    pub(super) fn shortcut(&self, script: &Script) -> Option<String> {
        let modifier = if cfg!(target_os = "macos") {
            "Cmd+Option"
        } else {
            "Ctrl+Alt"
        };
        Some(format!("{modifier}+{}", self.slot(script)?))
    }

    pub(super) fn matches(&self, scripts: &[Script], query: &str) -> Vec<usize> {
        let favorites = query.strip_prefix('*');
        let filter = favorites.unwrap_or(query).trim_start();
        let mut rows: Vec<_> = scripts
            .iter()
            .enumerate()
            .filter_map(|(index, script)| {
                ((favorites.is_none() || self.favorites.contains(key(script)))
                    && matches_query(script, filter))
                .then_some(index)
            })
            .collect();
        rows.sort_by_key(|&index| !self.favorites.contains(key(&scripts[index])));
        rows
    }

    fn change(&mut self, selected: &Script, scripts: &[Script], edit: Edit) -> anyhow::Result<()> {
        let id = key(selected);
        match edit {
            Edit::Favorite => {
                if !self.favorites.remove(id) {
                    self.favorites.insert(id.to_owned());
                }
            }
            Edit::Assign(slot) => {
                ensure!(
                    defined_slot(selected).is_none(),
                    "This shortcut is set in the action file."
                );
                ensure!(
                    !scripts
                        .iter()
                        .any(|script| key(script) != id && self.slot(script) == Some(slot)),
                    "Shortcut already assigned. Clear it on the other action first."
                );
                // Reclaim a slot belonging to an action that has since been removed.
                self.shortcuts.retain(|_, n| *n != slot);
                self.shortcuts.insert(id.to_owned(), slot);
            }
            Edit::Clear => {
                ensure!(
                    defined_slot(selected).is_none(),
                    "This shortcut is set in the action file."
                );
                self.shortcuts.remove(id);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Edit {
    Favorite,
    Assign(u8),
    Clear,
}

fn edit_for(event: &KeyDownEvent) -> Option<Edit> {
    let key = &event.keystroke;
    let mods = key.modifiers;
    if event.prefer_character_input {
        return None;
    }
    if !mods.modified() && key.key == "f2" {
        return Some(Edit::Favorite);
    }
    if !mods.secondary() || mods.number_of_modifiers() != 1 {
        return None;
    }
    match key.key.parse::<u8>().ok()? {
        0 => Some(Edit::Clear),
        n @ 1..=9 => Some(Edit::Assign(n)),
        _ => None,
    }
}

pub(super) fn on_key(
    list: &Entity<ListState<Picker>>,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(edit) = edit_for(event) else { return };
    cx.stop_propagation();
    window.prevent_default();
    if event.is_held {
        return;
    }
    list.update(cx, |list, cx| {
        let picker = list.delegate_mut();
        let Some(index) = picker
            .selected
            .and_then(|ix| picker.matches.get(ix.row))
            .copied()
        else {
            return;
        };
        let Some(script) = picker.scripts.get(index) else {
            return;
        };
        let mut updated = picker.preferences.clone();
        if let Err(error) = updated.change(script, &picker.scripts, edit) {
            window.push_notification(Notification::info(error.to_string()), cx);
            return;
        }
        let saved = serde_json::to_string(&updated)
            .map_err(anyhow::Error::from)
            .and_then(|value| Library::global(cx).read(cx).set_setting(SETTING, &value));
        if let Err(error) = saved {
            super::super::report(window, cx, "Couldn’t save action preferences.", &error);
            return;
        }
        picker.preferences = updated;
        picker.refresh_matches();
        let row = picker
            .matches
            .iter()
            .position(|&i| i == index)
            .unwrap_or_default();
        let selected = (!picker.matches.is_empty()).then(|| IndexPath::new(row));
        list.set_selected_index(selected, window, cx);
        list.scroll_to_selected_item(window, cx);
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[test]
    fn inbox_ai_presets_are_discoverable_and_accept_shortcuts() {
        let dir = tempfile::tempdir().expect("directory");
        let scripts = all_scripts(dir.path(), |_| {}).expect("builtins");
        let mut prefs = Preferences::default();
        for (query, id, slot) in [
            ("@ai/handoff", ".builtin-ai-handoff", 1),
            ("@ai/questions", ".builtin-ai-questions", 2),
            ("@ai/notes", ".builtin-ai-notes", 3),
        ] {
            let rows = prefs.matches(&scripts, query);
            let [index] = rows.as_slice() else {
                panic!("expected one match for {query}");
            };
            let script = &scripts[*index];
            assert_eq!(key(script), id);
            assert!(script.is_ai());
            prefs
                .change(script, &scripts, Edit::Assign(slot))
                .expect("assign");
            assert_eq!(prefs.slot(script), Some(slot));
        }
    }

    #[test]
    fn ai_entries_are_searchable_without_changing_the_default() {
        let dir = tempfile::tempdir().expect("temp");
        let (path, original) =
            automation::save_instruction(dir.path(), "Find owners", "List owners", None)
                .expect("save");
        let scripts = all_scripts(dir.path(), |s| panic!("{s}")).expect("scripts");
        assert!(!scripts[0].is_ai());
        let selected = scripts.iter().find(|s| s.path == path).expect("discovered");
        assert!(matches_query(selected, "@ai/owners"));
        assert!(matches_query(selected, "@ai owners"));
        let key = favorites::key(selected);
        let mut prefs = Preferences::default();
        prefs
            .change(selected, &scripts, Edit::Assign(3))
            .expect("assign");
        automation::save_instruction(
            dir.path(),
            "Identify people",
            "List people",
            Some((&path, &original)),
        )
        .expect("rename");
        let scripts = all_scripts(dir.path(), |s| panic!("{s}")).expect("scripts");
        let renamed = scripts
            .iter()
            .find(|s| favorites::key(s) == key)
            .expect("stable id");
        assert!(matches_query(renamed, "@ai/people"));
        assert_eq!(prefs.slot(renamed), Some(3));
    }

    #[test]
    fn favorites_sort_within_filters_and_protect_definition_shortcuts() {
        let dir = tempfile::tempdir().expect("directory");
        let mut scripts = all_scripts(dir.path(), |_| {}).expect("builtins");
        let mut preferences = Preferences::default();
        let sort = scripts
            .iter()
            .find(|s| key(s) == ".builtin-sort-lines")
            .expect("sort");
        let quote = scripts
            .iter()
            .find(|s| key(s) == ".builtin-quote")
            .expect("quote");
        preferences
            .change(sort, &scripts, Edit::Favorite)
            .expect("favorite");
        let first = preferences
            .matches(&scripts, "")
            .first()
            .copied()
            .expect("favorite first");
        assert_eq!(key(&scripts[first]), ".builtin-sort-lines");
        assert_eq!(preferences.matches(&scripts, "* @text/sort"), [first]);
        assert!(preferences.matches(&scripts, "* @markdown").is_empty());
        preferences
            .change(sort, &scripts, Edit::Assign(2))
            .expect("shortcut");
        assert!(
            preferences
                .change(quote, &scripts, Edit::Assign(2))
                .is_err()
        );
        assert_eq!(preferences.slot(quote), None);
        assert_eq!(preferences.slot(sort), Some(2));
        let script = scripts.first_mut().expect("builtin");
        script.action.as_mut().expect("action").shortcut = Some(3);
        let script = scripts.first().expect("builtin");
        assert!(
            preferences
                .change(script, &scripts, Edit::Assign(1))
                .is_err()
        );
        assert!(preferences.change(script, &scripts, Edit::Clear).is_err());
        assert_eq!(preferences.slot(script), Some(3));
    }

    #[gpui_kit::test]
    fn picker_shortcuts_keep_the_selected_action_and_persist(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Seed"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let open = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, w, c| {
                drafts.update(c, |drafts, c| {
                    open_picker(
                        all_scripts(dir.path(), |_| {}).expect("builtins"),
                        Preferences::load(c).expect("preferences"),
                        snapshot(drafts, w, c).expect("snapshot"),
                        c.weak_entity(),
                        w,
                        c,
                    );
                });
            })
            .expect("window");
            cx.run_until_parked();
        };
        let press = |cx: &mut TestAppContext, keys: &[&str]| {
            for key in keys {
                cx.update_window(window.into(), |_, w, c| w.press(key, c))
                    .expect("window");
                cx.run_until_parked();
            }
        };
        open(cx);
        press(cx, &["down", "f2", "secondary-4", "escape"]);
        cx.update(|c| {
            let preferences = Preferences::load(c).expect("preferences");
            assert!(preferences.favorites.contains(".builtin-prepend"));
            assert_eq!(preferences.shortcuts.get(".builtin-prepend"), Some(&4));
        });
        open(cx);
        press(cx, &["secondary-0", "f2", "escape"]);
        cx.update(|c| {
            let preferences = Preferences::load(c).expect("preferences");
            assert!(preferences.favorites.is_empty());
            assert!(preferences.shortcuts.is_empty());
        });
        assert_eq!(
            test_support::contents(cx, dashtext_core::Scope::All),
            ["Seed"]
        );
    }
}
