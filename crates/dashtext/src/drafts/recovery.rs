//! Review a verified snapshot before importing drafts or creating a separate library.
use std::path::PathBuf;
use std::rc::Rc;

use dashtext_core::ConflictPolicy;
use dashtext_core::Store;
use gpui_kit::App;
use gpui_kit::PathPromptOptions;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::select::Select;

use super::*;
use crate::i18n::tr;
use crate::paths::Paths;
use crate::snapshots;

pub(super) fn choose(window: &mut Window, cx: &mut App) {
    let files = Paths::resolve().and_then(|paths| snapshots::available(&paths));
    let files = files.unwrap_or_else(|e| {
        report(window, cx, tr("Couldn’t read automatic backups."), &e);
        Vec::new()
    });
    window.show_dialog(cx, move |dialog, _, _| {
        let rows = files.iter().rev().map(|path| {
            let path = path.clone();
            Button::new(SharedString::from(path.to_string_lossy().into_owned()))
                .ghost()
                .label(snapshots::label(&path))
                .on_click(move |_, w, c| inspect(path.clone(), w, c))
        });
        dialog
            .title(tr("Recover from backup"))
            .child(if files.is_empty() {
                tr("No automatic backups yet.")
            } else {
                tr("Select a backup to verify and preview.")
            })
            .child(
                v_flex()
                    .id("snapshots")
                    .max_h_48()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(
                Button::new("browse-backup")
                    .label(tr("Choose another backup…"))
                    .on_click(|_, w, c| browse(w, c)),
            )
    });
}

fn browse(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr("Choose a Dashtext backup").into()),
    });
    window
        .spawn(cx, async move |cx| {
            let result: anyhow::Result<_> =
                async { Ok(paths.await??.and_then(|mut paths| paths.pop())) }.await;
            _ = cx.update(|w, c| match result {
                Ok(Some(path)) => inspect(path, w, c),
                Ok(None) => {}
                Err(e) => report(w, c, tr("Couldn’t open the file chooser."), &e),
            });
        })
        .detach();
}

fn inspect(path: PathBuf, window: &mut Window, cx: &mut App) {
    window.close_dialog(cx);
    window
        .spawn(cx, async move |cx| {
            let source = path.clone();
            let result = cx
                .background_spawn(async move { Store::recovery_drafts(&source) })
                .await;
            _ = cx.update(|w, c| match result {
                Ok((info, drafts)) => review(path, info, drafts, w, c),
                Err(error) => w.push_notification(
                    Notification::error(format!("Backup verification failed ({error})")),
                    c,
                ),
            });
        })
        .detach();
}

fn review(
    path: PathBuf,
    info: dashtext_core::LibraryReport,
    drafts: Vec<dashtext_core::ImportDraft>,
    window: &mut Window,
    cx: &mut App,
) {
    let library = Library::global(cx);
    let summary = match library.read(cx).preview_import(&drafts) {
        Ok(summary) => summary,
        Err(e) => {
            report(window, cx, tr("Couldn’t compare the backup."), &e);
            return;
        }
    };
    let policy = tools::choice(
        vec![tr("Keep both versions"), tr("Skip conflicts")],
        0,
        window,
        cx,
    );
    let drafts = Rc::new(drafts);
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let description = tr(
        "Recover active drafts without overwriting local edits. Trash, revision history and settings stay in the backup.",
    );
    window.show_dialog(cx, move |dialog, _, _| {
        let library = library.clone();
        let selected = policy.clone();
        let drafts = Rc::clone(&drafts);
        let path = path.clone();
        dialog
            .title(tr("Verified backup"))
            .child(div().text_sm().truncate().child(name.clone()))
            .child(info.to_string())
            .child(description)
            .child(summary.to_string())
            .when(!summary.conflicts.is_empty(), |d| {
                d.child(Select::new(&policy))
            })
            .child(
                Button::new("restore-copy")
                    .label(tr("Save full library as a separate copy…"))
                    .on_click(move |_, w, c| save_copy(path.clone(), w, c)),
            )
            .footer(tools::buttons(tr("Recover drafts")))
            .on_ok(move |_, w, c| {
                let policy = if tools::selected(&selected, c) == 0 {
                    ConflictPolicy::KeepBoth
                } else {
                    ConflictPolicy::Skip
                };
                match library.update(c, |lib, c| lib.import(&drafts, policy, c)) {
                    Ok(n) => {
                        let message = format!("Recovered {n} drafts.");
                        w.push_notification(Notification::success(message), c);
                        true
                    }
                    Err(e) => {
                        report(w, c, tr("Couldn’t recover drafts."), &e);
                        false
                    }
                }
            })
    });
}

fn save_copy(source: PathBuf, window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("Save recovered library here").into()),
    });
    window
        .spawn(cx, async move |cx| {
            let result: anyhow::Result<_> = async {
                let Some(dir) = paths.await??.and_then(|mut p| p.pop()) else {
                    return Ok(None);
                };
                let name = chrono::Local::now()
                    .format("Dashtext-recovered-%Y%m%d-%H%M%S.db")
                    .to_string();
                let target = dir.join(&name);
                cx.background_spawn(async move { Store::backup_library(&source, &target) })
                    .await?;
                Ok(Some(name))
            }
            .await;
            _ = cx.update(|w, c| match result {
                Ok(Some(name)) => {
                    w.close_dialog(c);
                    w.push_notification(Notification::success(format!("Saved {name}")), c);
                }
                Ok(None) => {}
                Err(e) => report(w, c, tr("Couldn’t restore the separate copy."), &e),
            });
        })
        .detach();
}
