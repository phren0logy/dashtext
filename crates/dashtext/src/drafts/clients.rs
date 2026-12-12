//! The desktop manages write-only clients. The listener is a separate opt-in process.
use gpui_kit::App;
use gpui_kit::ClipboardItem;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::input::Input;

use super::tools::buttons;
use super::tools::field;
use super::*;

pub(super) fn manage(window: &mut Window, cx: &mut App) {
    let library = Library::global(cx);
    let clients = match library.read(cx).capture_clients() {
        Ok(clients) => clients,
        Err(err) => {
            report(window, cx, "Couldn’t load capture clients.", &err);
            return;
        }
    };
    let label = field("", "Client name, e.g. Reader", window, cx);
    let focus = label.focus_handle(cx);
    window.open_dialog(cx, move |dialog, _, cx| {
        let label = label.clone();
        let library = library.clone();
        let muted = cx.theme().muted_foreground;
        let rows = clients.iter().map(|client| {
            let id = client.id;
            let title = client.label.clone();
            let last = client
                .last_seen
                .and_then(|t| chrono::DateTime::from_timestamp_millis(t.as_millis()))
                .map_or_else(
                    || "No activity".to_owned(),
                    |t| {
                        t.with_timezone(&chrono::Local)
                            .format("%b %-d, %H:%M")
                            .to_string()
                    },
                );
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(client.label.clone()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("{} captures · {last}", client.captures)),
                        ),
                )
                .child(
                    Button::new(SharedString::from(format!("revoke-{id}")))
                        .small()
                        .label("Revoke")
                        .on_click(move |_, window, cx| revoke(id, title.clone(), window, cx)),
                )
        });
        dialog
            .title("Capture API")
            .child("Write-only access to Inbox. Start with dashtext api serve.")
            .child(
                v_flex()
                    .id("capture-clients")
                    .gap_2()
                    .max_h_48()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(Input::new(&label))
            .footer(buttons("Create Token"))
            .on_ok(move |_, window, cx| {
                match library.read(cx).create_token(&label.read(cx).value()) {
                    Ok(token) => {
                        window.close_dialog(cx);
                        window.defer(cx, move |window, cx| {
                            reveal(token, window, cx);
                        });
                    }
                    Err(err) => window.push_notification(
                        Notification::error(format!("Couldn’t create token ({err})")),
                        cx,
                    ),
                }
                false
            })
    });
    focus.focus(window, cx);
}

fn reveal(token: String, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, _| {
        let token = token.clone();
        dialog
            .title("Capture Token")
            .child("Save this token now. Clipboard managers can retain copies.")
            .child(div().text_sm().child(token.clone()))
            .child(
                Button::new("copy-token")
                    .label("Copy Token")
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(token.clone()));
                        window.push_notification(Notification::success("Token copied"), cx);
                        window.close_dialog(cx);
                    }),
            )
    });
}

fn revoke(id: i64, label: String, window: &mut Window, cx: &mut App) {
    window.open_alert_dialog(cx, move |dialog, _, _| {
        dialog
            .title(format!("Revoke {label}?"))
            .description(
                "The token stops working immediately. Existing drafts stay in your library.",
            )
            .show_cancel(true)
            .ok_text("Revoke")
            .on_ok(move |_, window, cx| {
                if let Err(err) = Library::global(cx).read(cx).revoke_client(id) {
                    report(window, cx, "Couldn’t revoke the token.", &err);
                    return false;
                }
                window.defer(cx, |window, cx| {
                    window.close_dialog(cx);
                    window.push_notification(Notification::success("Token revoked"), cx);
                });
                true
            })
    });
}
