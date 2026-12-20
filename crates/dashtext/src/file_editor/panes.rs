use std::path::PathBuf;
use std::time::Duration;

use dashtext_core::markdown_file::MarkdownFile;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement as _;
use gpui_kit::SharedString;
use gpui_kit::Styled as _;
use gpui_kit::Window;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::Editor;
use gpui_kit::component::input::EditorState;
use gpui_kit::component::text::TextView;
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::v_flex;
use gpui_kit::div;
use gpui_kit::prelude::FluentBuilder as _;

use super::FileEditor;
use crate::i18n::tr;

pub(super) enum Pane {
    Preview(Entity<TextViewState>),
    Compare {
        copy: MarkdownFile,
        input: Entity<EditorState>,
        recovery: bool,
    },
}

impl FileEditor {
    pub(super) fn toggle_preview(&mut self, cx: &mut Context<Self>) {
        self.comparison = None;
        self.preview_update = None;
        self.pane = if matches!(self.pane, Some(Pane::Preview(_))) {
            None
        } else {
            let text = self.input.read(cx).value();
            Some(Pane::Preview(cx.new(|c| TextViewState::markdown(&text, c))))
        };
        cx.notify();
    }

    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        let Some(Pane::Preview(state)) = &self.pane else {
            return;
        };
        if self.input.read(cx).text().len() <= 32 * 1024 {
            self.preview_update = None;
            let text = self.input.read(cx).value();
            state.update(cx, |state, c| state.set_text(&text, c));
        } else {
            self.preview_update = Some(cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                _ = view.update(cx, |this, c| {
                    if let Some(Pane::Preview(state)) = &this.pane {
                        let text = this.input.read(c).value();
                        state.update(c, |state, c| state.set_text(&text, c));
                    }
                });
            }));
        }
    }

    pub(super) fn refresh_disk(&mut self, cx: &mut Context<Self>) {
        let Some(file) = &self.file else { return };
        let path = file.path().to_owned();
        self.disk_check = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_spawn(async move { MarkdownFile::open(&path) })
                .await;
            _ = view.update(cx, |this, c| {
                if let Some(file) = &this.file {
                    this.external = result.as_ref().ok() != Some(file);
                    if let Some(Pane::Compare {
                        copy,
                        recovery: false,
                        ..
                    }) = &this.pane
                        && result.as_ref().ok() != Some(copy)
                    {
                        this.pane = None;
                        this.error = Some(tr("Comparison changed. Review again.").into());
                    }
                    c.notify();
                }
            });
        }));
    }

    pub(super) fn compare(
        &mut self,
        snapshot: Option<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = &self.file else { return };
        let recovery = snapshot.is_some();
        let path = snapshot.unwrap_or_else(|| file.path().to_owned());
        self.preview_update = None;
        // While the new copy is being read, never offer to apply an earlier one.
        self.pane = None;
        self.error = None;
        if !recovery {
            self.disk_check = None;
        }
        cx.notify();
        self.comparison = Some(w.spawn(cx, {
            let view = cx.weak_entity();
            async move |cx| {
                let result = cx
                    .background_spawn(async move { MarkdownFile::open(&path) })
                    .await;
                _ = cx.update(|w, c| {
                    _ = view.update(c, |this, c| {
                        match result {
                            Err(error) => this.error = Some(error.to_string()),
                            Ok(copy) => {
                                if !recovery {
                                    this.external = this.file.as_ref() != Some(&copy);
                                }
                                let input = c.new(|c| {
                                    let mut editor = EditorState::new(w, c)
                                        .soft_wrap(true)
                                        .line_number(false)
                                        .folding(false);
                                    editor.set_value(copy.text().replace("\r\n", "\n"), w, c);
                                    editor
                                });
                                this.pane = Some(Pane::Compare {
                                    copy,
                                    input,
                                    recovery,
                                });
                            }
                        }
                        c.notify();
                    });
                });
            }
        }));
    }

    fn apply_copy(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.file.is_none() {
            return;
        }
        let Some(Pane::Compare { copy, recovery, .. }) = self.pane.take() else {
            return;
        };
        let text: SharedString = copy.text().replace("\r\n", "\n").into();
        if !recovery {
            self.disk_check = None;
            self.external = false;
            self.saved = text.clone();
            self.file = Some(copy);
        }
        self.error = None;
        self.input.update(cx, |state, c| {
            // One undoable edit. Recovery never writes until the user saves.
            state.set_selected_range(0..state.text().len(), c);
            state.replace(text, w, c);
            state.focus(w, c);
        });
        cx.notify();
    }

    pub(super) fn content(&self, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .min_h_0()
            .flex_1()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .child(Editor::new(&self.input).appearance(false).h_full().p_4()),
            )
            .when_some(self.pane.as_ref(), |row, pane| {
                let side = v_flex()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .border_l_1()
                    .border_color(cx.theme().border);
                row.child(match pane {
                    Pane::Preview(state) => side
                        .p_4()
                        .child(TextView::new(state).selectable(true).scrollable(true)),
                    Pane::Compare {
                        input, recovery, ..
                    } => side
                        .child(
                            h_flex()
                                .p_2()
                                .gap_1()
                                .flex_wrap()
                                .child(
                                    Button::new("apply-copy")
                                        .small()
                                        .disabled(self.file.is_none())
                                        .label(if *recovery {
                                            tr("Restore to editor")
                                        } else {
                                            tr("Reload from disk")
                                        })
                                        .on_click(
                                            cx.listener(|this, _, w, c| this.apply_copy(w, c)),
                                        ),
                                )
                                .child(
                                    Button::new("close-pane")
                                        .small()
                                        .ghost()
                                        .label(tr("Cancel"))
                                        .on_click(cx.listener(|this, _, _, c| {
                                            this.pane = None;
                                            c.notify();
                                        })),
                                ),
                        )
                        .child(
                            div().min_h_0().flex_1().child(
                                Editor::new(input)
                                    .readonly(true)
                                    .appearance(false)
                                    .h_full()
                                    .p_4(),
                            ),
                        ),
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn preview_and_compare_keep_changes_local_until_save(cx: &mut TestAppContext) {
        let root = test_support::init(cx, &[]);
        let p = root.path().join("file.md");
        let recovery = root.path().join("recovery");
        fs::write(&p, "Old").expect("seed");
        let mut file = MarkdownFile::open(&p).expect("open");
        let snapshot = file
            .save_with_snapshot("New", &recovery)
            .expect("save")
            .expect("backup");
        let (handle, view) = test_support::open(cx, |w, c| {
            c.new(|cx| FileEditor::new(file, recovery, w, cx))
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, c| {
            w.press("secondary-p", c);
            w.input("text", c);
        })
        .expect("preview");
        cx.run_until_parked();
        fs::write(&p, "Outside").expect("peer");
        cx.update_window(handle.into(), |_, w, c| {
            view.update(c, |editor, c| {
                let Some(Pane::Preview(state)) = &editor.pane else {
                    panic!("expected preview")
                };
                assert_eq!(
                    state.read(c).rendered_text().source(),
                    editor.input.read(c).value().as_ref()
                );
                editor.refresh_disk(c);
                editor.compare(None, w, c);
            });
        })
        .expect("compare");
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, c| {
            view.update(c, |editor, c| {
                assert!(editor.external);
                assert!(editor.input.read(c).value().contains("text"));
                editor.apply_copy(w, c);
                assert_eq!(editor.input.read(c).value().as_ref(), "Outside");
                assert!(editor.can_close(w, c));
                editor.compare(Some(snapshot), w, c);
            });
        })
        .expect("reload");
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, c| {
            view.update(c, |editor, c| {
                editor.apply_copy(w, c);
                assert_eq!(editor.input.read(c).value().as_ref(), "Old");
                assert!(!editor.can_close(w, c));
            });
        })
        .expect("restore");
        assert_eq!(fs::read_to_string(p).expect("disk"), "Outside");
    }
}
