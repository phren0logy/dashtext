//! Explicit Send To destination. Never infer a folder from the draft.
mod live;
use std::path::PathBuf;

use gpui_kit::PathPromptOptions;

use super::*;
use crate::okf;
use crate::paths::Paths;

const INBOX: &str = "send.okf-inbox";

pub(super) fn configured(cx: &App) -> Option<PathBuf> {
    Library::global(cx)
        .read(cx)
        .setting(INBOX)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

// Keep the picker useful offline. Never stat or canonicalize a remote path here.
pub(super) fn caption(folder: Option<&Path>) -> (String, String) {
    let Some(folder) = folder else {
        return (
            tr("Choose OKF inbox…").to_owned(),
            tr("Choose the existing Inbox folder inside your OKF bundle").to_owned(),
        );
    };
    let name = folder
        .parent()
        .and_then(Path::parent)
        .and_then(|base| folder.strip_prefix(base).ok())
        .unwrap_or(folder);
    (
        format!("OKF · {}", truncate(&name.to_string_lossy(), 22)),
        format!("{} · {}", tr("OKF inbox…"), folder.display()),
    )
}

pub(super) fn start(text: String, w: &mut Window, cx: &mut App) {
    match Paths::resolve() {
        Ok(paths) => open(paths, text, w, cx),
        Err(error) => report(w, cx, tr("Couldn’t open OKF inbox."), &error),
    }
}

fn open(paths: Paths, text: String, w: &mut Window, cx: &mut App) {
    if let Some(folder) = configured(cx) {
        Inbox::show(paths, text, folder, w, cx);
    } else {
        choose(paths, text, None, w, cx);
    }
}

fn choose(paths: Paths, text: String, previous: Option<PathBuf>, w: &mut Window, cx: &mut App) {
    let prompt = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("Choose the existing Inbox folder inside your OKF bundle").into()),
    });
    w.spawn(cx, async move |cx| {
        let result: anyhow::Result<_> =
            async { Ok(prompt.await??.and_then(|mut paths| paths.pop())) }.await;
        _ = cx.update(|w, cx| match result {
            Ok(Some(folder)) => {
                let Some(path) = folder.to_str().filter(|_| folder.is_absolute()) else {
                    w.push_notification(Notification::error(tr("Couldn’t open OKF inbox.")), cx);
                    return;
                };
                if let Err(err) = Library::global(cx).read(cx).set_setting(INBOX, path) {
                    report(w, cx, tr("Couldn’t open OKF inbox."), &err);
                    return;
                }
                Inbox::show(paths, text, folder, w, cx);
            }
            Ok(None) => {
                if let Some(previous) = previous {
                    Inbox::show(paths, text, previous, w, cx);
                }
            }
            Err(err) => report(w, cx, tr("Couldn’t open OKF inbox."), &err),
        });
    })
    .detach();
}

struct Inbox {
    paths: Paths,
    text: String,
    folder: PathBuf,
    live: live::Live,
    count: Cell<Option<Result<usize, ()>>>,
}

impl Inbox {
    fn show(paths: Paths, text: String, folder: PathBuf, w: &mut Window, cx: &mut App) {
        let inbox = Rc::new(Self {
            paths: paths.clone(),
            text,
            folder: folder.clone(),
            live: live::Live::default(),
            count: Cell::new(None),
        });
        live::Live::start(&inbox, w, cx);
        let updating = Rc::clone(&inbox);
        w.spawn(cx, async move |cx| {
            let count = cx
                .background_spawn(async move { okf::pending(&paths, &folder) })
                .await;
            _ = cx.update(|w, cx| match count {
                Ok(n) => {
                    updating.count.set(Some(Ok(n)));
                    w.refresh();
                }
                Err(err) => {
                    updating.count.set(Some(Err(())));
                    w.refresh();
                    w.push_notification(Notification::error(format!("{err:#}")), cx);
                }
            });
        })
        .detach();
        let focus = cx.focus_handle();
        let keys = focus.clone();
        w.open_dialog(cx, move |dialog, _, _| {
            let handler = Rc::clone(&inbox);
            let status = match inbox.count.get() {
                None => tr("Checking pending notes…").to_owned(),
                Some(Err(())) => tr("Couldn’t check pending notes.").to_owned(),
                Some(Ok(n)) => tr("Pending in this inbox · %1").replace("%1", &n.to_string()),
            };
            let actions = [
                ("1", tr("Save new note")),
                ("2", tr("Retry pending")),
                ("3", tr("Change folder…")),
            ];
            dialog
                .title(tr("OKF inbox…"))
                .child(div().text_sm().child(inbox.folder.display().to_string()))
                .child(status)
                .child(live::Live::view(&inbox))
                .when(matches!(inbox.count.get(), Some(Ok(1..))), |dialog| {
                    dialog.child(div().text_sm().child(tr(
                        "Retry sends the queued copies to this folder. Saving again creates another file. Changing folders leaves these copies pending.",
                    )))
                })
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .track_focus(&keys)
                        .on_key_down(move |event, w, cx| {
                            let key = event.keystroke.key.as_str();
                            if !event.keystroke.modifiers.modified()
                                && actions.iter().any(|(k, _)| key == *k)
                            {
                                cx.stop_propagation();
                                if !event.is_held {
                                    handler.act(key, w, cx);
                                }
                            }
                        })
                        .children(actions.into_iter().map(|(key, label)| {
                            let handler = Rc::clone(&inbox);
                            Button::new(key)
                                .small()
                                .label(format!("{key}  {label}"))
                                .disabled(inbox.disabled(key))
                                .on_click(move |_, w, cx| handler.act(key, w, cx))
                        })),
                )
        });
        focus.focus(w, cx);
    }

    fn disabled(&self, key: &str) -> bool {
        match key {
            "1" => self.text.trim().is_empty(),
            "2" => !matches!(self.count.get(), Some(Ok(1..))),
            _ => false,
        }
    }

    fn act(&self, key: &str, w: &mut Window, cx: &mut App) {
        if self.disabled(key) {
            return;
        }
        if key == "3" {
            w.close_dialog(cx);
            let paths = self.paths.clone();
            let text = self.text.clone();
            choose(paths, text, Some(self.folder.clone()), w, cx);
            return;
        }
        self.publish(key == "2", None, w, cx);
    }

    fn publish(&self, retry: bool, source: Option<String>, w: &mut Window, cx: &mut App) {
        w.close_dialog(cx);
        let paths = self.paths.clone();
        let text = self.text.clone();
        let folder = self.folder.clone();
        let destination = folder.display().to_string();
        let request = DraftId::default().to_string();
        let format = if retry {
            tr("Notes saved locally · %1")
        } else {
            tr("Saved locally · %1")
        };
        w.push_notification(
            Notification::info(destination.clone())
                .title(if retry {
                    tr("Retrying pending notes…")
                } else {
                    tr("Saving to OKF inbox…")
                })
                .id1::<Inbox>(request.clone())
                .autohide(false),
            cx,
        );
        w.spawn(cx, async move |cx| {
            let result = cx
                .background_spawn(async move {
                    if retry {
                        okf::retry(&paths, &folder).map(|n| format.replace("%1", &n.to_string()))
                    } else {
                        okf::capture(&paths, &folder, &text, source.as_deref())
                            .map(|file| format.replace("%1", &file))
                    }
                })
                .await;
            _ = cx.update(|w, cx| {
                let notice = match result {
                    Ok(message) => Notification::success(message),
                    Err(err) if err.is::<okf::Pending>() => {
                        Notification::warning(format!("{destination}\n{}", err.root_cause()))
                            .title(tr("Queued locally. Use Retry pending."))
                            .autohide(false)
                    }
                    Err(err) => {
                        Notification::error(format!("{destination}\n{err:#}")).title(if retry {
                            tr("Retry incomplete.")
                        } else {
                            tr("Couldn’t queue this note.")
                        })
                    }
                };
                w.push_notification(notice.id1::<Inbox>(request), cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[test]
    fn caption_distinguishes_inboxes_without_accessing_the_mount() {
        let folder = Path::new("offline").join("Personal").join("Inbox");
        let (short, full) = caption(Some(&folder));
        assert!(short.contains("Personal") && short.contains("Inbox"));
        assert!(!short.contains("offline"));
        assert!(full.ends_with(&folder.display().to_string()));
        assert_eq!(caption(None).0, tr("Choose OKF inbox…"));
    }

    #[gpui_kit::test]
    fn remember_folder_cancel_and_retry_exact_snapshot(cx: &mut gpui_kit::TestAppContext) {
        let dir = test_support::init(cx, &["Unrelated draft"]);
        let paths = Paths::in_dir(dir.path());
        let folder = dir.path().join("Inbox");
        std::fs::create_dir(&folder).expect("folder");
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let show = |cx: &mut gpui_kit::TestAppContext, text: &str| {
            cx.update_window(window.into(), |_, w, c| {
                open(paths.clone(), text.to_owned(), w, c);
            })
            .expect("open");
            cx.run_until_parked();
        };
        let press = |cx: &mut gpui_kit::TestAppContext, key: &str| {
            cx.update_window(window.into(), |_, w, c| w.press(key, c))
                .expect("key");
            cx.run_until_parked();
        };
        show(cx, "ignored");
        cx.simulate_path_prompt_response(|opts| {
            assert!(opts.directories && !opts.files && !opts.multiple);
            Some(vec![folder.clone()])
        });
        cx.run_until_parked();
        press(cx, "escape");
        assert_eq!(
            cx.update(|c| Library::global(c).read(c).setting(INBOX))
                .as_deref(),
            folder.to_str()
        );
        std::fs::remove_dir(&folder).expect("still empty after cancel");
        show(cx, "Text β  \r\n");
        press(cx, "1");
        assert_eq!(okf::pending(&paths, &folder).expect("pending"), 1);
        std::fs::create_dir(&folder).expect("online");
        show(cx, "");
        press(cx, "1");
        press(cx, "3");
        cx.simulate_path_prompt_response(|_| None);
        cx.run_until_parked();
        assert_eq!(cx.update(|c| configured(c)), Some(folder.clone()));
        assert_eq!(okf::pending(&paths, &folder).expect("still queued"), 1);
        let other = dir.path().join("Elsewhere");
        std::fs::create_dir(&other).expect("other folder");
        press(cx, "3");
        cx.simulate_path_prompt_response(|_| Some(vec![other.clone()]));
        cx.run_until_parked();
        assert_eq!(cx.update(|c| configured(c)), Some(other.clone()));
        press(cx, "2");
        assert_eq!(okf::pending(&paths, &folder).expect("original queue"), 1);
        std::fs::remove_dir(&other).expect("nothing sent to new folder");
        press(cx, "3");
        cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
        cx.run_until_parked();
        press(cx, "2");
        assert_eq!(okf::pending(&paths, &folder).expect("retried"), 0);
        let files = std::fs::read_dir(&folder)
            .expect("read")
            .collect::<std::io::Result<Vec<_>>>()
            .expect("entries");
        assert_eq!(files.len(), 1);
        assert_eq!(
            std::fs::read_to_string(files[0].path()).expect("read note"),
            "---\ntype: Note\n---\nText β  \r\n"
        );
    }
}
