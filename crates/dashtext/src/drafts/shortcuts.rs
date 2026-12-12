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

pub(super) fn open(window: &mut Window, cx: &mut App) {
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
    window.open_dialog(cx, move |dialog, _, _| {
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
