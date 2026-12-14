//! Only the text is saved. Inclusion belongs to one request, never to an action.
use std::cell::Cell;

use gpui_kit::component::Selectable as _;

use super::*;

const KEY: &str = "assist.writing";

pub(super) struct Writing {
    text: RefCell<String>,
    included: Cell<bool>,
}

fn saved(c: &App) -> String {
    Library::global(c).read(c).setting(KEY).unwrap_or_default()
}

impl Writing {
    pub(super) fn load(c: &App) -> Self {
        Self {
            text: RefCell::new(saved(c)),
            included: Cell::new(false),
        }
    }

    pub(super) fn reset(&self) {
        self.included.set(false);
    }

    fn check(&self, c: &App) -> anyhow::Result<()> {
        ensure!(
            saved(c) == *self.text.borrow(),
            "{}",
            tr("Writing preferences changed. Open them again before continuing.")
        );
        Ok(())
    }

    fn save(&self, text: &str, c: &App) -> anyhow::Result<()> {
        let text = text.trim();
        ensure!(
            text.len() <= 2048,
            "{}",
            tr("Use up to 2 KiB for writing preferences.")
        );
        self.check(c)?;
        Library::global(c).read(c).set_setting(KEY, text)?;
        self.text.replace(text.to_owned());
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
        let text = self.text.borrow();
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
        if !self.writing.text.borrow().is_empty() {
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
        if event.prefer_character_input
            || key.key != "f8"
            || mods.number_of_modifiers() != u8::from(mods.shift)
            || (mods.shift && self.writing.text.borrow().is_empty())
        {
            return false;
        }
        w.prevent_default();
        c.stop_propagation();
        if !event.is_held {
            if mods.shift {
                self.toggle_writing(w);
            } else {
                self.edit_writing(w, c);
            }
        }
        true
    }

    fn edit_writing(self: &Rc<Self>, w: &mut Window, c: &mut App) {
        let text = saved(c);
        if *self.writing.text.borrow() != text {
            self.writing.reset();
            self.writing.text.replace(text.clone());
        }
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
            dialog
                .title(tr("Writing preferences…"))
                .max_w(w.viewport_size().width * 0.94)
                .child(gpui_kit::div().text_sm().child(tr("Saved on this device. Include once sends these preferences with your next edit. Save a blank field to clear them.")))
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
                    if let Err(error) = form.writing.save(&field.read(c).value(), c) {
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
            "enter",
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
        cx.update(|c| assert_eq!(saved(c), "Use Canadian spelling"));
        let actions = discover(&dir.path().join("actions"), |_| {}).expect("actions");
        assert_eq!(actions.len(), 1);
        let action = actions[0].action.as_ref().expect("instruction");
        assert_eq!(action.instruction(), Some("Tighten"));
    }

    #[gpui_kit::test]
    fn preferences_require_opt_in_and_are_bound_to_the_reviewed_text(cx: &mut TestAppContext) {
        let _dir = crate::test_support::init(cx, &[]);
        cx.update(|c| {
            let writing = Writing::load(c);
            writing.save("  Use Canadian spelling.  ", c).expect("save");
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
            other.save("  ", c).expect("clear");
            assert!(saved(c).is_empty());
            assert!(writing.instruction("Edit", c).is_err());
            assert!(writing.save("Stale", c).is_err());
        });
    }

    #[gpui_kit::test]
    fn byte_limits_include_the_separator_and_require_an_instruction(cx: &mut TestAppContext) {
        let _dir = crate::test_support::init(cx, &[]);
        cx.update(|c| {
            let writing = Writing::load(c);
            writing.save(&"é".repeat(1024), c).expect("2 KiB");
            assert!(writing.save(&"é".repeat(1025), c).is_err());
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
