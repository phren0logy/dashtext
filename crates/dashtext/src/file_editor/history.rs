//! Local file history. Keep file paths out of draft sync and the Markdown document.
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use dashtext_core::markdown_file::MarkdownFile;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::InteractiveElement as _;
use gpui_kit::ParentElement as _;
use gpui_kit::SharedString;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::Styled as _;
use gpui_kit::Window;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;

use super::FileEditor;
use crate::commands;
use crate::dialogs::Dialogs as _;
use crate::i18n::tr;
use crate::paths::Paths;

fn recent_path() -> anyhow::Result<PathBuf> {
    Ok(Paths::resolve()?
        .markdown_recovery()
        .with_file_name("recent-markdown.json"))
}

fn read_recent(path: &Path) -> Vec<PathBuf> {
    fs::read(path)
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

fn write_recent(path: &Path, new: &Path) -> anyhow::Result<()> {
    let mut paths = read_recent(path);
    paths.retain(|p| p != new);
    paths.insert(0, new.to_owned());
    paths.truncate(10);
    let mut temp = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("Missing parent"))?,
    )?;
    serde_json::to_writer(&mut temp, &paths)?;
    temp.persist(path)?;
    Ok(())
}

pub(super) fn remember(new: &Path) {
    if !cfg!(test)
        && let Ok(path) = recent_path()
    {
        _ = write_recent(&path, new);
    }
}

pub(crate) fn recent(_: &commands::RecentMarkdown, window: &mut Window, cx: &mut App) {
    let Ok(index) = recent_path() else { return };
    let paths = read_recent(&index);
    window.show_dialog(cx, move |dialog, _, _| {
        let rows = paths.iter().map(|path| {
            let path = path.clone();
            Button::new(SharedString::from(path.display().to_string()))
                .ghost()
                .label(path.display().to_string())
                .on_click(move |_, w, c| {
                    w.close_dialog(c);
                    let path = path.clone();
                    w.spawn(c, async move |cx| {
                        let result = cx
                            .background_spawn(async move { MarkdownFile::open(&path) })
                            .await;
                        let opened = match result {
                            Ok(file) => {
                                let Ok(task) = cx.update(|_, c| crate::app::open_markdown(file, c))
                                else {
                                    return;
                                };
                                task.await
                            }
                            Err(error) => Err(error),
                        };
                        if let Err(error) = opened {
                            _ = cx.update(|w, c| {
                                w.push_notification(Notification::error(error.to_string()), c);
                            });
                        }
                    })
                    .detach();
                })
        });
        let clear = index.clone();
        dialog
            .title(tr("Recent Markdown…"))
            .child(
                v_flex()
                    .id("recent-paths")
                    .max_h_64()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .when(paths.is_empty(), |el| el.child(tr("No recent files.")))
            .when(!paths.is_empty(), |el| {
                el.child(
                    Button::new("clear-recent")
                        .label(tr("Clear Recent Files"))
                        .on_click(move |_, w, c| {
                            if let Err(error) = fs::remove_file(&clear) {
                                w.push_notification(Notification::error(error.to_string()), c);
                            }
                            w.close_dialog(c);
                        }),
                )
            })
    });
}

fn snapshots(directory: &Path, prefix: &str) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut entries = Vec::new();
    if !directory.try_exists()? {
        return Ok(Vec::new());
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(prefix) && name.ends_with(".md") && entry.file_type()?.is_file() {
            entries.push((entry.metadata()?.modified()?, entry.path()));
        }
    }
    entries.sort_unstable_by(|a, b| b.cmp(a));
    Ok(entries
        .into_iter()
        .map(|(time, path)| {
            let date: chrono::DateTime<chrono::Local> = time.into();
            (date.format("%Y-%m-%d %H:%M:%S").to_string(), path)
        })
        .collect())
}

impl FileEditor {
    pub(super) fn history(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.file.as_ref() else {
            return;
        };
        let prefix = file.snapshot_prefix();
        let dir = self.recovery.clone();
        let view = cx.weak_entity();
        w.spawn(cx, async move |cx| {
            let result = cx
                .background_spawn({
                    let prefix = prefix.clone();
                    async move { snapshots(&dir, &prefix) }
                })
                .await;
            _ = cx.update(|w, c| {
                let paths = match result {
                    Ok(paths) => paths,
                    Err(error) => {
                        w.push_notification(Notification::error(error.to_string()), c);
                        return;
                    }
                };
                w.show_dialog(c, move |dialog, _, _| {
                    let rows = paths.iter().map(|(time, path)| {
                        let view = view.clone();
                        let path = path.clone();
                        let prefix = prefix.clone();
                        Button::new(SharedString::from(path.display().to_string()))
                            .ghost()
                            .label(time.clone())
                            .on_click(move |_, w, c| {
                                w.close_dialog(c);
                                _ = view.update(c, |this, c| {
                                    if this
                                        .file
                                        .as_ref()
                                        .is_some_and(|f| f.snapshot_prefix() == prefix)
                                    {
                                        this.compare(Some(path.clone()), w, c);
                                    }
                                });
                            })
                    });
                    dialog
                        .title(tr("File History"))
                        .when(paths.is_empty(), |el| {
                            el.child(tr("No recovery copies for this path."))
                        })
                        .child(
                            v_flex()
                                .id("recovery-files")
                                .max_h_64()
                                .overflow_y_scroll()
                                .children(rows),
                        )
                });
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recent_paths_are_private_bounded_and_unique() {
        let d = tempfile::tempdir().expect("directory");
        let p = d.path().join("recent.json");
        for i in (0..12).chain([3]) {
            write_recent(&p, &PathBuf::from(format!("n{i}.md"))).expect("record");
        }
        let paths = read_recent(&p);
        assert_eq!(paths.len(), 10);
        assert_eq!(paths[0], Path::new("n3.md"));
        assert!(!paths[1..].contains(&paths[0]));
    }
}
