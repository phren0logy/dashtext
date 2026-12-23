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
use super::preview::LIVE_UPDATE_LIMIT;
use super::preview::MarkdownPreview;
use super::preview::preserve_position;
use crate::changes::Comparison;
use crate::i18n::tr;

pub(super) enum Pane {
    Preview(Entity<TextViewState>),
    Compare {
        copy: MarkdownFile,
        input: Entity<EditorState>,
        recovery: bool,
        comparison: Entity<Comparison>,
    },
}

impl FileEditor {
    pub(super) fn toggle_preview(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.comparison = None;
        self.preview_update = None;
        self.preview_checkpoint = None;
        if let Some(preview) = self.preview.as_mut().filter(|p| p.visible) {
            preview.hide();
            self.close_pane(cx);
        } else {
            self.close_pane(cx);
            self.update_preview(cx);
        }
        preserve_position(&self.input, |_| (), (), w, cx);
    }

    fn update_preview(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value();
        self.pane = Some(Pane::Preview(MarkdownPreview::open(
            &mut self.preview,
            &self.input,
            text,
            cx,
        )));
        cx.notify();
    }

    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        if let Some(Pane::Compare { comparison, .. }) = &self.pane {
            comparison.update(cx, |c, cx| c.refresh(Duration::from_millis(250), cx));
        }
        if !matches!(self.pane, Some(Pane::Preview(_))) {
            return;
        }
        if self.input.read(cx).text().len() <= LIVE_UPDATE_LIMIT {
            self.preview_update = None;
            self.preview_checkpoint = None;
            self.update_preview(cx);
        } else {
            let schedule = |delay, cx: &mut Context<Self>| {
                cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(delay).await;
                    _ = view.update(cx, |this, c| {
                        this.preview_update = None;
                        this.preview_checkpoint = None;
                        this.update_preview(c);
                    });
                })
            };
            self.preview_update = Some(schedule(Duration::from_millis(400), cx));
            if self.preview_checkpoint.is_none() {
                self.preview_checkpoint = Some(schedule(Duration::from_secs(2), cx));
            }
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
                        this.close_pane(c);
                        this.error = Some(tr("Comparison changed. Review again.").into());
                    }
                    c.notify();
                }
            });
        }));
    }

    pub(super) fn close_pane(&mut self, cx: &mut Context<Self>) {
        if let Some(Pane::Compare { comparison, .. }) = self.pane.take() {
            comparison.update(cx, Comparison::clear);
        }
        cx.notify();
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
        self.preview_checkpoint = None;
        self.preview = None;
        // While the new copy is being read, never offer to apply an earlier one.
        self.close_pane(cx);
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
                                let mine = this.input.clone();
                                let comparison =
                                    c.new(|c| Comparison::new(input.clone(), mine, false, c));
                                this.pane = Some(Pane::Compare {
                                    copy,
                                    input,
                                    recovery,
                                    comparison,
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
        let Some(Pane::Compare {
            copy,
            recovery,
            comparison,
            ..
        }) = self.pane.take()
        else {
            return;
        };
        comparison.update(cx, Comparison::clear);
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
                        input,
                        recovery,
                        comparison,
                        ..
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
                                            this.close_pane(c);
                                        })),
                                ),
                        )
                        .child(div().px_2().child(comparison.clone()))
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
                let source = match &editor.pane {
                    Some(Pane::Preview(state)) => {
                        Some(state.read(c).rendered_text().source().to_owned())
                    }
                    _ => None,
                };
                assert_eq!(
                    source.as_deref(),
                    Some(editor.input.read(c).value().as_ref())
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
                let comparison = match &editor.pane {
                    Some(Pane::Compare { comparison, .. }) => Some(comparison.clone()),
                    _ => None,
                }
                .expect("comparison");
                assert_ne!(comparison.read(c).marked(c), [0, 0]);
                comparison.update(c, |shown, c| shown.step(true, c));
                assert!(editor.input.read(c).value().contains("text"));
                editor.apply_copy(w, c);
                assert_eq!(editor.input.read(c).value().as_ref(), "Outside");
                assert_eq!(comparison.read(c).marked(c), [0, 0]);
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

    fn scroll_source(
        view: &gpui_kit::Entity<FileEditor>,
        w: &mut gpui_kit::Window,
        c: &mut gpui_kit::App,
    ) {
        use gpui_kit::InputEvent as _;
        use gpui_kit::ScrollDelta;
        use gpui_kit::ScrollEvent;
        use gpui_kit::point;
        let input = view.read(c).input.read(c);
        let position = input.input_bounds().center();
        let dy = -input.line_height().expect("height") * 160.;
        w.simulate_mouse_move(position, c);
        w.dispatch_event(
            ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(gpui_kit::Pixels::default(), dy)),
                ..ScrollEvent::default()
            }
            .to_platform_input(),
            c,
        );
    }

    #[gpui_kit::test]
    fn preview_toggle_anchors_inside_a_screen_spanning_paragraph(cx: &mut TestAppContext) {
        let root = test_support::init(cx, &[]);
        let p = root.path().join("long.md");
        let source = "Weather café 🍵 over the mountains. ".repeat(440);
        fs::write(&p, &source).expect("write");
        let file = MarkdownFile::open(&p).expect("open");
        let (handle, view) = test_support::open(cx, |w, c| {
            c.new(|cx| FileEditor::new(file, root.path().join("recovery"), w, cx))
        });
        let draw = |cx: &mut TestAppContext| {
            for _ in 0..4 {
                cx.run_until_parked();
                cx.update_window(handle.into(), |_, w, c| {
                    w.simulate_next_frame(c);
                    w.render_frame(c);
                })
                .expect("frame");
            }
        };
        draw(cx);
        cx.update(|c| {
            view.read(c).input.clone().update(c, |i, c| {
                let mut offset = i.scroll_offset();
                offset.y = -i.line_height().expect("height") * 48.;
                i.set_scroll_offset(offset, c);
            });
        });
        draw(cx);
        let anchor = cx.update(|c| {
            let i = view.read(c).input.read(c);
            super::super::preview::wrapped_anchor(i, 0, i.input_bounds().origin.y)
        });
        assert!(anchor > 100 && anchor < source.len() && source.is_char_boundary(anchor));
        for _ in 0..2 {
            cx.update_window(handle.into(), |_, w, c| w.press("secondary-p", c))
                .expect("toggle");
            draw(cx);
            cx.update(|c| {
                let i = view.read(c).input.read(c);
                let bounds = i.range_to_bounds(&(anchor..anchor)).expect("paragraph");
                let delta = bounds.origin.y - i.input_bounds().origin.y;
                assert!(
                    delta.abs() <= i.line_height().expect("height"),
                    "shift: {delta:?}"
                );
            });
        }
    }

    #[gpui_kit::test]
    fn standalone_preview_follows_the_source_and_reuses_its_parse(cx: &mut TestAppContext) {
        let root = test_support::init(cx, &[]);
        let p = root.path().join("file.md");
        let source =
            "# Café\n\nA paragraph of Markdown about the weather and the seasons.\n\n".repeat(510);
        assert!(source.len() > LIVE_UPDATE_LIMIT);
        fs::write(&p, &source).expect("write");
        let file = MarkdownFile::open(&p).expect("open");
        let (handle, view) = test_support::open(cx, |w, c| {
            c.new(|cx| FileEditor::new(file, root.path().join("recovery"), w, cx))
        });
        let draw = |cx: &mut TestAppContext| {
            for _ in 0..4 {
                cx.run_until_parked();
                cx.update_window(handle.into(), |_, w, c| {
                    w.simulate_next_frame(c);
                    w.render_frame(c);
                })
                .expect("frame");
            }
        };
        let press = |cx: &mut TestAppContext, key: &str| {
            cx.update_window(handle.into(), |_, w, c| w.press(key, c))
                .expect("press");
            draw(cx);
        };
        draw(cx);
        cx.update(|c| {
            view.read(c).input.clone().update(c, |i, c| {
                let mut offset = i.scroll_offset();
                offset.y = -i.line_height().expect("height") * 185.;
                i.set_scroll_offset(offset, c);
            });
        });
        draw(cx);
        let row = |cx: &mut TestAppContext| {
            cx.update(|c| {
                view.read(c)
                    .input
                    .read(c)
                    .visible_row_range()
                    .expect("viewport")
                    .start
            })
        };
        let reading = row(cx);
        assert!(reading > 0);
        press(cx, "secondary-p");
        assert!(reading.abs_diff(row(cx)) <= 1);
        cx.executor().advance_clock(Duration::from_millis(100));
        draw(cx);
        let preview_state = |cx: &mut TestAppContext| {
            cx.update(|c| {
                view.read(c)
                    .preview
                    .as_ref()
                    .expect("preview")
                    .state
                    .clone()
            })
        };
        let state = preview_state(cx);
        let top = |cx: &mut TestAppContext| {
            cx.update(|c| state.read(c).list_state().logical_scroll_top().item_ix)
        };
        let first = top(cx);
        assert!(first > 0, "preview did not follow the source");
        cx.update_window(handle.into(), |_, w, c| scroll_source(&view, w, c))
            .expect("scroll");
        draw(cx);
        cx.executor().advance_clock(Duration::from_millis(100));
        draw(cx);
        let second = top(cx);
        assert!(second > first, "scroll should move the preview");
        cx.update_window(handle.into(), |_, w, c| scroll_source(&view, w, c))
            .expect("scroll before hiding");
        draw(cx);
        let reading = row(cx);
        press(cx, "secondary-p");
        assert!(reading.abs_diff(row(cx)) <= 1);
        cx.executor().advance_clock(Duration::from_millis(100));
        draw(cx);
        assert_eq!(top(cx), second, "hidden preview should not follow");
        press(cx, "secondary-p");
        assert_eq!(state.entity_id(), preview_state(cx).entity_id());
        for _ in 0..7 {
            cx.update_window(handle.into(), |_, w, c| w.input("x", c))
                .expect("type");
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(300));
        }
        cx.run_until_parked();
        assert!(cx.update(|c| {
            state
                .read(c)
                .rendered_text()
                .source()
                .starts_with("xxxxxxx")
        }));
        assert_eq!(fs::read_to_string(p).expect("disk"), source);
    }
}
