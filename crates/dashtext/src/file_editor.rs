//! Standalone Markdown editing. Never create a library draft or autosave a file.
mod history;
mod panes;
pub(crate) mod preview;
use std::path::PathBuf;

use dashtext_core::markdown_file::MarkdownFile;
use dashtext_core::markdown_file::section_at;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::Focusable as _;
use gpui_kit::InteractiveElement as _;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement as _;
use gpui_kit::PathPromptOptions;
use gpui_kit::Render;
use gpui_kit::SharedString;
use gpui_kit::Styled as _;
use gpui_kit::Subscription;
use gpui_kit::Task;
use gpui_kit::Window;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::TitleBar;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::EditorState;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::v_flex;
use gpui_kit::div;
use gpui_kit::prelude::FluentBuilder as _;
pub(crate) use history::recent;
use panes::Pane;

use crate::commands;
use crate::i18n::tr;
use crate::notices::Notification;

pub(crate) fn choose(_: &commands::OpenMarkdown, window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr("Open Markdown…").into()),
    });
    window
        .spawn(cx, async move |cx| {
            let result: anyhow::Result<()> = async {
                let Some(path) = paths.await??.and_then(|mut paths| paths.pop()) else {
                    return Ok(());
                };
                let file = cx
                    .background_spawn(async move { MarkdownFile::open(&path) })
                    .await?;
                cx.update(|_, cx| crate::app::open_markdown(file, cx))?
                    .await
            }
            .await;
            if let Err(error) = result {
                _ = cx.update(|w, c| {
                    w.push_notification(
                        Notification::error(format!("{} {error}", tr("Couldn’t open Markdown."))),
                        c,
                    );
                });
            }
        })
        .detach();
}

pub(crate) struct FileEditor {
    /// Held by the background task during a save. Closing is blocked until it returns.
    file: Option<MarkdownFile>,
    recovery: PathBuf,
    input: Entity<EditorState>,
    saved: SharedString,
    title: SharedString,
    confirm_close: bool,
    error: Option<String>,
    pane: Option<Pane>,
    external: bool,
    preview: Option<preview::MarkdownPreview>,
    _scroll: Subscription,
    preview_update: Option<Task<()>>,
    preview_checkpoint: Option<Task<()>>,
    comparison: Option<Task<()>>,
    disk_check: Option<Task<()>>,
    _activation: Subscription,
    _changes: Subscription,
}

impl FileEditor {
    pub(crate) fn new(
        file: MarkdownFile,
        recovery: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title: SharedString = file.path().display().to_string().into();
        window.set_window_title(&title);
        let saved: SharedString = file.text().replace("\r\n", "\n").into();
        let input = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .auto_close(false)
                .folding(false)
                .line_number(false)
                .soft_wrap(true)
        });
        input.update(cx, |state, c| state.set_value(saved.clone(), window, c));
        let focus = input.focus_handle(cx);
        window.defer(cx, move |w, c| focus.focus(w, c));
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |w, c| {
            view.update(c, |this, c| this.can_close(w, c))
                .unwrap_or(true)
        });
        let changes = cx.subscribe(&input, |this, _, event, c| {
            if matches!(event, InputEvent::Change) {
                this.confirm_close = false;
                this.changed(c);
                c.notify();
            }
        });
        history::remember(file.path());
        let activation = cx.observe_window_activation(window, |this, w, c| {
            if w.is_window_active() {
                this.refresh_disk(c);
            }
        });
        Self {
            pane: None,
            external: false,
            preview: None,
            _scroll: cx.observe(&input, |this, input, c| {
                if let Some(preview) = this.preview.as_mut().filter(|p| p.visible) {
                    preview.follow(&input, false, c);
                }
            }),
            preview_checkpoint: None,
            preview_update: None,
            comparison: None,
            disk_check: None,
            _activation: activation,
            file: Some(file),
            recovery,
            saved,
            title,
            input,
            error: None,
            confirm_close: false,
            _changes: changes,
        }
    }

    #[cfg(test)]
    pub(crate) fn awaiting_discard(&self) -> bool {
        self.confirm_close
    }

    pub(crate) fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.file.is_some() && self.input.read(cx).value() == self.saved {
            return true;
        }
        window.activate_window();
        self.confirm_close = self.file.is_some();
        cx.notify();
        false
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_close(window, cx) {
            window.remove_window();
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value();
        if text == self.saved {
            return;
        }
        let Some(mut file) = self.file.take() else {
            return;
        };
        self.confirm_close = false;
        self.comparison = None;
        self.disk_check = None;
        self.error = None;
        cx.notify();
        let recovery = self.recovery.clone();
        cx.spawn(async move |this, cx| {
            let (file, text, result) = cx
                .background_spawn(async move {
                    let result = file.save_editor_text(&text, &recovery);
                    (file, text, result)
                })
                .await;
            _ = this.update(cx, |this, c| {
                this.file = Some(file);
                match result {
                    Ok(()) => {
                        this.saved = text;
                        this.external = false;
                        if matches!(this.pane, Some(Pane::Compare { .. })) {
                            this.close_pane(c);
                        }
                    }
                    Err(error) => {
                        this.refresh_disk(c);
                        this.error = Some(format!(
                            "{} {error}",
                            tr("Couldn’t save. Your edits are still here.")
                        ));
                    }
                }
                c.notify();
            });
        })
        .detach();
    }
    fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.file.take() else { return };
        let Some(parent) = file.path().parent() else {
            self.file = Some(file);
            return;
        };
        let path = cx.prompt_for_new_path(parent, Some("Copy.md"));
        self.comparison = None;
        self.disk_check = None;
        self.confirm_close = false;
        cx.notify();
        let text = self.input.read(cx).value();
        cx.spawn_in(window, async move |view, cx| {
            let (file, result) = cx
                .background_spawn({
                    let text = text.clone();
                    async move {
                        let result: anyhow::Result<Option<MarkdownFile>> = async {
                            let Some(mut dest) = path.await?? else {
                                return Ok(None);
                            };
                            if dest.extension().is_none() {
                                dest.set_extension("md");
                            }
                            file.save_as(&dest, &text).map(Some)
                        }
                        .await;
                        (file, result)
                    }
                })
                .await;
            _ = cx.update(|w, c| {
                view.update(c, |this, c| {
                    this.file = Some(file);
                    match result {
                        Ok(Some(copy)) => {
                            this.title = copy.path().display().to_string().into();
                            w.set_window_title(&this.title);
                            history::remember(copy.path());
                            this.file = Some(copy);
                            this.saved = text;
                            this.comparison = None;
                            this.preview_update = None;
                            this.preview_checkpoint = None;
                            this.preview = None;
                            this.close_pane(c);
                            this.external = false;
                            this.error = None;
                        }
                        Ok(None) => {}
                        Err(error) => {
                            this.error = Some(
                                name_taken(&error).map_or_else(|| error.to_string(), str::to_owned),
                            );
                        }
                    }
                    c.notify();
                })
            });
        })
        .detach();
    }

    fn find(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, c| {
            input.focus(w, c);
            input.set_searchable(true, c);
            input.open_search(true, c);
            input.set_searchable(false, c);
        });
    }
    fn toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .p_1()
            .gap_1()
            .flex_wrap()
            .child(
                Button::new("file-preview")
                    .small()
                    .ghost()
                    .label(tr("Markdown Preview"))
                    .on_click(cx.listener(|this, _, w, c| this.toggle_preview(w, c))),
            )
            .child(
                Button::new("file-outline")
                    .small()
                    .ghost()
                    .label(tr("Outline"))
                    .on_click(
                        cx.listener(|this, _, w, c| crate::drafts::open_outline(&this.input, w, c)),
                    ),
            )
            .child(
                Button::new("file-find")
                    .small()
                    .ghost()
                    .label(tr("Find and Replace"))
                    .on_click(cx.listener(|this, _, w, c| this.find(w, c))),
            )
            .child(
                Button::new("file-compare")
                    .small()
                    .ghost()
                    .label(tr("Compare"))
                    .disabled(self.file.is_none())
                    .on_click(cx.listener(|this, _, w, c| this.compare(None, w, c))),
            )
            .child(
                Button::new("file-history")
                    .small()
                    .ghost()
                    .label(tr("File History"))
                    .disabled(self.file.is_none())
                    .on_click(cx.listener(|this, _, w, c| this.history(w, c))),
            )
            .child(
                Button::new("file-save-as")
                    .small()
                    .ghost()
                    .label(tr("Save As…"))
                    .disabled(self.file.is_none())
                    .on_click(cx.listener(|this, _, w, c| this.save_as(w, c))),
            )
    }
}

pub(crate) fn select_section(input: &Entity<EditorState>, w: &mut Window, cx: &mut App) {
    let state = input.read(cx);
    let input = input.downgrade();
    let focus = state.focus_handle(cx);
    let selection = state.selected_range();
    let source = state.text().clone();
    focus.focus(w, cx);
    w.spawn(cx, async move |cx| {
        let offset = selection.start;
        let (source, range) = cx
            .background_spawn(async move {
                let range = section_at(&source.to_string(), offset);
                (source, range)
            })
            .await;
        _ = cx.update(|w, c| {
            let Some(input) = input.upgrade() else { return };
            let state = input.read(c);
            if state.selected_range() != selection
                || !state.focus_handle(c).is_focused(w)
                || state.text() != &source
            {
                return;
            }
            if let Some(range) = range {
                input.update(c, |state, c| state.set_selected_range(range, c));
            } else {
                w.push_notification(Notification::info(tr("No Markdown section here.")), c);
            }
        });
    })
    .detach();
}

impl Render for FileEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let saving = self.file.is_none();
        let dirty = self.input.read(cx).text() != self.saved.as_str();
        let status = if saving {
            tr("Saving…")
        } else if dirty {
            tr("Unsaved changes")
        } else {
            tr("Saved")
        };
        let root = v_flex();
        #[cfg(target_os = "macos")]
        let root = crate::menus::panel::guard_library(root);
        root.size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .key_context("MarkdownFile")
            .on_action(choose)
            .on_action(recent)
            .on_action(cx.listener(|this, _: &commands::SectionHandoff, w, c| {
                crate::section_handoff::open(&this.input, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::ToggleSplitPreview, w, c| {
                this.toggle_preview(w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::FindReplace, w, c| this.find(w, c)))
            .on_action(cx.listener(|this, _: &commands::PreviousHeading, w, c| {
                crate::drafts::jump_heading(&this.input, false, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::NextHeading, w, c| {
                crate::drafts::jump_heading(&this.input, true, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::DraftOutline, w, c| {
                crate::drafts::open_outline(&this.input, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::SelectSection, w, c| {
                select_section(&this.input, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::CloseWindow, w, c| this.close(w, c)))
            .on_action(cx.listener(|this, _: &commands::SaveMarkdown, _, c| this.save(c)))
            .when(cfg!(target_os = "linux"), |el| {
                el.child(
                    TitleBar::new()
                        .on_close_window(cx.listener(|this, _, w, c| this.close(w, c)))
                        .child(div().text_sm().truncate().child(self.title.clone())),
                )
            })
            .child(self.toolbar(cx))
            .when(self.external, |el| {
                el.child(
                    LiveRegion::new(
                        "file-changed",
                        tr("File changed or unavailable. Compare before saving."),
                    )
                    .px_2()
                    .text_sm()
                    .text_color(cx.theme().danger),
                )
            })
            .child(self.content(cx))
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    LiveRegion::new("file-error", error)
                        .assertive()
                        .px_4()
                        .text_sm()
                        .text_color(cx.theme().danger),
                )
            })
            .child(self.footer(saving, dirty, status, cx))
    }
}

impl FileEditor {
    fn footer(
        &self,
        saving: bool,
        dirty: bool,
        status: &'static str,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .p_2()
            .gap_2()
            .text_sm()
            .flex_wrap()
            .child(div().flex_1().child(status))
            .when(!self.confirm_close, |bar| {
                bar.child(
                    Button::new("section-actions")
                        .small()
                        .ghost()
                        .label(tr("Section Actions…"))
                        .on_click(cx.listener(|this, _, w, c| {
                            crate::section_handoff::open(&this.input, w, c);
                        })),
                )
            })
            .when(self.confirm_close, |bar| {
                bar.child(
                    Button::new("cancel")
                        .small()
                        .ghost()
                        .label(tr("Cancel"))
                        .on_click(cx.listener(|this, _, _, c| {
                            this.confirm_close = false;
                            c.notify();
                        })),
                )
                .child(
                    Button::new("discard")
                        .small()
                        .label(tr("Discard and Close"))
                        .on_click(cx.listener(|this, _, w, _| {
                            if this.confirm_close && this.file.is_some() {
                                w.remove_window();
                            }
                        })),
                )
            })
            .when(!self.confirm_close, |bar| {
                bar.child(
                    Button::new("select-section")
                        .small()
                        .ghost()
                        .label(tr("Select Section"))
                        .on_click(cx.listener(|this, _, w, c| select_section(&this.input, w, c))),
                )
            })
            .child(
                Button::new("save-file")
                    .small()
                    .primary()
                    .label(tr("Save"))
                    .disabled(saving || !dirty)
                    .on_click(cx.listener(|this, _, _, c| this.save(c))),
            )
    }
}

/// The system save window may offer to replace a file. Dashtext never does, so
/// say that instead of showing a plain save error.
pub(crate) fn name_taken(error: &anyhow::Error) -> Option<&'static str> {
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|err| err.kind() == std::io::ErrorKind::AlreadyExists)
        .then(|| tr("Dashtext doesn’t replace existing files here. The existing file is unchanged. Choose another name."))
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn a_pending_section_request_cannot_move_a_new_caret(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &[]);
        let path = dir.path().join("test.md");
        std::fs::write(&path, "# One\nFirst\n# Two\nSecond").expect("write");
        let file = MarkdownFile::open(&path).expect("open");
        let (handle, view) = test_support::open(cx, |w, c| {
            c.new(|cx| FileEditor::new(file, dir.path().join("recovery"), w, cx))
        });
        cx.update_window(handle.into(), |_, w, c| {
            view.update(c, |editor, c| {
                select_section(&editor.input, w, c);
                editor
                    .input
                    .update(c, |state, c| state.set_selected_range(15..15, c));
            });
        })
        .expect("move caret");
        cx.run_until_parked();
        assert_eq!(
            cx.update(|c| view.read(c).input.read(c).selected_range()),
            15..15
        );
    }

    #[gpui_kit::test]
    fn save_as_explains_that_it_never_replaces_a_file(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = test_support::init(cx, &[]);
        let path = dir.path().join("note.md");
        let taken = dir.path().join("taken.md");
        std::fs::write(&path, "Mine").expect("write");
        std::fs::write(&taken, "Theirs").expect("write");
        let file = MarkdownFile::open(&path).expect("open");
        let (handle, view) = test_support::open(cx, |w, c| {
            c.new(|cx| FileEditor::new(file, dir.path().join("recovery"), w, cx))
        });
        let mut save_as = |name: &str| {
            cx.update_window(handle.into(), |_, w, c| {
                view.update(c, |editor, c| editor.save_as(w, c));
            })
            .expect("save as");
            cx.simulate_new_path_selection(|_| Some(dir.path().join(name)));
            cx.run_until_parked();
            cx.update(|c| view.read(c).error.clone())
        };
        // Dashtext adds the extension, so the system window cannot warn first.
        for name in ["taken.md", "taken"] {
            let error = save_as(name).expect("refused");
            assert!(error.starts_with("Dashtext doesn’t replace"), "{error}");
        }
        let error = save_as("missing/new.md").expect("no such folder");
        assert!(!error.starts_with("Dashtext doesn’t replace"), "{error}");
        assert_eq!(save_as("new.md"), None);
        for (name, text) in [
            ("note.md", "Mine"),
            ("taken.md", "Theirs"),
            ("new.md", "Mine"),
        ] {
            assert_eq!(
                std::fs::read_to_string(dir.path().join(name)).expect("read"),
                text
            );
        }
    }

    #[gpui_kit::test]
    fn explicit_save_keeps_files_separate_and_rejects_external_changes(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &[]);
        let path = dir.path().join("note.md");
        std::fs::write(&path, "# One\r\nFirst\r\n# Two\r\nSecond\r\n").expect("write");
        let file = MarkdownFile::open(&path).expect("open");
        let (handle, view) = test_support::open(cx, |w, c| {
            c.new(|cx| FileEditor::new(file, dir.path().join("recovery"), w, cx))
        });
        cx.update_window(handle.into(), |_, w, c| {
            view.update(c, |editor, c| {
                assert!(editor.can_close(w, c));
                editor
                    .input
                    .update(c, |state, c| state.set_selected_range(15..15, c));
                select_section(&editor.input, w, c);
            });
        })
        .expect("request section");
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, c| {
            view.update(c, |editor, c| {
                let input = editor.input.read(c);
                assert!(input.value()[input.selected_range()].contains("Second"));
            });
            w.input("new section", c);
            w.press("secondary-w", c);
        })
        .expect("edit");
        cx.run_until_parked();
        assert_eq!(cx.update(|c| c.windows().len()), 1);
        assert_eq!(
            std::fs::read_to_string(&path).expect("unchanged"),
            "# One\r\nFirst\r\n# Two\r\nSecond\r\n"
        );
        cx.update_window(handle.into(), |_, w, c| {
            w.press("secondary-s", c);
        })
        .expect("save");
        cx.run_until_parked();
        let saved = std::fs::read_to_string(&path).expect("saved");
        assert!(saved.starts_with("# One\r\nFirst\r\n"));
        assert!(saved.contains("new section"));
        std::fs::write(&path, "External").expect("concurrent edit");
        cx.update_window(handle.into(), |_, w, c| {
            w.input("more", c);
            w.press("secondary-s", c);
        })
        .expect("stale save");
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, c| {
            view.update(c, |editor, c| {
                assert!(editor.error.is_some());
                assert!(editor.input.read(c).value().contains("more"));
                assert!(!editor.can_close(w, c));
                assert!(editor.confirm_close);
            });
        })
        .expect("still open");
        assert_eq!(std::fs::read_to_string(path).expect("external"), "External");
        assert!(test_support::contents(cx, dashtext_core::Scope::Inbox).is_empty());
    }
}
