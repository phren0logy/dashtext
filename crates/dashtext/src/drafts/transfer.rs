use gpui_kit::PathPromptOptions;

use super::*;

impl DraftsWindow {
    pub(super) fn backup(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, DraftEditor::save);
        if self.editor.read(cx).error().is_some() {
            window.push_notification(
                Notification::error("Save your draft before backing up."),
                cx,
            );
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Save a library backup here".into()),
        });
        window
            .spawn(cx, async move |cx| {
                let result: anyhow::Result<_> = async {
                    let Some(dir) = paths.await??.and_then(|mut paths| paths.pop()) else {
                        return Ok(None);
                    };
                    let name = chrono::Local::now()
                        .format("Dashtext-%Y%m%d-%H%M%S.db")
                        .to_string();
                    let target = dir.join(&name);
                    let source = crate::paths::Paths::resolve()?.library();
                    let report = cx
                        .background_spawn(async move {
                            dashtext_core::Store::backup_library(&source, &target)
                        })
                        .await?;
                    Ok(Some(format!("Saved {name} with {report}")))
                }
                .await;
                _ = cx.update(|window, cx| finish(result, window, cx));
            })
            .detach();
    }

    pub(super) fn import_folder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Import Markdown folder".into()),
        });
        let library = self.library.clone();
        window
            .spawn(cx, async move |cx| {
                let result: anyhow::Result<_> = async {
                    let Some(path) = paths.await??.and_then(|mut paths| paths.pop()) else {
                        return Ok(None);
                    };
                    let drafts = cx
                        .background_spawn(async move { dashtext_core::read_markdown(&path) })
                        .await?;
                    let count = cx.update(|_, cx| {
                        library.update(cx, |library, cx| library.import(&drafts, cx))
                    })??;
                    Ok(Some(format!("Imported {count} of {} drafts", drafts.len())))
                }
                .await;
                _ = cx.update(|window, cx| finish(result, window, cx));
            })
            .detach();
    }

    pub(super) fn export_view(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, DraftEditor::save);
        if self.editor.read(cx).error().is_some() {
            window.push_notification(Notification::error("Save the draft before exporting."), cx);
            return;
        }
        let drafts = self.list.read(cx).delegate().visible_drafts();
        if drafts.is_empty() {
            window.push_notification(Notification::info("No visible drafts to export."), cx);
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export visible drafts here".into()),
        });
        window
            .spawn(cx, async move |cx| {
                let result: anyhow::Result<_> = async {
                    let Some(path) = paths.await??.and_then(|mut paths| paths.pop()) else {
                        return Ok(None);
                    };
                    let count = drafts.len();
                    let name = chrono::Local::now()
                        .format("Dashtext-%Y%m%d-%H%M%S")
                        .to_string();
                    let target = path.join(&name);
                    cx.background_spawn(
                        async move { dashtext_core::export_markdown(&target, &drafts) },
                    )
                    .await?;
                    Ok(Some(format!("Exported {count} drafts to {name}")))
                }
                .await;
                _ = cx.update(|window, cx| finish(result, window, cx));
            })
            .detach();
    }
}

fn finish(result: anyhow::Result<Option<String>>, window: &mut Window, cx: &mut gpui_kit::App) {
    match result {
        Ok(Some(message)) => window.push_notification(Notification::success(message), cx),
        Ok(None) => {}
        Err(error) => window.push_notification(
            Notification::error(format!("File operation failed ({error})")),
            cx,
        ),
    }
}
