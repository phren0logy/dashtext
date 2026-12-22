//! Use the same conflict checks and managed configuration as the CLI.
use std::collections::BTreeMap;
use std::process::Command;

use super::*;

const KEYS: [(&str, &str); 6] = [
    ("capture", "Quick Capture"),
    ("scratchpad", "Scratchpad"),
    ("inbox", "Inbox"),
    ("search", "Search"),
    ("clipboard", "Save clipboard"),
    ("selection", "Save selection"),
];

fn run(settings: Option<&str>) -> anyhow::Result<Vec<u8>> {
    let mut command = Command::new(std::env::current_exe()?);
    command.args(["omarchy", "shortcuts"]);
    if let Some(json) = settings {
        command.args(["--set", json]);
    }
    let output = command.output()?;
    anyhow::ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output.stdout)
}

pub(super) fn button() -> Div {
    // Confirm normally saves Settings. Enter on this button opens its subdialog.
    div().on_action(|_: &Confirm, w, c| open(w, c)).child(
        Button::new("shortcuts")
            .small()
            .label(tr("Shortcuts…"))
            .on_click(|_, w, c| open(w, c)),
    )
}

fn desktop(window: &mut Window, cx: &mut App) {
    let status =
        match crate::paths::Paths::resolve().and_then(|p| Ok(crate::shortcuts::active(&p)?)) {
            Ok(true) => {
                tr("The desktop shortcut listener is running. See its terminal for assigned keys.")
            }
            Ok(false) => tr("The desktop shortcut listener is off."),
            Err(_) => tr("Couldn’t check the desktop shortcut listener."),
        };
    let command = if std::env::var_os("FLATPAK_ID").is_some() {
        format!("flatpak run {}", crate::app::APP_ID)
    } else {
        "dashtext".to_owned()
    };
    window.show_dialog(cx, move |dialog, _, _| {
        dialog.title(tr("Shortcuts…"))
            .child(status)
            .child(tr("To request Quick Capture and Inbox shortcuts from your desktop, keep this command running."))
            .child(format!("{command} shortcuts"))
            .child(tr("You can also bind these commands in your desktop’s keyboard settings."))
            .child(format!("{command} capture"))
            .child(format!("{command} inbox"))
            .child(Button::new("done").label(tr("Done")).on_click(|_,w,c| w.close_dialog(c)))
            .on_ok(|_,_,_| true)
    });
}

fn open(window: &mut Window, cx: &mut App) {
    if std::env::var_os("FLATPAK_ID").is_some()
        || (std::env::var_os("OMARCHY_PATH").is_none()
            && !std::path::Path::new("/usr/share/omarchy").is_dir())
    {
        desktop(window, cx);
        return;
    }

    window
        .spawn(cx, async move |cx| {
            let result = cx
                .background_spawn(async {
                    let data = run(None)?;
                    Ok::<_, anyhow::Error>(serde_json::from_slice::<BTreeMap<String, String>>(
                        &data,
                    )?)
                })
                .await;
            _ = cx.update(|w, c| match result {
                Ok(map) => edit(&map, &map, w, c),
                Err(e) => w.push_notification(
                    Notification::error(format!("Cannot read Omarchy shortcuts. {e}")),
                    c,
                ),
            });
        })
        .detach();
}

fn edit(
    original: &BTreeMap<String, String>,
    map: &BTreeMap<String, String>,
    window: &mut Window,
    cx: &mut App,
) {
    let original = original.clone();
    let fields = KEYS.map(|(key, label)| {
        (
            key,
            label,
            field(
                map.get(key).map_or("", String::as_str),
                "Disabled",
                window,
                cx,
            ),
        )
    });
    let instructions = "Enter a combination such as SUPER + D. Leave a field blank to disable it. For Scratchpad, SUPER + SHIFT + W replaces the stock Omawrite binding.";
    window.show_dialog(cx, move |dialog, _, _| {
        let rows = fields.iter().map(|(_, label, value)| {
            h_flex()
                .gap_2()
                .child(div().text_sm().w_32().child(*label))
                .child(div().flex_1().min_w_0().child(Input::new(value)))
        });
        let values = fields.clone();
        let original = original.clone();
        dialog
            .title("Omarchy shortcuts")
            .child(instructions)
            .child(v_flex().gap_2().children(rows))
            .footer(buttons("Apply"))
            .on_ok(move |_, w, c| {
                let map: BTreeMap<_, _> = values
                    .iter()
                    .map(|(key, _, input)| {
                        let value = input.read(c).value().trim().to_owned();
                        ((*key).to_owned(), value)
                    })
                    .collect();
                // An unavailable default is shown as blank. Editing another key
                // must not disable that default permanently.
                let edits: BTreeMap<_, _> = map
                    .iter()
                    .filter(|(key, value)| original.get(*key) != Some(*value))
                    .collect();
                if edits.is_empty() {
                    return true;
                }
                let json = serde_json::json!(edits).to_string();
                let original = original.clone();
                w.spawn(c, async move |cx| {
                    let result = cx.background_spawn(async move { run(Some(&json)) }).await;
                    _ = cx.update(|w, c| match result {
                        Ok(_) => w.push_notification(
                            Notification::success("Updated Omarchy shortcuts."),
                            c,
                        ),
                        Err(e) => {
                            edit(&original, &map, w, c);
                            w.push_notification(
                                Notification::error(format!("Couldn’t apply shortcuts. {e}")),
                                c,
                            );
                        }
                    });
                })
                .detach();
                true
            })
    });
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn desktop_help_dismisses_without_accepting_settings(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["Original"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        for key in ["enter", "escape"] {
            cx.update_window(window.into(), |_, w, c| {
                drafts.update(c, |_, c| DraftsWindow::settings(w, c));
            })
            .expect("open settings");
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                w.render_frame(c);
                desktop(w, c);
            })
            .expect("open desktop shortcut help");
            cx.run_until_parked();
            for dismissal in [key, "escape"] {
                cx.update_window(window.into(), |_, w, c| {
                    w.render_frame(c);
                    assert!(w.has_active_dialog(c));
                    w.press(dismissal, c);
                })
                .expect("dismiss one dialog");
                // Confirm restores focus to Settings after the close animation.
                cx.run_until_parked();
                cx.executor()
                    .advance_clock(std::time::Duration::from_secs(1));
                cx.run_until_parked();
            }
            cx.update_window(window.into(), |_, w, c| {
                assert!(!w.has_active_dialog(c), "help did not close via {key}");
            })
            .expect("closed");
        }
    }
}
