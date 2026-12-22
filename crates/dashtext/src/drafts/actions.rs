//! Discover user actions and run them against a snapshot of the editor.

pub(super) mod assist;
pub(super) mod builder;
#[cfg(unix)]
mod exchange;
mod favorites;
mod review;
mod search;
mod setup;
use std::fs;
#[cfg(unix)]
use std::io::Write as _;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::path::PathBuf;
#[cfg(unix)]
use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;

use anyhow::Context as _;
use anyhow::ensure;
use dashtext_core::Folder;
#[cfg(unix)]
pub(super) use exchange::export;
#[cfg(unix)]
pub(super) use exchange::import;
use favorites::Preferences;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Focusable as _;
use gpui_kit::InteractiveElement as _;
use gpui_kit::ParentElement as _;
use gpui_kit::SharedString;
use gpui_kit::Styled as _;
use gpui_kit::Task;
use gpui_kit::WeakEntity;
use gpui_kit::Window;
use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::list::List;
use gpui_kit::component::list::ListDelegate;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::list::ListState;
use gpui_kit::component::notification::Notification;
pub(super) use review::log;
use setup::LaunchMode;

use super::DraftsWindow;
use crate::automation;
use crate::automation::Outcome;
use crate::automation::Snapshot;
use crate::dialogs::Dialogs as _;
use crate::i18n::tr;
use crate::paths::Paths;

#[derive(Clone)]
struct Script {
    name: String,
    path: PathBuf,
    action: Option<automation::Action>,
}

impl Script {
    fn is_ai(&self) -> bool {
        self.action
            .as_ref()
            .and_then(automation::Action::instruction)
            .is_some()
    }
}

fn discover(dir: &Path, mut warn: impl FnMut(String)) -> anyhow::Result<Vec<Script>> {
    let mut scripts = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(scripts),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') || name.chars().any(char::is_control) {
            continue;
        }
        let metadata = entry.metadata()?;
        if !metadata.is_file() {
            continue;
        }
        if name.ends_with(".action.json") {
            let action = match automation::read_file(&entry.path())
                .and_then(|bytes| automation::parse(&bytes))
            {
                Ok(action) => action,
                Err(err) => {
                    warn(format!("Skipped {name} ({err})"));
                    continue;
                }
            };
            #[cfg(not(unix))]
            if action.filters().is_none() && action.instruction().is_none() {
                continue;
            }
            let mut label = action.name.clone();
            if !action.group.is_empty() {
                label = format!("{} / {label}", action.group);
            }
            scripts.push(Script {
                name: label,
                path: entry.path(),
                action: Some(action),
            });
            continue;
        }
        #[cfg(unix)]
        if metadata.permissions().mode() & 0o111 != 0 {
            scripts.push(Script {
                name,
                path: entry.path(),
                action: None,
            });
        }
    }
    scripts.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(scripts)
}

// Like the other built-ins, these reserve hidden names that discovery ignores.
// They run through GPUI, never through an external clipboard utility.
const CAPTURE_CLIPBOARD: &str = ".builtin-capture-clipboard";
const COPY_SELECTION: &str = ".builtin-copy-selection";

fn all_scripts(dir: &Path, warn: impl FnMut(String)) -> anyhow::Result<Vec<Script>> {
    let mut scripts = discover(dir, warn)?;
    for (id, action) in automation::Action::builtins() {
        scripts.push(Script {
            name: format!("{} / {}", action.group, action.name),
            path: dir.join(format!(".builtin-{id}")),
            action: Some(action),
        });
    }
    // Preserve the default action when AI entries are added.
    scripts.sort_by(|a, b| (a.is_ai(), &a.name).cmp(&(b.is_ai(), &b.name)));
    for (key, label) in [
        (CAPTURE_CLIPBOARD, tr("Capture from Clipboard…")),
        (COPY_SELECTION, tr("Copy Selection or Draft")),
    ] {
        scripts.push(Script {
            name: label.to_owned(),
            path: dir.join(key),
            action: None,
        });
    }
    Ok(scripts)
}

fn matches_query(script: &Script, query: &str) -> bool {
    if let Some(group) = query.strip_prefix('@') {
        if let Some(filter) = group.strip_prefix("ai ") {
            return script.is_ai() && script.name.to_lowercase().contains(filter.trim());
        }
        let (group, name) = group.split_once('/').unwrap_or((group, ""));
        if group == "ai" {
            return script.is_ai() && script.name.to_lowercase().contains(name.trim());
        }
        if matches!(favorites::key(script), CAPTURE_CLIPBOARD | COPY_SELECTION) {
            return "clipboard".starts_with(group.trim())
                && script.name.to_lowercase().contains(name.trim());
        }
        return script.action.as_ref().is_some_and(|a| {
            a.group.to_lowercase().starts_with(group.trim())
                && a.name.to_lowercase().contains(name.trim())
        });
    }
    script.name.to_lowercase().contains(query)
}

#[cfg(unix)]
fn run(path: &Path, text: &str) -> anyhow::Result<()> {
    let mut child = Command::new(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("could not start action")?;
    // Close stdin before waiting, and reap the child even on a broken pipe.
    let sent = child
        .stdin
        .take()
        .context("missing action stdin")
        .and_then(|mut pipe| {
            pipe.write_all(text.as_bytes())
                .context("could not send draft")
        });
    let status = child.wait().context("could not wait for action")?;
    ensure!(status.success(), "{status}");
    sent
}

fn snapshot(
    this: &DraftsWindow,
    window: &mut Window,
    cx: &mut Context<DraftsWindow>,
) -> Option<Snapshot> {
    this.editor.update(cx, super::DraftEditor::save);
    let editor = this.editor.read(cx);
    let Some(draft) = editor
        .draft()
        .filter(|d| {
            d.folder() != Folder::Trash
                && !d.content().trim().is_empty()
                && editor.error().is_none()
        })
        .cloned()
    else {
        window.push_notification(
            Notification::info("Save a nonempty draft outside Trash first."),
            cx,
        );
        return None;
    };
    Some(Snapshot {
        draft,
        selection: editor.selection(cx),
        now: chrono::Local::now(),
        answers: std::collections::HashMap::new(),
        target: None,
    })
}

pub(super) fn show(
    this: &DraftsWindow,
    slot: Option<u8>,
    window: &mut Window,
    cx: &mut Context<DraftsWindow>,
) {
    let Some(snapshot) = snapshot(this, window, cx) else {
        return;
    };
    let owner = cx.weak_entity();
    let Ok(dir) = Paths::actions() else {
        window.push_notification(
            Notification::error("Could not locate the actions directory."),
            cx,
        );
        return;
    };
    let scripts = match all_scripts(&dir, |msg| {
        window.push_notification(Notification::error(msg), cx);
    }) {
        Ok(scripts) => scripts,
        Err(error) => {
            super::report(window, cx, "Couldn’t read the actions directory.", &error);
            return;
        }
    };
    let preferences = match Preferences::load(cx) {
        Ok(value) => value,
        Err(error) => {
            super::report(window, cx, "Couldn’t read action preferences.", &error);
            return;
        }
    };
    if let Some(slot) = slot {
        let mut found = scripts.iter().filter(|s| preferences.slot(s) == Some(slot));
        match (found.next(), found.next()) {
            (Some(script), None) => {
                setup::prepare(script.clone(), snapshot, owner, LaunchMode::Run, window, cx);
            }
            (None, _) => {
                window.push_notification(Notification::info("Unassigned action shortcut"), cx);
            }
            (Some(_), Some(_)) => window.push_notification(
                Notification::error("Multiple actions use this shortcut"),
                cx,
            ),
        }
        return;
    }
    open_picker(scripts, preferences, snapshot, owner, window, cx);
}

pub(crate) fn action_keys(cx: &gpui_kit::App) -> Vec<(String, String)> {
    let Ok(prefs) = Preferences::load(cx) else {
        return Vec::new();
    };
    let Ok(scripts) = Paths::actions().and_then(|dir| all_scripts(&dir, |_| {})) else {
        return Vec::new();
    };
    scripts
        .into_iter()
        .filter_map(|s| prefs.shortcut(&s).map(|key| (s.name, key)))
        .collect()
}
fn open_picker(
    scripts: Vec<Script>,
    preferences: Preferences,
    snapshot: Snapshot,
    owner: WeakEntity<DraftsWindow>,
    window: &mut Window,
    cx: &mut App,
) {
    let runs = crate::library::Library::global(cx)
        .read(cx)
        .action_runs(snapshot.draft.id())
        .unwrap_or_else(|error| {
            log::warn!("Could not read action history: {error}");
            Vec::new()
        });
    let picker = Picker {
        search: search::Search::new(&snapshot, runs),
        matches: preferences.matches(&scripts, ""),
        preferences,
        query: String::new(),
        scripts,
        selected: None,
        snapshot,
        owner,
    };
    let list = cx.new(|cx| {
        let mut list = ListState::new(picker, window, cx).searchable(true);
        list.set_selected_index(Some(IndexPath::new(0)), window, cx);
        list
    });
    let focus = list.focus_handle(cx);
    window.show_dialog(cx, move |dialog, _, cx| {
        let keys = list.clone();
        dialog
            .title(tr("Run Action"))
            .child(
                gpui_kit::div()
                    .capture_key_down(move |event, window, cx| {
                        favorites::on_key(&keys, event, window, cx);
                    })
                    .child(
                        List::new(&list)
                            .search_placeholder(tr(
                                "Name, @group, * favorites, ? suggestions, ! history…",
                            ))
                            .h_64(),
                    ),
            )
            .child(list.read(cx).delegate().guide(cx))
    });
    focus.focus(window, cx);
}

struct Picker {
    search: search::Search,
    preferences: Preferences,
    query: String,
    scripts: Vec<Script>,
    matches: Vec<usize>,
    selected: Option<IndexPath>,
    snapshot: Snapshot,
    owner: WeakEntity<DraftsWindow>,
}

impl Picker {
    fn guide(&self, cx: &gpui_kit::App) -> gpui_kit::Div {
        let row = gpui_kit::component::h_flex().flex_wrap().gap_2();
        let Some(script) = self.selected.and_then(|ix| self.script(ix)) else {
            return row.child(crate::guide::hint(tr("Cancel"), "Esc".into(), cx));
        };
        let modifier = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        let row = if script.is_ai() {
            row.child(crate::guide::hint(tr("Edit with AI…"), "Enter".into(), cx))
        } else if self.query.starts_with('!') {
            row.child(crate::guide::hint(
                tr("Review to Run Again"),
                "Enter".into(),
                cx,
            ))
        } else {
            row.child(crate::guide::hint(tr("Run"), "Enter".into(), cx))
                .child(crate::guide::hint(
                    tr("Preview"),
                    format!("{modifier}+Enter"),
                    cx,
                ))
        };
        let mut row = row.child(crate::guide::hint(tr("Favorite"), "F2".into(), cx));
        if favorites::defined_slot(script).is_none() {
            row = row.child(crate::guide::hint(
                tr("Assign"),
                format!("{modifier}+1–9"),
                cx,
            ));
            if self.preferences.slot(script).is_some() {
                row = row.child(crate::guide::hint(tr("Clear"), format!("{modifier}+0"), cx));
            }
        }
        row
    }

    fn refresh_matches(&mut self) {
        self.matches = self
            .search
            .matches(&self.preferences, &self.scripts, &self.query);
    }

    fn script(&self, ix: IndexPath) -> Option<&Script> {
        self.scripts.get(*self.matches.get(ix.row)?)
    }
}

impl ListDelegate for Picker {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.matches.len()
    }

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = query.to_lowercase();
        self.refresh_matches();
        // ListState chooses from its previous row count during search. Restore
        // the first match when the preceding query had no results.
        let list = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            _ = list.update(cx, |list, cx| {
                if list.selected_index().is_none() && !list.delegate().matches.is_empty() {
                    list.set_selected_index(Some(IndexPath::new(0)), window, cx);
                    cx.notify();
                }
            });
        });
        cx.notify();
        Task::ready(())
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> impl gpui_kit::IntoElement {
        gpui_kit::div()
            .p_4()
            .text_sm()
            .child(tr("No matching actions"))
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let name = SharedString::from(self.search.label(
            self.script(ix)?,
            &self.query,
            &self.preferences,
        ));
        let key = self.preferences.shortcut(self.script(ix)?);
        Some(
            ListItem::new(SharedString::from(
                self.script(ix)?.path.to_string_lossy().into_owned(),
            ))
            .accessibility_label(
                key.as_ref()
                    .map_or_else(|| name.to_string(), |k| format!("{name} · {k}")),
            )
            .py_2()
            .child(
                gpui_kit::component::h_flex()
                    .w_full()
                    .gap_2()
                    .child(gpui_kit::div().min_w_0().flex_1().truncate().child(name))
                    .children(key.map(|k| crate::guide::cap(k, cx))),
            ),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }

    fn confirm(&mut self, secondary: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(script) = self.selected.and_then(|ix| self.script(ix)) else {
            return;
        };
        let script = script.clone();
        window.close_dialog(cx);
        let mode = if self.query.starts_with('!') {
            LaunchMode::Retry
        } else if secondary {
            LaunchMode::Preview
        } else {
            LaunchMode::Run
        };
        setup::prepare(
            script,
            self.snapshot.clone(),
            self.owner.clone(),
            mode,
            window,
            cx,
        );
    }
}

fn start(
    script: Script,
    snapshot: Snapshot,
    owner: WeakEntity<DraftsWindow>,
    window: &mut Window,
    cx: &mut App,
) {
    match favorites::key(&script) {
        CAPTURE_CLIPBOARD => {
            return window.dispatch_action(Box::new(crate::commands::CaptureClipboard), cx);
        }
        COPY_SELECTION => {
            let text = super::navigation::copy_source(snapshot.draft.content(), snapshot.selection);
            super::navigation::copy_text(text, window, cx);
            return;
        }
        _ => {}
    }
    let filename = script
        .path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let name = script.name;
    let draft = snapshot.draft.clone();
    let (sender, result) = async_channel::bounded(1);
    let work = move || {
        let output = if let Some(action) = script.action {
            script
                .path
                .parent()
                .context("no actions directory")
                .and_then(|dir| action.run(dir, &snapshot))
        } else {
            #[cfg(unix)]
            {
                run(&script.path, snapshot.draft.content()).map(|()| Outcome::default())
            }
            #[cfg(not(unix))]
            {
                Err(anyhow::anyhow!(
                    "Executable actions are unavailable on this platform"
                ))
            }
        };
        _ = sender.send_blocking(output);
    };
    // An OS thread must not wake GPUI's single-threaded test scheduler.
    // Real scripts still run on a dedicated thread so blocking commands
    // cannot starve the app's background executor.
    #[cfg(test)]
    cx.background_spawn(async move { work() }).detach();
    #[cfg(not(test))]
    if let Err(error) = std::thread::Builder::new().spawn(work) {
        window.push_notification(
            Notification::error(format!("Could not start {name} ({error})")),
            cx,
        );
        return;
    }
    window
        .spawn(cx, async move |cx| {
            let output = result
                .recv()
                .await
                .context("action stopped unexpectedly")
                .and_then(std::convert::identity);
            _ = cx.update(|window, cx| {
                let applied = output.and_then(|out| {
                    if out.archive || out.replacement.is_some() || out.insertion.is_some() {
                        owner.update(cx, |this, cx| apply(this, &draft, out, window, cx))??;
                    }
                    Ok(())
                });
                let library = crate::library::Library::global(cx);
                if let Err(err) =
                    library
                        .read(cx)
                        .record_action(draft.id(), &filename, applied.is_ok())
                {
                    log::warn!("Could not record action outcome: {err}");
                }
                let message = match applied {
                    Ok(()) => Notification::success(format!("{name} completed")),
                    Err(error) => Notification::error(format!("{name} failed ({error:#})")),
                };
                window.push_notification(message, cx);
            });
        })
        .detach();
}

fn apply(
    this: &mut DraftsWindow,
    draft: &dashtext_core::Draft,
    out: Outcome,
    window: &mut Window,
    cx: &mut Context<DraftsWindow>,
) -> anyhow::Result<()> {
    let editor = this.editor.read(cx);
    ensure!(
        editor.draft() == Some(draft) && editor.action_text(cx) == draft.content(),
        "draft changed or switched, result skipped"
    );
    if let Some((id, text, prepend)) = out.insertion {
        this.library
            .update(cx, |lib, cx| lib.extend_draft(id, &text, prepend, cx))?;
    }
    if let Some(text) = out.replacement {
        this.editor
            .update(cx, |editor, cx| editor.restore(text, window, cx));
        ensure!(
            this.editor.read(cx).error().is_none(),
            "could not save action result"
        );
    }
    if out.archive && draft.folder() != Folder::Archive {
        let neighbor = this.neighbor_of(draft.id(), cx);
        let moved = this
            .library
            .update(cx, |lib, cx| lib.move_to(draft.id(), Folder::Archive, cx))?;
        this.move_on_if_gone(&moved, neighbor, window, cx);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("make executable");
        path
    }

    #[cfg(unix)]
    #[test]
    fn lists_only_visible_executable_files_in_name_order() {
        let dir = tempfile::tempdir().expect("temp dir");
        let dir = dir.path();
        script(dir, "Second", "exit 0");
        script(dir, ".hidden", "exit 0");
        script(dir, "First", "exit 0");
        fs::create_dir(dir.join("folder")).expect("mkdir");
        fs::write(dir.join("README"), "instructions").expect("write");
        let names: Vec<_> = discover(dir, |_| {})
            .expect("discover")
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["First", "Second"]);
    }

    #[cfg(unix)]
    #[test]
    fn passes_text_literally_and_reports_failure() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = script(dir.path(), "Copy & save", r#"cat > "$0.out""#);
        let text = "β $(echo example)\n'quoted'  \n".repeat(8192);
        run(&path, &text).expect("execute");
        assert_eq!(
            fs::read_to_string(dir.path().join("Copy & save.out")).expect("read"),
            text
        );
        let fail = script(dir.path(), "Fail", "exit 17");
        assert!(
            run(&fail, &text)
                .expect_err("failed")
                .to_string()
                .contains("17")
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_ignores_files_and_runs_only_portable_steps() {
        let dir = tempfile::tempdir().expect("temp");
        let output = dir.path().join("unexpected.txt");
        let external = serde_json::to_vec(&serde_json::json!({
            "name":"External","shortcut":1,"steps":[{"type":"append","path":output}]
        }))
        .expect("definition");
        std::fs::write(dir.path().join("write.action.json"), &external).expect("json");
        std::fs::write(dir.path().join("custom.exe"), b"").expect("executable");
        let scripts = all_scripts(dir.path(), |message| panic!("{message}")).expect("discover");
        assert!(
            scripts
                .iter()
                .all(|s| favorites::key(s).starts_with(".builtin-"))
        );
        assert_eq!(scripts.len(), automation::Action::builtins().count() + 2);
        let store = dashtext_core::Store::open(Path::new(":memory:")).expect("store");
        let snap = Snapshot {
            draft: store
                .create_tagged("z\na", Folder::Inbox, false, "")
                .expect("draft"),
            selection: 0..0,
            now: chrono::Local::now(),
            answers: std::collections::HashMap::new(),
            target: None,
        };
        let action = automation::parse(&external).expect("parse");
        assert!(action.run(dir.path(), &snap).is_err());
        assert!(!output.exists());
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn windows_picker_assigns_and_runs_a_clipboard_shortcut(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        use crate::test_support;
        let _dir = test_support::init(cx, &["Windows β"]);
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        for key in [
            "secondary-shift-p",
            "@clipboard",
            "down",
            "f2",
            "secondary-4",
            "escape",
            "secondary-alt-4",
        ] {
            cx.update_window(window.into(), |_, w, c| {
                if key == "@clipboard" {
                    w.input(key, c);
                } else {
                    w.press(key, c);
                }
            })
            .expect("window");
            cx.run_until_parked();
        }
        cx.update(|c| {
            assert_eq!(
                c.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("Windows β")
            );
            assert!(action_keys(c).iter().any(|(_, k)| k == "Ctrl+Alt+4"));
        });
    }

    #[test]
    fn group_search_only_matches_the_group_prefix() {
        let dir = tempfile::tempdir().expect("temp");
        let scripts = all_scripts(dir.path(), |_| {}).expect("discover");
        let query = |text: &str| scripts.iter().filter(|s| matches_query(s, text)).count();
        assert_eq!(query("@mark"), 4);
        assert_eq!(query("@markdown/check"), 2);
        assert_eq!(query("@text"), 3);
        assert_eq!(query("@drafts/prepend"), 1);
        assert_eq!(query("@append"), 0);
        assert_eq!(query("@clipboard"), 2);
    }

    #[gpui_kit::test]
    fn clipboard_picker_previews_before_copy_and_opens_capture(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        use crate::test_support;

        let dir = test_support::init(cx, &["Hello β"]);
        cx.update(crate::app::init);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let open = |cx: &mut gpui_kit::TestAppContext| {
            cx.update_window(window.into(), |_, w, c| {
                drafts.update(c, |drafts, c| {
                    open_picker(
                        all_scripts(dir.path(), |_| {}).expect("script list"),
                        Preferences::default(),
                        snapshot(drafts, w, c).expect("snapshot"),
                        c.weak_entity(),
                        w,
                        c,
                    );
                });
            })
            .expect("open");
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| w.input("@clipboard", c))
                .expect("filter");
            cx.run_until_parked();
        };
        let press = |cx: &mut gpui_kit::TestAppContext, key: &str| {
            cx.update_window(window.into(), |_, w, c| w.press(key, c))
                .expect("key");
            cx.run_until_parked();
        };
        cx.update(|c| c.write_to_clipboard(gpui_kit::ClipboardItem::new_string("old".into())));
        open(cx);
        press(cx, "down");
        press(cx, "secondary-enter");
        let read = |cx: &mut gpui_kit::TestAppContext| {
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
        };
        assert_eq!(read(cx).as_deref(), Some("old"));
        press(cx, "enter");
        assert_eq!(read(cx).as_deref(), Some("Hello β"));
        open(cx);
        press(cx, "enter");
        assert_eq!(cx.update(|c| c.windows().len()), 2);
        assert_eq!(
            test_support::contents(cx, dashtext_core::Scope::Inbox),
            ["Hello β"]
        );
    }

    #[gpui_kit::test]
    fn append_changes_only_the_target_and_records_its_history(cx: &mut gpui_kit::TestAppContext) {
        use dashtext_core::Scope;

        use crate::test_support;
        let dir = test_support::init(cx, &["Existing", "Source"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let action = all_scripts(dir.path(), |_| {})
            .expect("built-ins")
            .into_iter()
            .find(|script| matches_query(script, "@drafts/append"))
            .expect("append")
            .action
            .expect("definition");
        cx.update_window(window.into(), |_, window, cx| {
            drafts.update(cx, |this, cx| {
                let mut snap = snapshot(this, window, cx).expect("source draft");
                assert_eq!(snap.draft.content(), "Source");
                let library = this.library.clone();
                let target = library
                    .read(cx)
                    .drafts(Scope::All, dashtext_core::Sort::default())
                    .expect("list")
                    .into_iter()
                    .find(|d| d.title() == "Existing")
                    .expect("target");
                snap.target = Some((target.id(), target.title().to_owned()));
                let outcome = action.run(dir.path(), &snap).expect("run");
                apply(this, &snap.draft, outcome, window, cx).expect("apply");
                assert_eq!(
                    library
                        .read(cx)
                        .history(target.id())
                        .expect("history")
                        .first()
                        .expect("prior")
                        .2,
                    "Existing"
                );
            });
        })
        .expect("window");
        cx.run_until_parked();
        let drafts = test_support::contents(cx, Scope::All);
        assert!(drafts.iter().any(|d| d == "Existing\nSource"));
        assert!(drafts.iter().any(|d| d == "Source"));
    }
}
