//! Discover user actions and run them against a snapshot of the editor.

mod review;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context as _;
use anyhow::ensure;
use dashtext_core::Folder;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Focusable as _;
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

use super::DraftsWindow;
use crate::automation;
use crate::automation::Outcome;
use crate::automation::Snapshot;
use crate::paths::Paths;

#[derive(Clone)]
struct Script {
    name: String,
    path: PathBuf,
    action: Option<automation::Action>,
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
            let action = match fs::read(entry.path())
                .map_err(anyhow::Error::from)
                .and_then(|bytes| automation::parse(&bytes))
            {
                Ok(action) => action,
                Err(err) => {
                    warn(format!("Skipped {name} ({err})"));
                    continue;
                }
            };
            let mut label = action.name.clone();
            if !action.group.is_empty() {
                label = format!("{} / {label}", action.group);
            }
            if let Some(n) = action.shortcut {
                label = format!(
                    "{label}  ·  {}+Alt+{n}",
                    if cfg!(target_os = "macos") {
                        "Cmd"
                    } else {
                        "Ctrl"
                    }
                );
            }
            scripts.push(Script {
                name: label,
                path: entry.path(),
                action: Some(action),
            });
        } else if metadata.permissions().mode() & 0o111 != 0 {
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
    let scripts = match discover(&dir, |msg| {
        window.push_notification(Notification::error(msg), cx);
    }) {
        Ok(scripts) if scripts.is_empty() => {
            window.push_notification(
                Notification::info(format!(
                    "Install .action.json files or scripts in {}",
                    dir.display()
                )),
                cx,
            );
            return;
        }
        Ok(scripts) => scripts,
        Err(error) => {
            super::report(window, cx, "Couldn’t read the actions directory.", &error);
            return;
        }
    };
    if let Some(slot) = slot {
        let mut found = scripts
            .iter()
            .filter(|s| s.action.as_ref().and_then(|a| a.shortcut) == Some(slot));
        match (found.next(), found.next()) {
            (Some(script), None) => start(script.clone(), snapshot, owner, window, cx),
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
    let picker = Picker {
        matches: (0..scripts.len()).collect(),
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
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title("Run Action")
            .child(if cfg!(target_os = "macos") {
                "Enter to run · Cmd+Enter to preview"
            } else {
                "Enter to run · Ctrl+Enter to preview"
            })
            .child(
                List::new(&list)
                    .search_placeholder("Find an action…")
                    .h_64(),
            )
    });
    focus.focus(window, cx);
}

struct Picker {
    scripts: Vec<Script>,
    matches: Vec<usize>,
    selected: Option<IndexPath>,
    snapshot: Snapshot,
    owner: WeakEntity<DraftsWindow>,
}

impl Picker {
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
        let query = query.to_lowercase();
        self.matches = self
            .scripts
            .iter()
            .enumerate()
            .filter_map(|(i, script)| script.name.to_lowercase().contains(&query).then_some(i))
            .collect();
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
        gpui_kit::div().p_4().text_sm().child("No matching actions")
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let name = SharedString::from(self.script(ix)?.name.clone());
        Some(
            ListItem::new(SharedString::from(
                self.script(ix)?.path.to_string_lossy().into_owned(),
            ))
            .py_2()
            .child(name),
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
        if secondary {
            review::preview(
                script,
                self.snapshot.clone(),
                self.owner.clone(),
                false,
                window,
                cx,
            );
            return;
        }
        start(
            script,
            self.snapshot.clone(),
            self.owner.clone(),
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
    let filename = script
        .path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let name = script.name;
    let draft = snapshot.draft.clone();
    let (sender, result) = async_channel::bounded(1);
    if let Err(error) = std::thread::Builder::new().spawn(move || {
        let output = if let Some(action) = script.action {
            script
                .path
                .parent()
                .context("no actions directory")
                .and_then(|dir| action.run(dir, &snapshot))
        } else {
            run(&script.path, snapshot.draft.content()).map(|()| Outcome {
                archive: false,
                replacement: None,
            })
        };
        _ = sender.send_blocking(output);
    }) {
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
                    if out.archive || out.replacement.is_some() {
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

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("make executable");
        path
    }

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
}
