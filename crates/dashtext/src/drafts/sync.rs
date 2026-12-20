//! A local snapshot of the sync worker. Never contact a peer from a dialog.
use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::WeakEntity;
use gpui_kit::component::dialog::Confirm;

use super::*;
use crate::sync;

#[derive(Clone)]
struct Panel {
    owner: WeakEntity<DraftsWindow>,
    status: Entity<sync::Status>,
}

// Enter dispatches Dialog::Confirm before the button can receive its
// keyboard click. Route it to the focused control, just like Space.
fn control(
    id: impl Into<SharedString>,
    label: &'static str,
    activate: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> Div {
    let click = activate.clone();
    div()
        .on_action(move |_: &Confirm, w, c| activate(w, c))
        .child(
            Button::new(id.into())
                .small()
                .label(label)
                .on_click(move |_, w, c| click(w, c)),
        )
}

pub(super) fn button(owner: WeakEntity<DraftsWindow>) -> Div {
    control(
        "draft-sync",
        tr("Draft sync…"),
        move |w, c| match sync::status() {
            Ok(status) => Panel {
                owner: owner.clone(),
                status: c.new(|_| status),
            }
            .open(w, c),
            Err(e) => report(w, c, tr("Couldn’t load sync status."), &e),
        },
    )
}

pub(super) fn review_action(
    notice: Notification,
    owner: WeakEntity<DraftsWindow>,
    id: DraftId,
) -> Notification {
    notice.action(move |_, _, _| {
        let owner = owner.clone();
        Button::new("review-blocked-move")
            .small()
            .label(tr("Review"))
            .on_click(move |_, w, c| {
                let status = match sync::status() {
                    Ok(status) => status,
                    Err(e) => return report(w, c, tr("Couldn’t load sync status."), &e),
                };
                let version = status
                    .conflicts
                    .iter()
                    .find(|item| item.id == id)
                    .map(|item| item.version.clone());
                let panel = Panel {
                    owner: owner.clone(),
                    status: c.new(|_| status),
                };
                if let Some(version) = version {
                    panel.review(id, &version, w, c);
                } else {
                    panel.open(w, c);
                }
            })
    })
}

impl Panel {
    fn open(self, window: &mut Window, cx: &mut App) {
        window.open_dialog(cx, move |dialog, _, cx| {
            let status = self.status.read(cx);
            let enabled = status.enabled;
            let toggle = self.clone();
            let refresh = self.clone();
            let can_toggle = !matches!(
                status.phase,
                sync::Phase::Policy | sync::Phase::StartupFailed
            );
            let controls = h_flex()
                .gap_2()
                .flex_wrap()
                .when(can_toggle, |buttons| {
                    buttons.child(control(
                        "toggle-sync",
                        if enabled {
                            tr("Turn sync off")
                        } else {
                            tr("Turn sync on")
                        },
                        move |w, c| toggle.refresh(sync::set_enabled(!enabled), w, c),
                    ))
                })
                .child(control("refresh-sync", tr("Refresh"), move |w, c| {
                    refresh.refresh(Ok(()), w, c);
                }));
            let rows = v_flex()
                .id("sync-rows")
                .gap_2()
                .max_h_64()
                .overflow_y_scroll()
                .children(status.conflicts.iter().map(|item| {
                    let panel = self.clone();
                    let id = item.id;
                    let version = item.version.clone();
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(item.title.clone()),
                        )
                        .child(control(
                            format!("review-{id}"),
                            tr("Review"),
                            move |w, c| panel.review(id, &version, w, c),
                        ))
                }))
                .children(
                    status
                        .devices
                        .iter()
                        .map(|device| self.device(device, enabled, cx)),
                );
            dialog
                .title(tr("Draft sync"))
                .children(status.message())
                .when(status.devices.is_empty() && status.last.is_some(), |dialog| {
                    dialog.child(div().text_sm().child(sync::last_sync(status.last)))
                })
                .child(controls)
                .child(rows)
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(tr(
                    "Excluding a device stops direct sync. Other devices may still share copies.",
                )))
        });
    }

    fn device(&self, device: &sync::Device, enabled: bool, cx: &App) -> impl IntoElement + use<> {
        let panel = self.clone();
        let peer = device.peer.clone();
        let excluded = peer.excluded;
        h_flex()
            .gap_2()
            .items_center()
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .child(peer.name.clone().unwrap_or_else(|| peer.id.clone())),
                    )
                    .when(enabled || excluded, |row| {
                        row.children(
                            device
                                .message()
                                .map(|message| div().text_sm().child(message)),
                        )
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(sync::last_sync(peer.last_sync)),
                    ),
            )
            .child(control(
                format!("sync-device-{}", peer.id),
                if excluded { tr("Allow") } else { tr("Exclude") },
                move |w, c| {
                    panel.refresh(sync::set_excluded(&peer, !excluded), w, c);
                },
            ))
    }

    fn refresh(&self, result: anyhow::Result<()>, w: &mut Window, c: &mut App) {
        if let Err(e) = result {
            report(w, c, tr("Couldn’t update sync."), &e);
        }
        match sync::status() {
            Ok(next) => self.status.update(c, |state, cx| {
                *state = next;
                cx.notify();
            }),
            Err(e) => report(w, c, tr("Couldn’t load sync status."), &e),
        }
    }

    fn review(&self, id: DraftId, version: &[u8], w: &mut Window, c: &mut App) {
        let Some(draft) = snapshot(&self.owner, id, w, c) else {
            return;
        };
        let preview = Rc::new(draft);
        let version = version.to_vec();
        let panel = self.clone();
        w.open_dialog(c, move |dialog, _, _| {
            let choices = [
                (Folder::Inbox, tr("Move to Inbox")),
                (Folder::Trash, tr("Keep in Trash")),
            ];
            let buttons = choices.map(|(folder, text)| {
                let preview = Rc::clone(&preview);
                let version = version.clone();
                let panel = panel.clone();
                let id = if folder == Folder::Inbox { "keep-draft" } else { "keep-trash" };
                control(id, text, move |w, c| panel.resolve(&preview, &version, folder, w, c))
            });
            dialog
                .title(tr("Review"))
                .child(tr(
                    "A draft was edited while another device moved it to Trash. Both choices keep the edited text.",
                ))
                .child(
                    div()
                        .id("review-text")
                        .text_sm()
                        .max_h_48()
                        .overflow_y_scroll()
                        .child(preview.content().to_owned()),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(control("cancel-review", tr("Cancel"), Window::close_dialog))
                        .children(buttons),
                )
        });
    }

    fn resolve(
        &self,
        preview: &Draft,
        version: &[u8],
        folder: Folder,
        w: &mut Window,
        c: &mut App,
    ) {
        let Some(now) = snapshot(&self.owner, preview.id(), w, c) else {
            return;
        };
        // A local edit may still be waiting for the worker to journal it.
        // The worker separately checks the reviewed Automerge version.
        if &now != preview {
            w.push_notification(
                Notification::warning(tr("This draft changed. Review it again.")),
                c,
            );
            w.close_dialog(c);
            self.refresh(Ok(()), w, c);
            return;
        }
        let result = sync::resolve(preview.id(), folder, version, c);
        w.close_dialog(c);
        self.refresh(result, w, c);
    }
}

fn snapshot(
    owner: &WeakEntity<DraftsWindow>,
    id: DraftId,
    w: &mut Window,
    c: &mut App,
) -> Option<Draft> {
    if !owner
        .update(c, |owner, c| owner.save_pending(c))
        .unwrap_or(false)
    {
        w.push_notification(
            Notification::error(tr("Save your edits before resolving this draft.")),
            c,
        );
        return None;
    }
    match Library::global(c).read(c).draft(id) {
        Ok(Some(draft)) => return Some(draft),
        Ok(None) => w.push_notification(
            Notification::warning(tr("This draft changed. Review it again.")),
            c,
        ),
        Err(e) => report(w, c, tr("Couldn’t load sync status."), &e),
    }
    None
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn review_blocks_on_save_failure_and_retries_pending_edit(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Original"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let db = rusqlite::Connection::open(dir.path().join("library.db")).expect("db");
        db.execute_batch("CREATE TRIGGER fail BEFORE UPDATE OF content ON drafts BEGIN SELECT RAISE(ABORT,'busy'); END;").expect("trigger");
        cx.update_window(window.into(), |_, w, c| {
            let draft = drafts.read(c).current_draft(c).expect("draft");
            let panel = Panel {
                owner: drafts.downgrade(),
                status: c.new(|_| sync::Status::default()),
            };
            w.input(" changed", c);
            panel.review(draft.id(), &[], w, c);
            assert!(!w.has_active_dialog(c));
            db.execute_batch("DROP TRIGGER fail").expect("retry");
            panel.review(draft.id(), &[], w, c);
            assert!(w.has_active_dialog(c));
        })
        .expect("open review");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| w.press("escape", c))
            .expect("cancel");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| assert!(!w.has_active_dialog(c)))
            .expect("closed");
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Original changed"]
        );
    }

    #[gpui_kit::test]
    fn review_opens_from_keyboard_and_escape_returns_to_sync(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["Original"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update_window(window.into(), |_, w, c| {
            let draft = drafts.read(c).current_draft(c).expect("draft");
            let conflict = sync::Conflict {
                id: draft.id(),
                title: draft.title().to_owned(),
                version: vec![1; 32],
            };
            Panel {
                owner: drafts.downgrade(),
                status: c.new(|_| sync::Status {
                    enabled: true,
                    conflicts: vec![conflict],
                    ..sync::Status::default()
                }),
            }
            .open(w, c);
        })
        .expect("open sync");
        cx.run_until_parked();
        for key in ["tab", "tab", "tab", "enter", "escape"] {
            cx.update_window(window.into(), |_, w, c| {
                w.render_frame(c);
                w.press(key, c);
            })
            .expect("sync key");
            cx.run_until_parked();
        }
        cx.update_window(window.into(), |_, w, c| {
            assert!(
                w.has_active_dialog(c),
                "sync remains after canceling review"
            );
            w.press("escape", c);
        })
        .expect("dismiss sync");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| assert!(!w.has_active_dialog(c)))
            .expect("closed");
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Original"]);
    }
}
