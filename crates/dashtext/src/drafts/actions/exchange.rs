//! Choose a destination for export and require a second explicit confirmation on import.
use std::rc::Rc;

use gpui_kit::PathPromptOptions;

use super::*;
use crate::automation::Collection;
use crate::drafts::tools;

pub(in crate::drafts) fn import(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Open an action collection".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let result: anyhow::Result<()> = async {
                let Some(path) = paths.await??.and_then(|mut paths| paths.pop()) else {
                    return Ok(());
                };
                let dir = Paths::actions()?;
                let collection = cx
                    .background_spawn(async move { Collection::read(&path) })
                    .await?;
                cx.update(|window, cx| review(collection, dir, window, cx))?;
                Ok(())
            }
            .await;
            if let Err(err) = result {
                _ = cx.update(|window, cx| {
                    window.push_notification(
                        Notification::error(format!("Couldn’t read collection ({err:#})")),
                        cx,
                    );
                });
            }
        })
        .detach();
}

fn review(collection: Collection, dir: PathBuf, window: &mut Window, cx: &mut App) {
    let collection = Rc::new(collection);
    let warning = "Only install files you trust. Actions can run local scripts, write files and send data online. Existing actions stay unchanged.";
    window.show_dialog(cx, move |dialog, _, _| {
        let collection = Rc::clone(&collection);
        let dir = dir.clone();
        dialog
            .title(format!("Import {} actions?", collection.len()))
            .child(automation::excerpt(&collection.names()))
            .child(warning)
            .footer(tools::buttons("Import"))
            .on_ok(move |_, window, cx| {
                let message = match collection.install(&dir) {
                    Ok(()) => Notification::success("Imported actions"),
                    Err(err) => Notification::error(format!("Couldn’t import actions ({err:#})")),
                };
                window.push_notification(message, cx);
                true
            })
    });
}

pub(in crate::drafts) fn export(window: &mut Window, cx: &mut App) {
    window.show_dialog(cx, |dialog, _, _| {
        dialog
            .title(tr("Export actions?"))
            .child(tr("The file includes saved AI instructions and any secrets in action definitions. Check it before sharing."))
            .footer(tools::buttons(tr("Choose Folder…")))
            .on_ok(|_, w, c| {
                w.defer(c, choose_folder);
                true
            })
    });
}

fn choose_folder(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Export actions here".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let result: anyhow::Result<Option<String>> = async {
                let Some(path) = paths.await??.and_then(|mut paths| paths.pop()) else {
                    return Ok(None);
                };
                cx.background_spawn(async move {
                    let collection = Collection::from_dir(&Paths::actions()?, None)?;
                    let name = chrono::Local::now()
                        .format("Dashtext-%Y%m%d-%H%M%S.actions.json")
                        .to_string();
                    collection.save(&path.join(&name))?;
                    Ok(Some(format!(
                        "Exported {} actions to {name}",
                        collection.len()
                    )))
                })
                .await
            }
            .await;
            _ = cx.update(|window, cx| {
                let message = match result {
                    Ok(Some(message)) => Notification::success(message),
                    Ok(None) => return,
                    Err(err) => Notification::error(format!("Couldn’t export actions ({err:#})")),
                };
                window.push_notification(message, cx);
            });
        })
        .detach();
}
