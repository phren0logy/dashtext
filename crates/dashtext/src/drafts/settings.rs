//! Group related preferences so the dialog stays usable in laptop tiles.
use super::*;
use crate::preferences::Preferences;

#[cfg(target_os = "linux")]
#[path = "shortcuts.rs"]
mod shortcuts;

#[derive(Clone)]
struct Controls {
    appearance: Choice,
    font: Choice,
    typeface: Choice,
    spacing: Choice,
    width: Choice,
    motion: Choice,
    resident: Choice,
    backups: Choice,
    omatags: Choice,
    minutes: Entity<InputState>,
}

impl Controls {
    fn new(window: &mut Window, cx: &mut App) -> Self {
        let p = Preferences::current(cx);
        Self {
            appearance: choice(vec!["System", "Light", "Dark"], p.appearance, window, cx),
            font: choice(
                vec!["Default", "Small", "Large", "Extra large"],
                p.font,
                window,
                cx,
            ),
            typeface: choice(vec!["Monospace", "System", "Serif"], p.typeface, window, cx),
            spacing: choice(
                vec![
                    "Default (1.5)",
                    "Compact (1.25)",
                    "Relaxed (1.75)",
                    "Double (2)",
                ],
                p.spacing,
                window,
                cx,
            ),
            width: choice(
                vec!["72 columns", "60 columns", "90 columns", "Full width"],
                p.writing_width,
                window,
                cx,
            ),
            motion: choice(
                vec!["Follow system", "Reduce motion"],
                usize::from(p.reduce_motion),
                window,
                cx,
            ),
            resident: choice(
                vec!["Quit on close", "Stay ready"],
                usize::from(p.resident),
                window,
                cx,
            ),
            omatags: choice(
                vec!["Dashtext only", "Omatags suggestions"],
                p.tag_source,
                window,
                cx,
            ),
            backups: choice(
                vec!["Daily backups", "Manual only"],
                usize::from(p.disable_backups),
                window,
                cx,
            ),
            minutes: field(&p.away_minutes.to_string(), "Minutes", window, cx),
        }
    }

    fn save(&self, window: &mut Window, cx: &mut App) -> bool {
        let Ok(away_minutes) = self.minutes.read(cx).value().trim().parse::<u32>() else {
            window.push_notification(Notification::error("Enter a whole number of minutes."), cx);
            return false;
        };
        let prefs = Preferences {
            appearance: selected(&self.appearance, cx),
            font: selected(&self.font, cx),
            typeface: selected(&self.typeface, cx),
            spacing: selected(&self.spacing, cx),
            writing_width: selected(&self.width, cx),
            reduce_motion: selected(&self.motion, cx) == 1,
            resident: selected(&self.resident, cx) == 1,
            tag_source: selected(&self.omatags, cx),
            disable_backups: selected(&self.backups, cx) == 1,
            away_minutes,
        };
        if let Err(e) = prefs.save(cx) {
            report(window, cx, "Couldn’t save preferences.", &e);
            return false;
        }
        crate::theme::sync_system_appearance(window, cx);
        true
    }
}

fn pair(a: (&'static str, &Choice), b: (&'static str, &Choice)) -> impl IntoElement {
    h_flex().gap_3().children([a, b].map(|(name, value)| {
        v_flex()
            .min_w_0()
            .flex_1()
            .gap_1()
            .child(div().text_sm().child(name))
            .child(Select::new(value))
    }))
}

impl DraftsWindow {
    pub(in crate::drafts) fn settings(window: &mut Window, cx: &mut Context<Self>) {
        let controls = Controls::new(window, cx);
        let status = crate::snapshots::status(cx);
        window.open_dialog(cx, move |dialog, _, cx| {
            let values = controls.clone();
            let buttons_row = h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("clients")
                        .small()
                        .label("Capture API…")
                        .on_click(|_, w, c| crate::drafts::clients::manage(w, c)),
                )
                .child(
                    Button::new("recover")
                        .small()
                        .label("Recover drafts…")
                        .on_click(|_, w, c| crate::drafts::recovery::choose(w, c)),
                );
            #[cfg(target_os = "linux")]
            let buttons_row = buttons_row.when(
                std::env::var_os("OMARCHY_PATH").is_some()
                    || std::path::Path::new("/usr/share/omarchy").is_dir(),
                |row| {
                    row.child(
                        Button::new("shortcuts")
                            .small()
                            .label("Shortcuts…")
                            .on_click(|_, w, c| shortcuts::open(w, c)),
                    )
                },
            );
            dialog
                .title("Settings")
                .child(
                    v_flex()
                        .gap_3()
                        .child(pair(
                            ("Appearance", &controls.appearance),
                            ("Motion", &controls.motion),
                        ))
                        .child(pair(
                            ("Typeface", &controls.typeface),
                            ("Text size", &controls.font),
                        ))
                        .child(pair(
                            ("Line spacing", &controls.spacing),
                            ("Focus mode width", &controls.width),
                        ))
                        .when(cfg!(target_os = "macos"), |row| {
                            row.child(Select::new(&controls.backups))
                        })
                        .when(!cfg!(target_os = "macos"), |row| {
                            row.child(pair(
                                ("Last window", &controls.resident),
                                ("Local backups", &controls.backups),
                            ))
                        })
                        .child(
                            h_flex()
                                .gap_2()
                                .text_sm()
                                .child(
                                    div()
                                        .flex_1()
                                        .child("New draft after minutes away (0 disables)"),
                                )
                                .child(div().w_20().child(Input::new(&controls.minutes)))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1()
                                        .child("Capture tags")
                                        .child(Select::new(&controls.omatags)),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(status.clone()),
                        )
                        .child(buttons_row),
                )
                .footer(buttons("Save"))
                .on_ok(move |_, w, c| values.save(w, c))
        });
    }
}
