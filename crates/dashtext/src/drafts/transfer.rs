use dashtext_core::ConflictPolicy;
use dashtext_core::ImportDraft;
use gpui_kit::PathPromptOptions;
use gpui_kit::component::select::Select;

use super::*;
use crate::i18n::tr;

impl DraftsWindow {
    pub(super) fn backup(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, DraftEditor::save);
        if self.editor.read(cx).error().is_some() {
            window.push_notification(
                Notification::error(tr("Save your draft before backing up.")),
                cx,
            );
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("Save a library backup here").into()),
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
            prompt: Some(tr("Import Markdown folder").into()),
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
                    cx.update(|window, cx| review_import(library, drafts, window, cx))??;
                    Ok(None)
                }
                .await;
                _ = cx.update(|window, cx| finish(result, window, cx));
            })
            .detach();
    }

    pub(super) fn export_view(
        &self,
        frontmatter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, DraftEditor::save);
        if self.editor.read(cx).error().is_some() {
            window.push_notification(
                Notification::error(tr("Save the draft before exporting.")),
                cx,
            );
            return;
        }
        // The save event may still be queued. Apply it before snapshotting
        // the view so both the text and search membership are current.
        if let Some(draft) = self.current_draft(cx) {
            let sort = self.workspace.sort();
            self.list.update(cx, |list, cx| {
                list.delegate_mut().apply(draft, sort);
                cx.notify();
            });
        }
        let drafts = self.list.read(cx).delegate().visible_drafts();
        if drafts.is_empty() {
            window.push_notification(Notification::info(tr("No visible drafts to export.")), cx);
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                if frontmatter {
                    tr("Export with metadata, including source URLs")
                } else {
                    tr("Export visible drafts here")
                }
                .into(),
            ),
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
                    cx.background_spawn(async move {
                        if frontmatter {
                            dashtext_core::export_markdown_with_frontmatter(&target, &drafts)
                        } else {
                            dashtext_core::export_markdown(&target, &drafts)
                        }
                    })
                    .await?;
                    Ok(Some(format!("Exported {count} to {name}")))
                }
                .await;
                _ = cx.update(|window, cx| finish(result, window, cx));
            })
            .detach();
    }
}

fn review_import(
    library: Entity<Library>,
    drafts: Vec<ImportDraft>,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) -> anyhow::Result<()> {
    let summary = library.read(cx).preview_import(&drafts)?;
    if summary.new == 0 && summary.conflicts.is_empty() {
        window.push_notification(
            Notification::info(format!("Nothing to import. {summary}")),
            cx,
        );
        return Ok(());
    }
    let drafts = std::rc::Rc::new(drafts);
    let policy = tools::choice(
        vec![tr("Skip conflicting files"), tr("Keep both copies")],
        0,
        window,
        cx,
    );
    window.open_dialog(cx, move |dialog, _, _| {
        let library = library.clone();
        let conflicts = !summary.conflicts.is_empty();
        let policy = policy.clone();
        let drafts = std::rc::Rc::clone(&drafts);
        dialog
            .title(tr("Import Markdown"))
            .child(summary.to_string())
            .when(conflicts, |dialog| {
                dialog
                    .child(tr(
                        "Some files have the same ID as a local draft but different text.",
                    ))
                    .child(Select::new(&policy))
            })
            .child(tr("Existing drafts will stay unchanged."))
            .footer(tools::buttons(tr("Import")))
            .on_ok(move |_, window, cx| {
                let action = if !conflicts {
                    ConflictPolicy::Abort
                } else if tools::selected(&policy, cx) == 1 {
                    ConflictPolicy::KeepBoth
                } else {
                    ConflictPolicy::Skip
                };
                match library.update(cx, |library, cx| library.import(&drafts, action, cx)) {
                    Ok(count) => {
                        window.push_notification(
                            Notification::success(format!(
                                "Imported {count} of {} drafts",
                                drafts.len()
                            )),
                            cx,
                        );
                        true
                    }
                    Err(error) => {
                        report(window, cx, tr("Couldn’t import drafts."), &error);
                        false
                    }
                }
            })
    });
    Ok(())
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
