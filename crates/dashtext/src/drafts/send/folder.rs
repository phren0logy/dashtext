//! Reading a collection never changes where Send To writes.
mod collections;
mod live;
mod tag_filter;
use std::path::PathBuf;

use collections::Folders;
use gpui_kit::PathPromptOptions;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::input::InputEvent;

use super::*;
use crate::okf;
use crate::paths::Paths;

const COLLECTION: &str = "collection.folder";
const INBOX: &str = "send.okf-inbox";

/// One reviewed response, kept while its dialog is open. Notifications paint
/// under dialogs, so the dialog shows the result of a save itself.
#[derive(Default)]
pub(crate) struct Attempt {
    status: RefCell<Option<SharedString>>,
    /// Each original as the user last reviewed it, across cancelled pickers.
    seen: live::Seen,
}

impl Attempt {
    pub(crate) fn status(&self) -> Option<SharedString> {
        self.status.borrow().clone()
    }

    pub(crate) fn report(&self, message: Option<&str>, w: &mut Window) {
        self.status
            .replace(message.map(|text| text.to_owned().into()));
        w.refresh();
    }
}

#[derive(Clone)]
enum Mode {
    Send(String),
    Proposal(String, Rc<Attempt>),
    Collections,
    Review,
}

impl Mode {
    fn title(&self) -> &'static str {
        match self {
            Self::Proposal(..) => tr("Save Response as Proposal…"),
            Self::Send(_) => tr("OKF inbox…"),
            Self::Collections => tr("Collections"),
            Self::Review => tr("Review"),
        }
    }
}

pub(in crate::drafts) fn browse(review: bool, w: &mut Window, cx: &mut App) {
    launch(
        if review {
            Mode::Review
        } else {
            Mode::Collections
        },
        w,
        cx,
    );
}

pub(super) fn configured(cx: &App) -> Option<PathBuf> {
    saved_folder(INBOX, cx)
}

fn saved_folder(key: &str, cx: &App) -> Option<PathBuf> {
    Library::global(cx)
        .read(cx)
        .setting(key)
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
    launch(Mode::Send(text), w, cx);
}

pub(super) fn proposal(text: String, attempt: Rc<Attempt>, w: &mut Window, cx: &mut App) {
    launch(Mode::Proposal(text, attempt), w, cx);
}

fn launch(mode: Mode, w: &mut Window, cx: &mut App) {
    match Paths::resolve() {
        Ok(paths) => open(paths, mode, w, cx),
        Err(error) => report(w, cx, tr("Couldn’t open OKF inbox."), &error),
    }
}

fn open(paths: Paths, mode: Mode, w: &mut Window, cx: &mut App) {
    let current = if matches!(mode, Mode::Send(_)) {
        configured(cx)
    } else {
        match Folders::load(cx) {
            Ok(folders) => folders.current(),
            Err(err) => return report(w, cx, tr("Couldn’t open OKF inbox."), &err),
        }
    };
    if let Some(folder) = current {
        Inbox::show(paths, mode, folder, w, cx);
    } else {
        choose(paths, mode, None, w, cx);
    }
}

fn choose(paths: Paths, mode: Mode, previous: Option<PathBuf>, w: &mut Window, cx: &mut App) {
    let prompt = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(
            if matches!(mode, Mode::Send(_)) {
                tr("Choose the existing Inbox folder inside your OKF bundle")
            } else {
                tr("Choose collection folder…")
            }
            .into(),
        ),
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
                let save = if matches!(mode, Mode::Proposal(..)) {
                    Ok(())
                } else if matches!(mode, Mode::Send(_)) {
                    Library::global(cx).read(cx).set_setting(INBOX, path)
                } else {
                    Folders::remember(&folder, cx)
                };
                if let Err(err) = save {
                    report(w, cx, tr("Couldn’t open OKF inbox."), &err);
                    return;
                }
                Inbox::show(paths, mode, folder, w, cx);
            }
            Ok(None) => {
                if let Some(previous) = previous {
                    Inbox::show(paths, mode, previous, w, cx);
                }
            }
            Err(err) => report(w, cx, tr("Couldn’t open OKF inbox."), &err),
        });
    })
    .detach();
}

struct Inbox {
    paths: Paths,
    mode: Mode,
    folder: PathBuf,
    live: live::Live,
    count: Cell<Option<Result<usize, ()>>>,
}

fn queue_status(count: Option<Result<usize, ()>>) -> String {
    let local = match count {
        None => tr("Checking pending notes…").to_owned(),
        Some(Err(())) => tr("Couldn’t check pending notes.").to_owned(),
        Some(Ok(n)) => tr("Pending in this inbox · %1").replace("%1", &n.to_string()),
    };
    format!(
        "{local}\n{}",
        tr("Delivery to other devices is unconfirmed.")
    )
}

impl Inbox {
    fn filter(
        inbox: &Rc<Self>,
        w: &mut Window,
        cx: &mut App,
    ) -> (Entity<gpui_kit::component::input::InputState>, Subscription) {
        let input = crate::drafts::tools::field("", tr("Filter by filename, title or #tag"), w, cx);
        let weak = Rc::downgrade(inbox);
        let subscription = w.subscribe(&input, cx, move |input, event: &InputEvent, w, c| {
            if matches!(event, InputEvent::Change)
                && let Some(inbox) = weak.upgrade()
            {
                inbox.live.filter.replace(input.read(c).value().to_string());
                w.refresh();
            }
        });
        (input, subscription)
    }

    fn show(paths: Paths, mode: Mode, folder: PathBuf, w: &mut Window, cx: &mut App) {
        Self::show_selected(paths, mode, folder, None, w, cx);
    }

    fn show_selected(
        paths: Paths,
        mode: Mode,
        folder: PathBuf,
        selected: Option<String>,
        w: &mut Window,
        cx: &mut App,
    ) {
        let inbox = Self::watch(paths, mode, folder, selected, w, cx);
        let search = (!matches!(inbox.mode, Mode::Send(_))).then(|| Self::filter(&inbox, w, cx));
        let focus = search
            .as_ref()
            .map_or_else(|| cx.focus_handle(), |(input, _)| input.focus_handle(cx));
        let folders = Folders::for_mode(&inbox.mode, cx);
        let keys = focus.clone();
        w.show_dialog(cx, move |dialog, window, cx| {
            let handler = Rc::clone(&inbox);
            if let Mode::Proposal(response, _) = &inbox.mode {
                return dialog.width(window.rem_size() * 46.).title(inbox.mode.title())
                    .child(div().text_sm().child(inbox.folder.display().to_string()))
                    .child(tr("Response to save"))
                    .child(div().id("proposal-response").max_h(window.viewport_size().height * 0.14).overflow_y_scroll().text_sm().child(response.clone()))
                    .child(tr("Choose the original Markdown file to cite."))
                    .when_some(search.as_ref(),|d,(input,_)| d.child(tag_filter::view(&inbox,input)))
                    .child(live::Live::view(&inbox,&folders,cx))
                    .when_some(live::Live::choices(&inbox), gpui_kit::component::dialog::Dialog::footer)
                    .child(Button::new("proposal-folder").small().label(tr("Change folder…"))
                        .on_click(move |_,w,c| handler.act("3",w,c)));
            }
            if !matches!(inbox.mode, Mode::Send(_)) {
                let review = matches!(inbox.mode, Mode::Review);
                let switching = Rc::clone(&inbox);

                return dialog.width(window.rem_size() * 46.).title(inbox.mode.title())
                    .child(div().text_sm().child(inbox.folder.display().to_string()))
                    .child(collections::controls(&inbox,&folders))
                    .when(review, |d| d.child(tr("Proposals, overdue notes and conflict copies")))
                    .when_some(search.as_ref(),|d,(input,_)| {
                        d.child(tag_filter::view(&inbox,input))
                    })
                    .child(live::Live::view(&inbox,&folders,cx))
                    .when_some(live::Live::choices(&inbox), gpui_kit::component::dialog::Dialog::footer)
                    .child(h_flex().gap_1()
                        .child(Button::new("change-collection").small().label(tr("Add folder…"))
                            .on_click(move |_,w,c|handler.act("3",w,c)))
                        .child(Button::new("switch-collection").small().label(if review {tr("Collections")} else {tr("Review")})
                            .on_click(move |_,w,c| {
                                w.close_dialog(c);
                                Self::show(switching.paths.clone(),if review {Mode::Collections} else {Mode::Review},switching.folder.clone(),w,c);
                            })));
            }
            let actions = [
                ("1", tr("Save new note")),
                ("2", tr("Retry pending")),
                ("3", tr("Change folder…")),
            ];
            dialog
                .title(tr("OKF inbox…"))
                .child(div().text_sm().child(inbox.folder.display().to_string()))
                .child(queue_status(inbox.count.get()))
                .child(live::Live::view(&inbox,&folders,cx))
                .when(matches!(inbox.count.get(), Some(Ok(1..))), |dialog| {
                    dialog.child(div().text_sm().child(tr(
                        "Retry sends the queued copies to this folder. Saving again creates another file. Changing folders leaves these copies pending.",
                    )))
                })
                .footer(
                    v_flex()
                        .gap_2()
                        .items_start()
                        .children(live::Live::choices(&inbox))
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
                        ),
                )
        });
        focus.focus(w, cx);
    }

    fn watch(
        paths: Paths,
        mode: Mode,
        folder: PathBuf,
        selected: Option<String>,
        w: &mut Window,
        cx: &mut App,
    ) -> Rc<Self> {
        let live = match &mode {
            Mode::Proposal(_, attempt) => live::Live::seen(Rc::clone(&attempt.seen)),
            Mode::Send(_) | Mode::Collections | Mode::Review => live::Live::default(),
        };
        let inbox = Rc::new(Self {
            paths: paths.clone(),
            mode,
            folder: folder.clone(),
            live,
            count: Cell::new(None),
        });
        if let Some(name) = selected {
            inbox.live.select(name, w);
        }
        live::Live::start(&inbox, w, cx);
        Self::load_pending(&inbox, paths, folder, w, cx);
        inbox
    }

    fn load_pending(inbox: &Rc<Self>, paths: Paths, folder: PathBuf, w: &mut Window, cx: &mut App) {
        if matches!(inbox.mode, Mode::Send(_)) {
            let updating = Rc::clone(inbox);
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
        }
    }

    fn disabled(&self, key: &str) -> bool {
        match key {
            "1" => {
                !matches!(&self.mode, Mode::Send(text) | Mode::Proposal(text, _) if !text.trim().is_empty())
            }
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
            let mode = self.mode.clone();
            choose(paths, mode, Some(self.folder.clone()), w, cx);
            return;
        }
        self.publish(key == "2", None, w, cx);
    }

    fn publish(&self, retry: bool, source: Option<(String, String)>, w: &mut Window, cx: &mut App) {
        w.close_dialog(cx);
        let paths = self.paths.clone();
        let (text, attempt) = match self.mode.clone() {
            Mode::Send(text) => (text, None),
            Mode::Proposal(text, attempt) if !retry && source.is_some() => (text, Some(attempt)),
            Mode::Proposal(..) | Mode::Collections | Mode::Review => return,
        };
        let folder = self.folder.clone();
        let destination = folder.display().to_string();
        let request = DraftId::default().to_string();
        let format = if retry {
            tr("Notes saved locally · %1")
        } else {
            tr("Saved locally · %1")
        };
        if let Some(attempt) = &attempt {
            attempt.report(Some(tr("Saving to OKF inbox…")), w);
        }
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
            let (result, count) = cx
                .background_spawn(async move {
                    let result = if retry {
                        okf::retry(&paths, &folder).map(|n| format.replace("%1", &n.to_string()))
                    } else if let Some((name, expected)) = source {
                        live::check_source(&folder, &name, &expected)
                            .and_then(|()| okf::capture(&paths, &folder, &text, Some(&name)))
                            .map(|file| format.replace("%1", &file))
                    } else {
                        okf::capture(&paths, &folder, &text, None)
                            .map(|file| format.replace("%1", &file))
                    };
                    // Even a failed retry may have published some of the notes.
                    (
                        result,
                        okf::pending(&paths, &folder).map_err(|_read_error| ()),
                    )
                })
                .await;
            _ = cx.update(|w, cx| {
                let status = queue_status(Some(count));
                if let Some(attempt) = attempt {
                    let message = match &result {
                        Ok(message) => format!("{message}\n{status}"),
                        Err(err) if err.is::<okf::Pending>() => format!(
                            "{}\n{destination}\n{}",
                            tr("Queued locally. Use Retry pending."),
                            err.root_cause()
                        ),
                        Err(err) => {
                            format!(
                                "{}\n{destination}\n{err:#}",
                                tr("Couldn’t queue this note.")
                            )
                        }
                    };
                    attempt.report(Some(&message), w);
                }
                let notice = match result {
                    Ok(message) => Notification::success(format!("{message}\n{status}")),
                    Err(err) if err.is::<okf::Pending>() => Notification::warning(format!(
                        "{status}\n{destination}\n{}",
                        err.root_cause()
                    ))
                    .title(tr("Queued locally. Use Retry pending."))
                    .autohide(false),
                    Err(err) => Notification::error(format!("{status}\n{destination}\n{err:#}"))
                        .title(if retry {
                            tr("Retry incomplete.")
                        } else {
                            tr("Couldn’t queue this note.")
                        }),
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

    #[gpui_kit::test]
    fn response_requires_a_citation_and_never_replaces_the_original(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let dir = test_support::init(cx, &[]);
        let folder = dir.path().join("Collection");
        std::fs::create_dir(&folder).expect("folder");
        let original = folder.join("source.md");
        std::fs::write(&original, "original").expect("source");
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let attempt = Rc::<Attempt>::default();
        let inbox = Inbox {
            paths: Paths::in_dir(dir.path()),
            mode: Mode::Proposal("response".into(), Rc::clone(&attempt)),
            folder: folder.clone(),
            live: live::Live::default(),
            count: Cell::new(None),
        };
        for (source, expected, status) in [
            (None, 1, None),
            (
                Some(("source.md".into(), "stale".into())),
                1,
                Some("Comparison changed. Review again."),
            ),
            (
                Some(("source.md".into(), "original".into())),
                2,
                Some("Delivery to other devices is unconfirmed."),
            ),
        ] {
            cx.update_window(window.into(), |_, w, c| inbox.publish(false, source, w, c))
                .expect("publish");
            cx.run_until_parked();
            assert_eq!(
                std::fs::read_dir(&folder).expect("folder").count(),
                expected
            );
            // The review dialog shows this. Its notification is underneath.
            assert_eq!(attempt.status().is_some(), status.is_some());
            if let Some(status) = status {
                assert!(attempt.status().expect("shown").contains(tr(status)));
            }
        }
        assert_eq!(
            std::fs::read_to_string(&original).expect("source"),
            "original"
        );
        let proposal = std::fs::read_dir(&folder)
            .expect("files")
            .flatten()
            .map(|e| e.path())
            .find(|p| p != &original)
            .expect("proposal");
        let body = std::fs::read_to_string(proposal).expect("read");
        assert!(
            body.contains("status: draft")
                && body.contains("./source.md")
                && body.contains("response")
        );
        assert_eq!(cx.update(|c| configured(c)), None);
    }

    #[gpui_kit::test]
    fn browse_without_a_draft_never_retargets_send(cx: &mut gpui_kit::TestAppContext) {
        let dir = test_support::init(cx, &[]);
        let paths = Paths::in_dir(dir.path());
        let folder = dir.path().join("Collection");
        std::fs::create_dir(&folder).expect("folder");
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update_window(window.into(), |_, w, c| {
            open(paths.clone(), Mode::Collections, w, c);
        })
        .expect("open");
        cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
        cx.run_until_parked();
        assert_eq!(
            cx.update(|c| Folders::load(c).expect("collections").current()),
            Some(folder.clone())
        );
        assert_eq!(cx.update(|c| configured(c)), None);
        cx.update_window(window.into(), |_, w, c| w.press("escape", c))
            .expect("close");
        cx.update_window(window.into(), |_, w, c| open(paths, Mode::Review, w, c))
            .expect("review");
        cx.run_until_parked();
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
        assert!(std::fs::read_dir(folder).expect("empty").next().is_none());
    }

    #[test]
    fn empty_or_unreadable_queue_never_implies_peer_delivery() {
        for count in [None, Some(Err(())), Some(Ok(0)), Some(Ok(2))] {
            let status = queue_status(count);
            assert!(status.ends_with(tr("Delivery to other devices is unconfirmed.")));
            match count {
                Some(Ok(n)) => assert!(status.contains(&n.to_string())),
                Some(Err(())) => assert!(status.starts_with(tr("Couldn’t check pending notes."))),
                None => assert!(status.starts_with(tr("Checking pending notes…"))),
            }
        }
    }

    #[test]
    fn partial_retry_counts_only_the_conflict() {
        let dir = tempfile::tempdir().expect("private");
        let paths = Paths::in_dir(dir.path());
        let folder = dir.path().join("Inbox");
        std::fs::create_dir(&folder).expect("inbox");
        let blocked = okf::save(&paths, &folder, "first", true).expect("queue first");
        let ready = okf::save(&paths, &folder, "second", true).expect("queue second");
        let conflict = folder.join(format!("{blocked}.md"));
        std::fs::write(&conflict, "existing").expect("conflict");
        assert!(okf::retry(&paths, &folder).is_err());
        assert_eq!(okf::pending(&paths, &folder).expect("remaining"), 1);
        assert_eq!(
            std::fs::read_to_string(conflict).expect("existing"),
            "existing"
        );
        assert_eq!(
            std::fs::read_to_string(folder.join(format!("{ready}.md"))).expect("saved"),
            "second"
        );
    }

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
                open(paths.clone(), Mode::Send(text.to_owned()), w, c);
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
