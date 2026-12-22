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
            .on_click(move |_, w, c| review_blocked(owner.clone(), id, w, c))
    })
}

// The worker can still be showing the previous sync round when a move
// fails. Read the local conflict that blocked this specific draft.
fn review_blocked(owner: WeakEntity<DraftsWindow>, id: DraftId, w: &mut Window, c: &mut App) {
    let version = match sync::review_version(Library::global(c).read(c).sync_reader(), id) {
        Ok(Some(version)) => version,
        Ok(None) => {
            w.push_notification(
                Notification::warning(tr("This draft changed. Review it again.")),
                c,
            );
            return;
        }
        Err(e) => return report(w, c, tr("Couldn’t load sync status."), &e),
    };
    Panel {
        owner,
        status: c.new(|_| sync::Status::default()),
    }
    .review(id, &version, w, c);
}

pub(super) fn reviews(
    owner: WeakEntity<DraftsWindow>,
    selected: Option<DraftId>,
    w: &mut Window,
    c: &mut App,
) {
    match sync::review_status(Library::global(c).read(c).sync_reader()) {
        Ok(mut status) => {
            status
                .conflicts
                .sort_by_key(|item| Some(item.id) != selected);
            Panel {
                owner,
                status: c.new(|_| status),
            }
            .open_reviews(w, c);
        }
        Err(error) => report(w, c, tr("Couldn’t load sync status."), &error),
    }
}

impl Panel {
    fn open_reviews(self, w: &mut Window, c: &mut App) {
        w.show_dialog(c, move |dialog, _, cx| {
            let status = self.status.read(cx);
            dialog
                .title(tr("Review"))
                .when(!status.conflicts.is_empty(), |d| {
                    d.child(tr("Draft sync")).child(self.conflict_rows(status))
                })
                .child(control(
                    "review-collections",
                    tr("Review collections…"),
                    |w, c| {
                        w.close_dialog(c);
                        send::browse(true, w, c);
                    },
                ))
        });
    }

    fn conflict_rows(&self, status: &sync::Status) -> gpui_kit::Stateful<Div> {
        v_flex()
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
                            .child(if item.title.is_empty() {
                                tr("Empty draft").to_owned()
                            } else {
                                item.title.clone()
                            }),
                    )
                    .child(control(
                        format!("review-{id}"),
                        tr("Review"),
                        move |w, c| panel.review(id, &version, w, c),
                    ))
            }))
    }

    fn open(self, window: &mut Window, cx: &mut App) {
        window.show_dialog(cx, move |dialog, _, cx| {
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
            let rows = self.conflict_rows(status).children(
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
        w.show_dialog(c, move |dialog, _, _| {
            let choices = [
                (Folder::Inbox, tr("Keep in Inbox")),
                (Folder::Trash, tr("Move to Trash")),
            ];
            let buttons = choices.map(|(folder, text)| {
                let preview = Rc::clone(&preview);
                let version = version.clone();
                let panel = panel.clone();
                let id = if folder == Folder::Inbox { "keep-draft" } else { "keep-trash" };
                control(id, text, move |w, c| panel.resolve(&preview, &version, folder, w, c))
            });
            let copy = Rc::clone(&preview);
            dialog
                .title(tr("Review"))
                .child(tr(
                    "Another device moved this draft to Trash while it was being edited. The edited draft is in your Inbox until you decide.",
                ))
                .child(
                    div()
                        .id("review-text")
                        .text_sm()
                        .max_h_48()
                        .overflow_y_scroll()
                        .child(if preview.content().trim().is_empty() {
                            tr("Empty draft").to_owned()
                        } else {
                            preview.content().to_owned()
                        }),
                )
                .child(div().text_xs().child(tr("Drafts in the trash are deleted after 30 days.")))
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(control("cancel-review", tr("Review later"), Window::close_dialog))
                        .when(!preview.content().trim().is_empty(), |row| {
                            row.child(control("copy-review", tr("Copy"), move |w, c| {
                                navigation::copy_text(copy.content(), w, c);
                            }))
                        })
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
        let current =
            match sync::review_version(Library::global(c).read(c).sync_reader(), preview.id()) {
                Ok(current) => current,
                Err(e) => return report(w, c, tr("Couldn’t load sync status."), &e),
            };
        if &now != preview || current.as_deref() != Some(version) {
            w.push_notification(
                Notification::warning(tr("This draft changed. Review it again.")),
                c,
            );
            w.close_dialog(c);
        } else {
            let result = sync::resolve(preview.id(), folder, version, c);
            w.close_dialog(c);
            if let Err(e) = result {
                report(w, c, tr("Couldn’t update sync."), &e);
            }
        }
        // Refresh the underlying queue without reverting to cached worker data.
        match sync::review_status(Library::global(c).read(c).sync_reader()) {
            Ok(next) => self.status.update(c, |state, cx| {
                state.conflicts = next.conflicts;
                cx.notify();
            }),
            Err(e) => report(w, c, tr("Couldn’t load sync status."), &e),
        }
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

    fn pending_conflict(path: &std::path::Path) -> dashtext_core::Store {
        let store = dashtext_core::Store::open(path).expect("store");
        store.sync_init().expect("sync");
        let db = rusqlite::Connection::open(path).expect("fixture");
        db.execute(
            "INSERT INTO draft_sync (draft_id,content,tags,flagged,folder,document,conflict)
            SELECT id,content,'[]',flagged,folder,X'01',1 FROM drafts",
            [],
        )
        .expect("conflict");
        store
    }

    #[gpui_kit::test]
    fn blocked_move_reviews_local_edit_and_copies_without_resolving(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Edited offline"]);
        let store = pending_conflict(&dir.path().join("library.db"));
        let id = store.sync_conflicts().expect("pending")[0];
        let before = store.sync_state(id).expect("snapshot");
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update_window(window.into(), |_, w, c| {
            review_blocked(drafts.downgrade(), id, w, c);
        })
        .expect("open without worker status");
        cx.run_until_parked();
        for key in ["tab", "tab", "enter", "escape"] {
            cx.update_window(window.into(), |_, w, c| {
                assert!(w.has_active_dialog(c));
                w.render_frame(c);
                w.press(key, c);
            })
            .expect("copy and dismiss");
            cx.run_until_parked();
        }
        assert_eq!(
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
                .as_deref(),
            Some("Edited offline")
        );
        assert_eq!(store.sync_state(id).expect("unchanged"), before);
    }

    #[gpui_kit::test]
    fn stale_review_refreshes_the_queue_even_when_the_text_is_unchanged(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Edited offline"]);
        let path = dir.path().join("library.db");
        let store = pending_conflict(&path);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update_window(window.into(), |_, w, c| {
            let status = sync::review_status(&store).expect("queue");
            let old = status.conflicts[0].version.clone();
            let id = status.conflicts[0].id;
            let panel = Panel {
                owner: drafts.downgrade(),
                status: c.new(|_| status),
            };
            let preview = store.draft(id).expect("read").expect("draft");
            panel.review(id, &old, w, c);
            rusqlite::Connection::open(path)
                .expect("fixture")
                .execute("UPDATE draft_sync SET document=X'02'", [])
                .expect("new revision");
            panel.resolve(&preview, &old, Folder::Trash, w, c);
            assert!(!w.has_active_dialog(c));
            let current = &panel.status.read(c).conflicts[0];
            assert_ne!(current.version, old);
            assert_eq!(current.id, id);
            assert_eq!(store.draft(id).expect("read"), Some(preview));
        })
        .expect("stale review");
    }

    #[gpui_kit::test]
    fn review_queue_opens_the_pending_draft_and_cancel_keeps_both_versions(
        cx: &mut TestAppContext,
    ) {
        let dir = test_support::init(cx, &["Edited offline"]);
        let store = pending_conflict(&dir.path().join("library.db"));
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let ids = store.sync_conflicts().expect("pending");
        assert_eq!(ids.len(), 1);
        let before = store.sync_state(ids[0]).expect("snapshot");
        cx.update_window(window.into(), |_, w, c| {
            // The disposable harness disables the network worker.
            drafts.update(c, |d, _| d.pending_reviews.clone_from(&ids));
            w.dispatch_action(commands::ShowReview.boxed_clone(), c);
        })
        .expect("show review");
        cx.run_until_parked();
        for key in ["tab", "enter", "escape"] {
            cx.update_window(window.into(), |_, w, c| {
                assert!(w.has_active_dialog(c));
                w.render_frame(c);
                w.press(key, c);
            })
            .expect("review key");
            cx.run_until_parked();
        }
        cx.update_window(window.into(), |_, w, c| {
            assert!(w.has_active_dialog(c), "returned to review queue");
            w.press("escape", c);
        })
        .expect("dismiss queue");
        cx.run_until_parked();
        assert_eq!(store.sync_state(ids[0]).expect("unchanged"), before);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Edited offline"]);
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
