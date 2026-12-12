//! User-installed executables receive a snapshot of the editor on stdin.

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context as _;
use anyhow::ensure;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Focusable as _;
use gpui_kit::ParentElement as _;
use gpui_kit::SharedString;
use gpui_kit::Styled as _;
use gpui_kit::Task;
use gpui_kit::Window;
use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::list::List;
use gpui_kit::component::list::ListDelegate;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::list::ListState;
use gpui_kit::component::notification::Notification;

use crate::paths::Paths;

struct Script {
    name: String,
    path: PathBuf,
}

fn discover(dir: &Path) -> anyhow::Result<Vec<Script>> {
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
        if metadata.is_file() && metadata.permissions().mode() & 0o111 != 0 {
            scripts.push(Script {
                name,
                path: entry.path(),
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

pub(super) fn show(text: String, window: &mut Window, cx: &mut App) {
    if text.trim().is_empty() {
        window.push_notification(
            Notification::info("Type a draft before running an action."),
            cx,
        );
        return;
    }
    let Ok(dir) = Paths::actions() else {
        window.push_notification(
            Notification::error("Could not locate the actions directory."),
            cx,
        );
        return;
    };
    let scripts = match discover(&dir) {
        Ok(scripts) if scripts.is_empty() => {
            window.push_notification(
                Notification::info(format!("Install executable scripts in {}", dir.display())),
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
    let picker = Picker {
        matches: (0..scripts.len()).collect(),
        scripts,
        selected: None,
        text,
    };
    let list = cx.new(|cx| {
        let mut list = ListState::new(picker, window, cx).searchable(true);
        list.set_selected_index(Some(IndexPath::new(0)), window, cx);
        list
    });
    let focus = list.focus_handle(cx);
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title("Run Action").child(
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
    text: String,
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
        Some(ListItem::new(name.clone()).py_2().child(name))
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(script) = self.selected.and_then(|ix| self.script(ix)) else {
            return;
        };
        let path = script.path.clone();
        let name = script.name.clone();
        let text = std::mem::take(&mut self.text);
        window.close_dialog(cx);
        // A script can block on I/O. Keep it off the UI and GPUI worker threads.
        let (sender, result) = async_channel::bounded(1);
        if let Err(error) = std::thread::Builder::new().spawn(move || {
            _ = sender.send_blocking(run(&path, &text));
        }) {
            window.push_notification(
                Notification::error(format!("Could not start {name} ({error})")),
                cx,
            );
            return;
        }
        window
            .spawn(cx, async move |cx| {
                let message = match result.recv().await {
                    Ok(Ok(())) => Notification::success(format!("{name} completed")),
                    Ok(Err(error)) => Notification::error(format!("{name} failed ({error})")),
                    Err(_) => Notification::error(format!("{name} stopped unexpectedly")),
                };
                _ = cx.update(|window, cx| window.push_notification(message, cx));
            })
            .detach();
    }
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
        let names: Vec<_> = discover(dir)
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
