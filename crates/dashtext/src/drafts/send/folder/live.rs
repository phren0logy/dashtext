//! A read-only view of the selected directory. Replication belongs to the
//! folder provider. Never feed incoming files back into the capture queue.
use std::fs;
use std::io::Read as _;

use gpui_kit::StatefulInteractiveElement as _;

use super::*;

#[derive(Default, Eq, PartialEq)]
struct Snapshot {
    names: Vec<String>,
    preview: Option<String>,
}

// Display hints for the pilot's simple top-level scalars. Never use these
// labels for authorization, filtering files or modifying the source.
fn hints(text: &str, now: chrono::DateTime<chrono::Utc>) -> String {
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return String::new();
    }
    let mut status = "stable";
    let mut review = false;
    for line in lines {
        if line == "---" {
            return if review {
                format!("status: {status} · ⚠ stale_after")
            } else {
                format!("status: {status}")
            };
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim().trim_matches(['\'', '"']);
        match key {
            "status" => {
                status = match value {
                    "draft" | "deprecated" | "stable" => value,
                    _ => "?",
                }
            }
            "stale_after" => {
                review = if let Ok(at) = chrono::DateTime::parse_from_rfc3339(value) {
                    at < now
                } else {
                    chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
                        .ok()
                        .is_none_or(|day| day < now.date_naive())
                };
            }
            _ => {}
        }
    }
    String::new()
}

fn read_note(path: &Path) -> Option<String> {
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    file.take(65537).read_to_string(&mut text).ok()?;
    (text.len() <= 65536).then_some(text)
}

fn snapshot(folder: &Path, selected: Option<&str>) -> std::io::Result<Snapshot> {
    let mut result = Snapshot::default();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.eq_ignore_ascii_case("index.md")
            || name.eq_ignore_ascii_case("log.md")
            || name.starts_with('.')
            || !name.to_ascii_lowercase().ends_with(".md")
            || name.chars().any(char::is_control)
            || !entry.file_type()?.is_file()
        {
            continue;
        }
        if selected == Some(&name) {
            result.preview = read_note(&entry.path());
        }
        result.names.push(name);
    }
    result.names.sort_unstable();
    Ok(result)
}

#[derive(Default)]
pub(super) struct Live {
    selected: RefCell<Option<String>>,
    files: RefCell<Option<Result<Snapshot, ()>>>,
}

impl Live {
    pub(super) fn start(inbox: &Rc<Inbox>, w: &mut Window, cx: &mut App) {
        let weak = Rc::downgrade(inbox);
        w.spawn(cx, async move |cx| {
            while let Some((folder, selected)) = weak
                .upgrade()
                .map(|i| (i.folder.clone(), i.live.selected.borrow().clone()))
            {
                let query = selected.clone();
                let next = cx
                    .background_spawn(async move {
                        snapshot(&folder, query.as_deref()).map_err(|_error| ())
                    })
                    .await;
                if cx
                    .update(|w, _| {
                        let Some(inbox) = weak.upgrade() else { return };
                        let live = &inbox.live;
                        if selected == *live.selected.borrow()
                            && live.files.borrow().as_ref() != Some(&next)
                        {
                            live.files.replace(Some(next));
                            w.refresh();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(3)).await;
            }
        })
        .detach();
    }

    pub(super) fn view(inbox: &Rc<Inbox>) -> impl IntoElement {
        let files = inbox.live.files.borrow();
        let view = v_flex().gap_1().text_sm();
        let Some(result) = &*files else {
            return view.child(tr("Reading folder…"));
        };
        let Ok(snapshot) = result else {
            return view.child(tr("Folder unavailable. Retrying…"));
        };
        let selected = inbox.live.selected.borrow();
        let rows = snapshot.names.iter().map(|name| {
            let owner = Rc::clone(inbox);
            let file = name.clone();
            let label = if name.contains(".sync-conflict-") {
                format!("⚠ {name}")
            } else {
                name.clone()
            };
            Button::new(SharedString::from(format!("note-{name}")))
                .ghost()
                .small()
                .flex_none()
                .selected(selected.as_ref() == Some(name))
                .label(label)
                .on_click(move |_, w, _| {
                    owner.live.selected.replace(Some(file.clone()));
                    if let Some(Ok(data)) = owner.live.files.borrow_mut().as_mut() {
                        data.preview = None;
                    }
                    w.refresh();
                })
        });
        let view = view.child(
            v_flex()
                .id("okf-files")
                .max_h_32()
                .overflow_y_scroll()
                .children(rows),
        );
        if snapshot.names.is_empty() {
            return view.child(tr("No Markdown files"));
        }
        let Some(name) = selected.as_ref() else {
            return view;
        };
        let Some(text) = snapshot.preview.as_ref() else {
            return view.child(tr("Waiting for a readable note (up to 64 KiB)…"));
        };
        let owner = Rc::clone(inbox);
        let source = name.clone();
        view.child(name.clone())
            .child(hints(text, chrono::Utc::now()))
            .child(
                div()
                    .id("okf-preview")
                    .max_h_32()
                    .overflow_y_scroll()
                    .child(text.clone()),
            )
            .child(
                Button::new("okf-propose")
                    .small()
                    .disabled(inbox.text.trim().is_empty())
                    .label(tr("Save outgoing text as a separate proposal"))
                    .on_click(move |_, w, c| owner.publish(false, Some(source.clone()), w, c)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn timer_detects_peer_writes_and_reconnects(cx: &mut gpui_kit::TestAppContext) {
        use crate::test_support;
        let dir = test_support::init(cx, &["Private draft"]);
        let folder = dir.path().join("Inbox");
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let inbox = Rc::new(Inbox {
            paths: Paths::in_dir(dir.path()),
            folder: folder.clone(),
            count: Cell::new(None),
            text: String::new(),
            live: Live::default(),
        });
        inbox.live.selected.replace(Some("peer.md".into()));
        cx.update_window(window.into(), |_, w, c| Live::start(&inbox, w, c))
            .expect("monitor");
        cx.run_until_parked();
        assert!(matches!(*inbox.live.files.borrow(), Some(Err(()))));
        fs::create_dir(&folder).expect("reconnect");
        for body in ["first", "changed"] {
            fs::write(folder.join("peer.md"), body).expect("peer write");
            cx.executor().advance_clock(Duration::from_secs(3));
            cx.run_until_parked();
            let files = inbox.live.files.borrow();
            let view = files.as_ref().expect("snapshot").as_ref().expect("online");
            assert_eq!(view.names, ["peer.md"]);
            assert_eq!(view.preview.as_deref(), Some(body));
        }
        let weak = Rc::downgrade(&inbox);
        drop(inbox);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn pilot_keeps_profiles_private_and_decisions_distinct() {
        let root = tempfile::tempdir().expect("pilot");
        let dir = root.path();
        let kit = "---\nstandard: PortableAI\ndocument_type: persona\nspec_version: \"0.3\"\ndocument_name: Kit\ntype: Persona\ntitle: Kit\nx-extra: untouched\n---\n# Notes\nPrivate purple umbrella";
        let decision = "Save locally. Explicitly tap Send after reconnecting.";
        let orchard = format!(
            "---\nstandard: PortableAI\ndocument_type: software-project\ndocument_name: Orchard\ntype: Project\ntags: [orchard, sync]\nstatus: stable\n---\n{decision}"
        );
        let old = "---\ntype: Note\nstatus: deprecated\nsuperseded_by: orchard.md\n---\nSend automatically";
        let trial = "---\ntype: Note\nstatus: draft\nstale_after: \"2026-12-18T00:00:00Z\"\n---\nEvaluate Syncthing";
        for (name, body) in [
            ("index.md", "---\nokf_version: \"0.3\"\n---"),
            ("log.md", "history"),
            ("kit.md", kit),
            ("old.md", old),
            ("orchard.md", &orchard),
            ("trial.md", trial),
        ] {
            fs::write(dir.join(name), body).expect("fixture");
        }
        let view = snapshot(dir, Some("kit.md")).expect("browse");
        assert_eq!(view.names, ["kit.md", "old.md", "orchard.md", "trial.md"]);
        assert_eq!(view.preview.as_deref(), Some(kit));
        let day = "2026-12-19T00:00:00Z".parse().expect("day");
        assert_eq!(hints(kit, day), "status: stable");
        assert_eq!(hints(&orchard, day), "status: stable");
        assert_eq!(hints(old, day), "status: deprecated");
        assert_eq!(hints(trial, day), "status: draft · ⚠ stale_after");
        let input = format!("{kit}\n{decision}\n{old}");
        let start = input.find(decision).expect("selection");
        let selected = navigation::copy_source(&input, start..start + decision.len());
        let outgoing = okf::render(selected, &[], None, &[]).expect("handoff");
        assert_eq!(outgoing, format!("---\ntype: Note\n---\n{decision}"));
        assert_eq!(fs::read_to_string(dir.join("kit.md")).expect("kit"), kit);
        assert_eq!(
            fs::read_to_string(dir.join("orchard.md")).expect("project"),
            orchard
        );
    }

    #[test]
    fn live_view_is_isolated_and_proposals_leave_sources_alone() {
        let root = tempfile::tempdir().expect("private root");
        let paths = Paths::in_dir(root.path());
        let dir = root.path().join("Inbox");
        let source = dir.join("trial.md");
        let read = || snapshot(&dir, Some("trial.md")).expect("list folder");
        assert!(snapshot(&dir, None).is_err());
        fs::create_dir(&dir).expect("online");
        fs::write(root.path().join("private.md"), "outside").expect("private");
        fs::write(dir.join(".syncthing.trial.md"), "partial").expect("temporary");
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.path().join("private.md"), dir.join("link.md"))
            .expect("link");
        assert!(read().names.is_empty());
        fs::write(&source, "old").expect("initial");
        assert_eq!(read().preview.as_deref(), Some("old"));
        let conflict = "trial.sync-conflict-20261219-120000-ABCD.md";
        fs::write(dir.join(conflict), "other").expect("conflict");
        let original = "---\ntype: Note\nunknown: true\n---\nnew";
        fs::write(&source, original).expect("remote");
        assert_eq!(read().preview.as_deref(), Some(original));
        assert_eq!(read().names, ["trial.md", conflict]);
        let proposal = okf::capture(&paths, &dir, "edited", Some("trial.md")).expect("proposal");
        assert_eq!(
            fs::read_to_string(dir.join(proposal)).expect("read"),
            "---\ntype: Note\nstatus: draft\nsources:\n  - resource: \"./trial.md\"\n---\nedited"
        );
        assert_eq!(read().preview.as_deref(), Some(original));
        assert_eq!(read().names.len(), 3);
        assert_eq!(
            fs::read_to_string(dir.join(conflict)).expect("conflict"),
            "other"
        );
        fs::remove_file(source).expect("delete");
        assert!(read().preview.is_none());
        assert_eq!(okf::pending(&paths, &dir).expect("pending"), 0);
    }
}
