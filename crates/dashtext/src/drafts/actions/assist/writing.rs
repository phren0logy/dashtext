//! Profiles stay on this device. Inclusion belongs to one request, never to an action.
use std::cell::Cell;
use std::collections::BTreeMap;

use gpui_kit::component::Selectable as _;

use super::*;

// Keep the original free-form preference in its own setting. It can itself be JSON.
const KEY: &str = "assist.writing";
const NAMED: &str = "assist.writing.profiles";

type Profiles = BTreeMap<String, String>;

pub(super) struct Writing {
    profiles: RefCell<Profiles>,
    name: RefCell<String>,
    included: Cell<bool>,
}

fn saved(c: &App) -> anyhow::Result<Profiles> {
    let library = Library::global(c).read(c);
    let mut profiles: Profiles = library
        .setting(NAMED)
        .map(|value| serde_json::from_str(&value))
        .transpose()
        .context(tr("Writing profiles could not be read."))?
        .unwrap_or_default();
    ensure!(
        !profiles.contains_key(""),
        "{}",
        tr("Writing profiles could not be read.")
    );
    profiles.insert(String::new(), library.setting(KEY).unwrap_or_default());
    Ok(profiles)
}

impl Writing {
    pub(super) fn load(c: &App) -> Self {
        Self {
            // A malformed setting must not block editing without preferences.
            profiles: RefCell::new(saved(c).unwrap_or_default()),
            name: RefCell::default(),
            included: Cell::new(false),
        }
    }

    pub(super) fn reset(&self) {
        self.included.set(false);
    }

    fn text(&self) -> String {
        self.profiles
            .borrow()
            .get(&*self.name.borrow())
            .cloned()
            .unwrap_or_default()
    }

    fn next(&self, w: &mut Window) {
        let profiles = self.profiles.borrow();
        let next = profiles.keys().find(|name| *name > &*self.name.borrow());
        self.name.replace(next.cloned().unwrap_or_default());
        self.reset();
        w.refresh();
    }

    fn check(&self, c: &App) -> anyhow::Result<()> {
        ensure!(
            saved(c)? == *self.profiles.borrow(),
            "{}",
            tr("Writing preferences changed. Open them again before continuing.")
        );
        Ok(())
    }

    fn save(&self, name: &str, text: &str, c: &App) -> anyhow::Result<()> {
        let name = name.trim();
        let text = text.trim();
        ensure!(
            text.len() <= 2048,
            "{}",
            tr("Use up to 2 KiB for writing preferences.")
        );
        self.check(c)?;
        let mut profiles = self.profiles.borrow().clone();
        if name != *self.name.borrow() {
            // Typing another name creates a copy, never overwrites or deletes a sibling.
            let key = name.to_lowercase();
            ensure!(
                !text.is_empty()
                    && name.chars().count() <= 24
                    && !name.chars().any(char::is_control)
                    && key != tr("Default").to_lowercase()
                    && !profiles
                        .keys()
                        .any(|existing| existing.to_lowercase() == key),
                "{}",
                tr("Choose a unique profile name of up to 24 characters.")
            );
        }
        let library = Library::global(c).read(c);
        if name.is_empty() {
            library.set_setting(KEY, text)?;
            profiles.insert(String::new(), text.to_owned());
        } else {
            if text.is_empty() {
                profiles.remove(name);
            } else {
                profiles.insert(name.to_owned(), text.to_owned());
            }
            let default = profiles.remove("").unwrap_or_default();
            library.set_setting(NAMED, &serde_json::to_string(&profiles)?)?;
            profiles.insert(String::new(), default);
        }
        self.profiles.replace(profiles);
        self.name.replace(if text.is_empty() {
            String::new()
        } else {
            name.to_owned()
        });
        self.reset();
        Ok(())
    }

    pub(super) fn instruction(&self, prompt: &str, c: &App) -> anyhow::Result<String> {
        let prompt = prompt.trim();
        if !self.included.get() {
            return Ok(prompt.to_owned());
        }
        ensure!(
            !prompt.is_empty(),
            "{}",
            tr("Enter an instruction of up to 4 KiB.")
        );
        self.check(c)?;
        let text = self.text();
        ensure!(
            prompt.len() + 2 + text.len() <= 4096,
            "{}",
            tr("Keep the instruction and writing preferences together under 4 KiB.")
        );
        Ok(format!("{prompt}\n\n{text}"))
    }
}

impl Form {
    pub(super) fn writing_buttons(self: &Rc<Self>) -> gpui_kit::Div {
        let form = Rc::clone(self);
        let mut row = h_flex().flex_wrap().gap_1().child(
            Button::new("edit-writing")
                .small()
                .label(format!("{}  F8", tr("Writing preferences…")))
                .on_click(move |_, w, c| form.edit_writing(w, c)),
        );
        if self.writing.profiles.borrow().len() > 1 {
            let form = Rc::clone(self);
            let name = self.writing.name.borrow();
            let label = if name.is_empty() {
                tr("Default")
            } else {
                name.as_str()
            };
            row = row
                .child(gpui_kit::div().text_sm().child(label.to_owned()))
                .child(
                    Button::new("next-profile")
                        .small()
                        .label(format!("{}  F9", tr("Next profile")))
                        .on_click(move |_, w, _| form.writing.next(w)),
                );
        }
        if !self.writing.text().is_empty() {
            let form = Rc::clone(self);
            let included = self.writing.included.get();
            let label = if included {
                tr("Included for this edit")
            } else {
                tr("Include once")
            };
            row = row.child(
                Button::new("include-writing")
                    .small()
                    .selected(included)
                    .label(format!("{label}  Shift+F8"))
                    .on_click(move |_, w, _| form.toggle_writing(w)),
            );
        }
        row
    }

    fn toggle_writing(&self, w: &mut Window) {
        self.writing.included.set(!self.writing.included.get());
        w.refresh();
    }

    pub(super) fn writing_key(
        self: &Rc<Self>,
        event: &gpui_kit::KeyDownEvent,
        w: &mut Window,
        c: &mut App,
    ) -> bool {
        let key = &event.keystroke;
        let mods = key.modifiers;
        if event.prefer_character_input || mods.number_of_modifiers() != u8::from(mods.shift) {
            return false;
        }
        let next = key.key == "f9" && !mods.shift && self.writing.profiles.borrow().len() > 1;
        if !next && (key.key != "f8" || (mods.shift && self.writing.text().is_empty())) {
            return false;
        }
        w.prevent_default();
        c.stop_propagation();
        if !event.is_held {
            if next {
                self.writing.next(w);
            } else if mods.shift {
                self.toggle_writing(w);
            } else {
                self.edit_writing(w, c);
            }
        }
        true
    }

    fn edit_writing(self: &Rc<Self>, w: &mut Window, c: &mut App) {
        let profiles = match saved(c) {
            Ok(profiles) => profiles,
            Err(err) => {
                w.push_notification(Notification::error(err.to_string()), c);
                return;
            }
        };
        if *self.writing.profiles.borrow() != profiles {
            self.writing.reset();
            if !profiles.contains_key(&*self.writing.name.borrow()) {
                self.writing.name.take();
            }
            self.writing.profiles.replace(profiles);
        }
        let title = tr("Profile name (blank for default)");
        let name = tools::field(&self.writing.name.borrow(), title, w, c);
        let text = self.writing.text();
        let field = c.new(|cx| {
            TextareaState::new(w, cx)
                .soft_wrap(true)
                .auto_grow(2, 5)
                .submit_on_enter(true)
                .placeholder(tr("Tone, spelling, terminology or formatting"))
                .default_value(text)
        });
        let focus = field.focus_handle(c);
        let form = Rc::clone(self);
        w.open_dialog(c, move |dialog, w, _| {
            let form = Rc::clone(&form);
            let field = field.clone();
            let clear = field.clone();
            let name = name.clone();
            dialog
                .title(tr("Writing preferences…"))
                .max_w(w.viewport_size().width * 0.94)
                .child(gpui_kit::div().text_sm().child(tr("Saved on this device. A new name saves a copy. Save blank text to clear the selected profile.")))
                .child(
                    gpui_kit::div()
                        .capture_action(|_: &IndentInline, w, c| {
                            c.stop_propagation();
                            w.focus_next(c);
                        })
                        .capture_action(|_: &OutdentInline, w, c| {
                            c.stop_propagation();
                            w.focus_prev(c);
                        })
                        .child(Textarea::new(&field).aria_label(tr("Writing preferences…"))),
                )
                .child(Input::new(&name).aria_label(title))
                .child(
                    Button::new("clear-writing")
                        .small()
                        .label(tr("Clear"))
                        .on_click(move |_, w, c| {
                            clear.update(c, |field, c| field.set_value("", w, c));
                            clear.focus_handle(c).focus(w, c);
                        }),
                )
                .footer(tools::buttons(tr("Save")))
                .on_ok(move |_, w, c| {
                    if let Err(error) = form.writing.save(&name.read(c).value(), &field.read(c).value(), c) {
                        w.push_notification(Notification::error(error.to_string()), c);
                        return false;
                    }
                    w.refresh();
                    true
                })
        });
        focus.focus(w, c);
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;

    #[gpui_kit::test]
    fn saving_an_action_excludes_even_selected_preferences(cx: &mut TestAppContext) {
        let dir = crate::test_support::init(cx, &["Sample"]);
        let (window, _) =
            crate::test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        for key in [
            "secondary-j",
            ">Tighten",
            "f8",
            ">Use Canadian spelling",
            "tab",
            ">Work",
            "enter",
            "f9",
            "f8",
            ">Use headings",
            "enter",
            "f9",
            "shift-f8",
            "secondary-shift-s",
            ">Short",
            "enter",
        ] {
            cx.update_window(window.into(), |_, w, c| {
                if let Some(text) = key.strip_prefix('>') {
                    w.input(text, c);
                } else {
                    w.press(key, c);
                }
            })
            .expect("window");
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
        cx.update(|c| {
            assert_eq!(
                saved(c).expect("profiles").get("Work").map(String::as_str),
                Some("Use Canadian spelling")
            );
            assert_eq!(Writing::load(c).text(), "Use headings");
        });
        let actions = discover(&dir.path().join("actions"), |_| {}).expect("actions");
        assert_eq!(actions.len(), 1);
        let action = actions[0].action.as_ref().expect("instruction");
        assert_eq!(action.instruction(), Some("Tighten"));
    }

    #[gpui_kit::test]
    fn cycling_profiles_resets_consent_and_never_overwrites_a_sibling(cx: &mut TestAppContext) {
        let _dir = crate::test_support::init(cx, &["Sample"]);
        let (window, _) =
            crate::test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update_window(window.into(), |_, w, c| {
            let library = Library::global(c);
            let legacy = r#"{"rule":"use headings"}"#;
            library
                .read(c)
                .set_setting(KEY, legacy)
                .expect("old setting");
            let writing = Writing::load(c);
            assert_eq!(writing.text(), legacy);
            writing.save(" Work ", "Be concise", c).expect("create");
            writing.save("Casual", "Conversational", c).expect("copy");
            for name in [
                "Work",
                "work",
                tr("Default"),
                "",
                "two\nlines",
                "abcdefghijklmnopqrstuvwxyz",
            ] {
                assert!(writing.save(name, "Overwrite", c).is_err());
            }
            assert!(writing.save("New", "", c).is_err());
            writing.included.set(true);
            assert_eq!(
                writing.instruction("Trim", c).expect("send"),
                "Trim\n\nConversational"
            );
            writing.next(w);
            assert_eq!(writing.text(), "Be concise");
            assert_eq!(writing.instruction("Trim", c).expect("off"), "Trim");
            writing.next(w);
            assert_eq!(writing.text(), legacy);
            writing.next(w);
            assert_eq!(writing.text(), "Conversational");
            let stale = Writing::load(c);
            writing.save("Casual", " ", c).expect("delete");
            assert_eq!(writing.text(), legacy);
            assert!(stale.save("Other", "Stale", c).is_err());
            let fresh = Writing::load(c);
            assert_eq!(fresh.text(), legacy);
            fresh.next(w);
            assert_eq!(fresh.text(), "Be concise");
            assert!(!fresh.included.get());
        })
        .expect("window");
    }

    #[gpui_kit::test]
    fn invalid_profile_data_stays_intact_and_does_not_block_plain_edits(cx: &mut TestAppContext) {
        let _dir = crate::test_support::init(cx, &[]);
        cx.update(|c| {
            let library = Library::global(c);
            library
                .read(c)
                .set_setting(NAMED, "{")
                .expect("bad profiles");
            let writing = Writing::load(c);
            assert!(writing.save("New", "Concise", c).is_err());
            assert_eq!(writing.instruction("Trim", c).expect("off"), "Trim");
            assert_eq!(library.read(c).setting(NAMED).as_deref(), Some("{"));
        });
    }

    #[gpui_kit::test]
    fn preferences_require_opt_in_and_are_bound_to_the_reviewed_text(cx: &mut TestAppContext) {
        let _dir = crate::test_support::init(cx, &[]);
        cx.update(|c| {
            let writing = Writing::load(c);
            writing
                .save("", "  Use Canadian spelling.  ", c)
                .expect("save");
            let other = Writing::load(c);
            assert_eq!(writing.instruction("Edit", c).expect("off"), "Edit");
            writing.included.set(true);
            assert_eq!(
                writing.instruction("Edit", c).expect("included"),
                "Edit\n\nUse Canadian spelling."
            );
            assert_eq!(other.instruction("Edit", c).expect("other"), "Edit");
            writing.reset();
            assert_eq!(writing.instruction("Edit", c).expect("retry"), "Edit");
            writing.included.set(true);
            other.save("", "  ", c).expect("clear");
            assert!(Writing::load(c).text().is_empty());
            assert!(writing.instruction("Edit", c).is_err());
            assert!(writing.save("", "Stale", c).is_err());
        });
    }

    #[gpui_kit::test]
    fn byte_limits_include_the_separator_and_require_an_instruction(cx: &mut TestAppContext) {
        let _dir = crate::test_support::init(cx, &[]);
        cx.update(|c| {
            let writing = Writing::load(c);
            writing.save("", &"é".repeat(1024), c).expect("2 KiB");
            assert!(writing.save("", &"é".repeat(1025), c).is_err());
            writing.included.set(true);
            assert!(writing.instruction(" \n", c).is_err());
            assert_eq!(
                writing
                    .instruction(&"á".repeat(1023), c)
                    .expect("4 KiB")
                    .len(),
                4096
            );
            assert!(writing.instruction(&"a".repeat(2047), c).is_err());
        });
    }
}
