//! Resolve the entire action and collect input before any side effects.
use std::rc::Rc;

use gpui_kit::InteractiveElement as _;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::v_flex;

use super::*;
use crate::drafts::tools;
use crate::library::Library;
use crate::picker;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LaunchMode {
    Run,
    Preview,
    Retry,
}

#[derive(Clone)]
struct Launch {
    script: Script,
    snapshot: Snapshot,
    owner: WeakEntity<DraftsWindow>,
    mode: LaunchMode,
}

pub(super) fn prepare(
    mut script: Script,
    snapshot: Snapshot,
    owner: WeakEntity<DraftsWindow>,
    mode: LaunchMode,
    window: &mut Window,
    cx: &mut App,
) {
    // Run, Preview, Retry and assigned keys all require the same explicit Generate.
    if script.is_ai() {
        window.defer(cx, move |w, c| {
            assist::open_script(script, snapshot, owner, w, c);
        });
        return;
    }
    if let Some(action) = script.action.take() {
        match script
            .path
            .parent()
            .context("no actions directory")
            .and_then(|dir| action.resolve(dir))
        {
            Ok(action) => script.action = Some(action),
            Err(error) => {
                window.push_notification(
                    Notification::error(format!("Cannot prepare action ({error:#})")),
                    cx,
                );
                return;
            }
        }
    }
    let launch = Launch {
        script,
        snapshot,
        owner,
        mode,
    };
    window.defer(cx, move |window, cx| {
        if let Err(error) = launch.prompt(window, cx) {
            window.push_notification(
                Notification::error(format!("Cannot prepare action ({error:#})")),
                cx,
            );
        }
    });
}

impl Launch {
    fn prompt(self, window: &mut Window, cx: &mut App) -> anyhow::Result<()> {
        let mut fields = Vec::new();
        if let Some(action) = &self.script.action {
            for prompt in &action.prompts {
                let default = self.snapshot.render(&prompt.default, "")?;
                let input = tools::field(&default, "Required", window, cx);
                fields.push((prompt.key.clone(), prompt.label.clone(), input));
            }
        }
        let Some((_, _, field)) = fields.first() else {
            self.destination(window, cx);
            return Ok(());
        };
        let focus = field.focus_handle(cx);
        let fields = Rc::new(fields);
        let launch = Rc::new(self);
        window.open_dialog(cx, move |dialog, _, _| {
            let inputs = v_flex()
                .id("action-prompts")
                .gap_3()
                .max_h_80()
                .overflow_y_scroll()
                .children(fields.iter().map(|(_, label, input)| {
                    v_flex()
                        .gap_1()
                        .child(label.clone())
                        .child(Input::new(input))
                }));
            let fields = Rc::clone(&fields);
            let launch = Rc::clone(&launch);
            dialog
                .title(launch.script.name.clone())
                .child(inputs)
                .footer(tools::buttons("Continue"))
                .on_ok(move |_, window, cx| {
                    let mut prepared = (*launch).clone();
                    for (key, _, input) in fields.iter() {
                        let value = input.read(cx).value();
                        if value.trim().is_empty() {
                            input.focus_handle(cx).focus(window, cx);
                            window.push_notification(
                                Notification::info("Fill in all fields before continuing."),
                                cx,
                            );
                            return false;
                        }
                        prepared
                            .snapshot
                            .answers
                            .insert(key.clone(), value.to_string());
                    }
                    if prepared.mode == LaunchMode::Run {
                        prepared.mode = LaunchMode::Preview;
                    }
                    window.defer(cx, move |window, cx| prepared.destination(window, cx));
                    true
                })
        });
        focus.focus(window, cx);
        Ok(())
    }

    fn destination(self, window: &mut Window, cx: &mut App) {
        let Some(prepend) = self
            .script
            .action
            .as_ref()
            .and_then(automation::Action::destination)
        else {
            self.finish(window, cx);
            return;
        };
        let library = Library::global(cx);
        let Ok((notes, pins)) = picker::recent(library.read(cx)) else {
            window.push_notification(Notification::error("Couldn’t load drafts."), cx);
            return;
        };
        let entries = notes
            .iter()
            .filter(|d| d.id() != self.snapshot.draft.id())
            .map(|d| picker::Entry::new(d, if pins.contains(&d.id()) { "★  " } else { "" }))
            .collect();
        picker::choose(
            if prepend {
                "Prepend to…"
            } else {
                "Append to…"
            },
            entries,
            window,
            cx,
            move |id, window, cx| {
                let Ok(Some(draft)) = library.read(cx).draft(id) else {
                    window.push_notification(
                        Notification::error("Destination draft is no longer available."),
                        cx,
                    );
                    return;
                };
                let mut launch = self.clone();
                launch.snapshot.target = Some((id, draft.title().chars().take(80).collect()));
                launch.finish(window, cx);
            },
        );
    }

    fn finish(self, window: &mut Window, cx: &mut App) {
        let Self {
            script,
            snapshot,
            owner,
            mode,
        } = self;
        if mode == LaunchMode::Run {
            start(script, snapshot, owner, window, cx);
        } else {
            review::preview(
                script,
                snapshot,
                owner,
                mode == LaunchMode::Retry,
                window,
                cx,
            );
        }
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
    fn prompting_collects_literal_input_before_review(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Seed"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let action = automation::parse(
            br#"{
            "name":"Greeting","prompts":[{"key":"who","label":"Name"}],
            "steps":[{"type":"replace","text":"Hello [[prompt:who]]"}]
        }"#,
        )
        .expect("definition");
        let script = Script {
            name: action.name.clone(),
            path: dir.path().join("hello.action.json"),
            action: Some(action),
        };
        cx.update_window(window.into(), |_, window, cx| {
            drafts.update(cx, |this, cx| {
                let snapshot = snapshot(this, window, cx).expect("source");
                prepare(
                    script,
                    snapshot,
                    cx.weak_entity(),
                    LaunchMode::Run,
                    window,
                    cx,
                );
            });
        })
        .expect("window");
        cx.run_until_parked();
        for key in ["enter", "text", "enter", "enter"] {
            cx.update_window(window.into(), |_, window, cx| {
                assert!(window.has_active_dialog(cx), "missing dialog before {key}");
                if key == "text" {
                    window.input("[[draft]]", cx);
                } else {
                    window.press(key, cx);
                }
            })
            .expect("window");
            cx.run_until_parked();
        }
        for _ in 0..100 {
            cx.run_until_parked();
            if test_support::contents(cx, Scope::All) == ["Hello [[draft]]"] {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(test_support::contents(cx, Scope::All), ["Hello [[draft]]"]);
    }
}
