//! Saving an instruction is local. Only Generate starts a request.
use super::*;

pub(crate) const SAVE_AS_KEY: &str = if cfg!(target_os = "macos") {
    "Cmd+Shift+S"
} else {
    "Ctrl+Shift+S"
};

impl Form {
    fn can_update(&self) -> bool {
        self.script
            .borrow()
            .as_ref()
            .is_some_and(|script| favorites::key(script).ends_with(".action.json"))
    }

    pub(super) fn save_buttons(self: &Rc<Self>) -> gpui_kit::Div {
        let save = Rc::clone(self);
        let mut row = h_flex().flex_wrap().gap_1().child(
            Button::new("save-ai-as")
                .small()
                .label(format!("{}  {SAVE_AS_KEY}", tr("Save as Action…")))
                .on_click(move |_, w, c| save.name_action(false, w, c)),
        );
        if self.can_update() {
            let update = Rc::clone(self);
            row = row.child(
                Button::new("update-ai")
                    .small()
                    .label(format!("{}  F2", tr("Update Action…")))
                    .on_click(move |_, w, c| update.name_action(true, w, c)),
            );
        }
        row
    }

    pub(super) fn save_shortcut(
        self: &Rc<Self>,
        event: &gpui_kit::KeyDownEvent,
        w: &mut Window,
        c: &mut App,
    ) {
        let key = &event.keystroke;
        let mods = key.modifiers;
        if event.prefer_character_input {
            return;
        }
        let update = match key.key.as_str() {
            "s" if mods.secondary(c) && mods.shift && mods.number_of_modifiers() == 2 => false,
            "f2" if !mods.modified() && self.can_update() => true,
            _ => return,
        };
        c.stop_propagation();
        w.prevent_default();
        if !event.is_held {
            self.name_action(update, w, c);
        }
    }

    fn name_action(self: &Rc<Self>, update: bool, w: &mut Window, c: &mut App) {
        let instruction = self.prompt.read(c).value().trim().to_owned();
        if instruction.is_empty() || instruction.len() > 4096 {
            w.push_notification(
                Notification::error(tr("Enter an instruction of up to 4 KiB.")),
                c,
            );
            return;
        }
        let existing = self.script.borrow().clone().filter(|_| update);
        let old_name = existing
            .as_ref()
            .and_then(|s| s.action.as_ref())
            .map_or("", |a| a.name.as_str());
        let name = tools::field(old_name, tr("Action name"), w, c);
        let focus = name.focus_handle(c);
        let form = Rc::clone(self);
        let title = if update {
            tr("Update Action…")
        } else {
            tr("Save as Action…")
        };
        w.show_dialog(c, move |dialog, _, _| {
            let (name, form, existing, instruction) = (
                name.clone(),
                Rc::clone(&form),
                existing.clone(),
                instruction.clone(),
            );
            dialog
                .title(title)
                .child(Input::new(&name).aria_label(tr("Action name")))
                .child(tr(
                    "Save only the name and instruction. Exported actions include the instruction.",
                ))
                .footer(tools::buttons(tr("Save")))
                .on_ok(move |_, w, c| {
                    let target = existing
                        .as_ref()
                        .and_then(|s| Some((s.path.as_path(), s.action.as_ref()?)));
                    let result = Paths::actions().and_then(|dir| {
                        automation::save_instruction(
                            &dir,
                            &name.read(c).value(),
                            &instruction,
                            target,
                        )
                    });
                    match result {
                        Ok((path, action)) => {
                            form.script.replace(Some(Script {
                                name: action.name.clone(),
                                path,
                                action: Some(action),
                            }));
                            w.push_notification(
                                Notification::success(tr(
                                    "Action saved. Open Run Action to use it.",
                                )),
                                c,
                            );
                            true
                        }
                        Err(err) => {
                            w.push_notification(Notification::error(err.to_string()), c);
                            false
                        }
                    }
                })
        });
        focus.focus(w, c);
    }
}

#[cfg(test)]
mod tests {
    use dashtext_core::Scope;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn save_and_rename_in_place_without_sending(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Private source"]);
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let send = |cx: &mut TestAppContext, key: &str| {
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
        };
        for key in [
            "secondary-j",
            ">Rewrite",
            "secondary-shift-s",
            ">My action",
            "enter",
        ] {
            send(cx, key);
        }
        let files = || discover(&dir.path().join("actions"), |_| {}).expect("files");
        let first = files();
        assert_eq!(first.len(), 1);
        let original = first[0].action.as_ref().expect("AI action");
        assert_eq!(original.instruction(), Some("Rewrite"));
        assert_eq!(original.name, "My action");
        for key in [
            "secondary-a",
            ">Reword",
            "f2",
            "secondary-a",
            ">My new name",
            "enter",
            "escape",
        ] {
            send(cx, key);
        }
        let updated = files();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].path, first[0].path);
        let action = updated[0].action.as_ref().expect("updated");
        assert_eq!(action.name, "My new name");
        assert_eq!(action.instruction(), Some("Reword"));
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Private source"]);
        cx.update(|c| assert!(Library::global(c).read(c).setting(SETTING).is_none()));
    }
}
