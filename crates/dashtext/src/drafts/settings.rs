//! Group related preferences so the dialog stays usable in laptop tiles.
use super::*;
use crate::i18n::tr;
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
    checking: Choice,
    motion: Choice,
    resident: Choice,
    #[cfg(windows)]
    capture_shortcut: Choice,
    backups: Choice,
    heddly: Choice,
    suggestions: Choice,
    minutes: Entity<InputState>,
}

impl Controls {
    fn new(window: &mut Window, cx: &mut App) -> Self {
        let p = Preferences::current(cx);
        Self {
            appearance: choice(
                vec![tr("System"), tr("Light"), tr("Dark")],
                p.appearance,
                window,
                cx,
            ),
            font: choice(
                vec![tr("Default"), tr("Small"), tr("Large"), tr("Extra large")],
                p.font,
                window,
                cx,
            ),
            typeface: choice(
                vec![tr("Monospace"), tr("System"), tr("Serif")],
                p.typeface,
                window,
                cx,
            ),
            spacing: choice(
                vec![
                    tr("Default (1.5)"),
                    tr("Compact (1.25)"),
                    tr("Relaxed (1.75)"),
                    tr("Double (2)"),
                ],
                p.spacing,
                window,
                cx,
            ),
            checking: choice(
                vec![tr("On demand"), tr("Always")],
                usize::from(p.writing_checks == crate::preferences::WritingChecks::Always),
                window,
                cx,
            ),
            width: choice(
                vec![
                    tr("72 columns"),
                    tr("60 columns"),
                    tr("90 columns"),
                    tr("Full width"),
                ],
                p.writing_width,
                window,
                cx,
            ),
            motion: choice(
                vec![tr("Follow system"), tr("Reduce motion")],
                usize::from(p.reduce_motion),
                window,
                cx,
            ),
            #[cfg(windows)]
            capture_shortcut: choice(
                crate::windows_shell::choices(),
                p.capture_shortcut,
                window,
                cx,
            ),
            resident: choice(
                vec![tr("Quit on close"), tr("Stay ready")],
                usize::from(p.resident),
                window,
                cx,
            ),
            suggestions: choice(
                vec![tr("Share with Heddly"), tr("Off")],
                usize::from(p.draft_suggestions == crate::preferences::DraftSuggestions::Off),
                window,
                cx,
            ),
            heddly: choice(
                vec![tr("Dashtext only"), tr("Heddly suggestions")],
                p.tag_source,
                window,
                cx,
            ),
            backups: choice(
                vec![tr("Daily backups"), tr("Manual only")],
                usize::from(p.disable_backups),
                window,
                cx,
            ),
            minutes: field(&p.away_minutes.to_string(), tr("Minutes"), window, cx),
        }
    }

    fn desktop_options(&self) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        {
            Select::new(&self.backups)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let row = pair(
                (tr("Last window"), &self.resident),
                (tr("Local backups"), &self.backups),
            );
            #[cfg(windows)]
            {
                v_flex().gap_3().child(row).child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .child(div().flex_1().child(tr("Global Quick Capture")))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(Select::new(&self.capture_shortcut)),
                        ),
                )
            }
            #[cfg(not(windows))]
            {
                row
            }
        }
    }

    fn save(&self, window: &mut Window, cx: &mut App) -> bool {
        let Ok(away_minutes) = self.minutes.read(cx).value().trim().parse::<u32>() else {
            window.push_notification(
                Notification::error(tr("Enter a whole number of minutes.")),
                cx,
            );
            return false;
        };
        let prefs = Preferences {
            appearance: selected(&self.appearance, cx),
            font: selected(&self.font, cx),
            typeface: selected(&self.typeface, cx),
            spacing: selected(&self.spacing, cx),
            writing_checks: if selected(&self.checking, cx) == 1 {
                crate::preferences::WritingChecks::Always
            } else {
                crate::preferences::WritingChecks::OnDemand
            },
            writing_width: selected(&self.width, cx),
            reduce_motion: selected(&self.motion, cx) == 1,
            #[cfg(windows)]
            capture_shortcut: selected(&self.capture_shortcut, cx),
            resident: selected(&self.resident, cx) == 1,
            draft_suggestions: if selected(&self.suggestions, cx) == 0 {
                crate::preferences::DraftSuggestions::Heddly
            } else {
                crate::preferences::DraftSuggestions::Off
            },
            tag_source: selected(&self.heddly, cx),
            disable_backups: selected(&self.backups, cx) == 1,
            away_minutes,
        };
        #[cfg(windows)]
        if let Err(message) = crate::windows_shell::configure(prefs, cx) {
            window.push_notification(Notification::error(message), cx);
            return false;
        }
        if let Err(e) = prefs.save(cx) {
            #[cfg(windows)]
            if let Err(message) = crate::windows_shell::configure(Preferences::current(cx), cx) {
                window.push_notification(Notification::error(message), cx);
            }
            report(window, cx, tr("Couldn’t save preferences."), &e);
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
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let values = controls.clone();
            let buttons_row = h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("clients")
                        .small()
                        .label(tr("Capture API…"))
                        .on_click(|_, w, c| crate::drafts::clients::manage(w, c)),
                )
                .child(
                    Button::new("recover")
                        .small()
                        .label(tr("Recover drafts…"))
                        .on_click(|_, w, c| crate::drafts::recovery::choose(w, c)),
                );
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            let buttons_row = buttons_row.when(crate::sync::available(), |row| {
                row.child(crate::drafts::sync::button(owner.clone()))
            });
            #[cfg(target_os = "linux")]
            let buttons_row = buttons_row.child(shortcuts::button());
            dialog
                .title(tr("Settings"))
                .child(
                    v_flex()
                        .gap_3()
                        .child(pair(
                            (tr("Appearance"), &controls.appearance),
                            (tr("Motion"), &controls.motion),
                        ))
                        .child(pair(
                            (tr("Typeface"), &controls.typeface),
                            (tr("Text size"), &controls.font),
                        ))
                        .child(pair(
                            (tr("Line spacing"), &controls.spacing),
                            (tr("Focus mode width"), &controls.width),
                        ))
                        .child(
                            h_flex()
                                .gap_2()
                                .text_sm()
                                .child(div().flex_1().child(tr("Spelling and grammar (English)")))
                                .child(div().flex_1().child(Select::new(&controls.checking))),
                        )
                        .child(controls.desktop_options())
                        .child(
                            h_flex()
                                .gap_2()
                                .text_sm()
                                .child(
                                    div()
                                        .flex_1()
                                        .child(tr("New draft after minutes away (0 disables)")),
                                )
                                .child(div().w_20().child(Input::new(&controls.minutes))),
                        )
                        .child(pair(
                            (tr("Capture tags"), &controls.heddly),
                            (tr("Draft suggestions"), &controls.suggestions),
                        ))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(
                                    "Heddly controls whether a server may receive draft excerpts.",
                                )),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(status.clone()),
                        )
                        .child(buttons_row),
                )
                .footer(buttons(tr("Save")))
                .on_ok(move |_, w, c| values.save(w, c))
        });
    }
}
