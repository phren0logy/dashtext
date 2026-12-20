//! Per-editor writing aids. None of these change the document or the global theme.
use std::ops::Range;

use gpui_kit::Bounds;
use gpui_kit::Context;
use gpui_kit::Div;
use gpui_kit::Entity;
use gpui_kit::Focusable as _;
use gpui_kit::InteractiveElement as _;
use gpui_kit::IntoElement;
use gpui_kit::Styled as _;
use gpui_kit::Window;
use gpui_kit::canvas;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::EditorState;
use gpui_kit::component::input::Rope;
use gpui_kit::component::input::RopeExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::fill;
use gpui_kit::point;

use super::DraftEditor;
use crate::commands;
use crate::i18n::tr;

#[derive(Default)]
pub(super) struct WritingModes {
    typewriter: bool,
    pub(super) paragraph: bool,
    zoom: i8,
}

impl WritingModes {
    pub(super) fn scale(&self) -> f32 {
        1. + f32::from(self.zoom) / 8.
    }
}

impl DraftEditor {
    pub(super) fn mode_commands(div: Div, cx: &mut Context<Self>) -> Div {
        div.on_action(cx.listener(|this, _: &commands::ToggleTypewriter, w, c| {
            this.toggle_typewriter(w, c);
        }))
        .on_action(
            cx.listener(|this, _: &commands::ToggleParagraphFocus, w, c| {
                this.modes.paragraph = !this.modes.paragraph;
                this.input.focus_handle(c).focus(w, c);
                w.push_notification(
                    Notification::info(if this.modes.paragraph {
                        tr("Paragraph focus on")
                    } else {
                        tr("Paragraph focus off")
                    }),
                    c,
                );
                c.notify();
            }),
        )
        .on_action(cx.listener(|this, _: &commands::ZoomTextIn, w, c| {
            this.zoom(this.modes.zoom + 1, w, c);
        }))
        .on_action(cx.listener(|this, _: &commands::ZoomTextOut, w, c| {
            this.zoom(this.modes.zoom - 1, w, c);
        }))
        .on_action(cx.listener(|this, _: &commands::ResetTextZoom, w, c| {
            this.zoom(0, w, c);
        }))
    }

    fn zoom(&mut self, step: i8, w: &mut Window, c: &mut Context<Self>) {
        let step = step.clamp(-2, 8);
        if self.modes.zoom != step {
            self.modes.zoom = step;
            self.writing_layout_changed(w, c);
        }
    }

    fn toggle_typewriter(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.modes.typewriter = !self.modes.typewriter;
        w.push_notification(
            Notification::info(if self.modes.typewriter {
                tr("Typewriter mode on")
            } else {
                tr("Typewriter mode off")
            }),
            c,
        );
        self.input.update(c, |input, c| {
            // GPUI clamps this margin to half the current viewport, accounting
            // for wrapped rows, font changes, resizing and manual scrolling.
            let margin = self.modes.typewriter.then_some(usize::MAX);
            input.set_cursor_surrounding_lines(margin, w, c);
            if margin.is_some()
                && let Some((caret, _)) = input.cursor_layout()
            {
                let mut offset = input.scroll_offset();
                offset.y = input.input_bounds().center().y - caret.center().y;
                input.set_scroll_offset(offset, c);
            }
        });
    }
}

// Compute only the portion that can be painted. Hard-wrapped prose shares a
// paragraph until an empty line. A blank line is its own writing position.
fn paragraph(text: &Rope, row: usize, visible: &Range<usize>) -> Range<usize> {
    let blank = |i| text.slice_line(i).chars().all(char::is_whitespace);
    let mut rows = row..row + 1;
    if !blank(row) {
        while rows.start > visible.start && !blank(rows.start - 1) {
            rows.start -= 1;
        }
        while rows.end < visible.end && !blank(rows.end) {
            rows.end += 1;
        }
    }
    rows
}

/// A canvas adds no hit targets. Read the editor's latest wrapped layout at
/// paint time, after the editor has laid out the current keystroke.
pub(super) fn shade(input: Entity<EditorState>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let state = input.read(cx);
            if !state.selected_range().is_empty() || !state.focus_handle(cx).is_focused(window) {
                return;
            }
            let Some(visible) = state.visible_row_range() else {
                return;
            };
            let text = state.text();
            let row = text.offset_to_point(state.cursor()).row;
            if !visible.contains(&row) {
                return;
            }
            let active = paragraph(text, row, &visible);
            let top = |i| {
                let offset = text.line_start_offset(i);
                state
                    .range_to_bounds(&(offset..offset))
                    .map(|line| line.origin.y)
            };
            let color = cx.theme().background.opacity(0.55);
            if active.start > visible.start
                && let Some(y) = top(active.start)
                && y > bounds.top()
            {
                window.paint_quad(fill(
                    Bounds::from_corners(
                        bounds.origin,
                        point(bounds.right(), y.min(bounds.bottom())),
                    ),
                    color,
                ));
            }
            if active.end < visible.end
                && let Some(y) = top(active.end)
                && y < bounds.bottom()
            {
                window.paint_quad(fill(
                    Bounds::from_corners(
                        point(bounds.left(), y.max(bounds.top())),
                        bounds.bottom_right(),
                    ),
                    color,
                ));
            }
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use gpui_kit::AppContext as _;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::library::Library;
    use crate::test_support;

    #[test]
    fn paragraph_boundaries_follow_blank_lines_and_clip_to_the_viewport() {
        let text = Rope::from("Title\n \t\nCafé\ncontinued\nmore\n\nLast");
        assert_eq!(paragraph(&text, 3, &(0..7)), 2..5);
        assert_eq!(paragraph(&text, 3, &(3..4)), 3..4);
        assert_eq!(paragraph(&text, 1, &(0..7)), 1..2);
        assert_eq!(paragraph(&text, 6, &(0..7)), 6..7);
    }

    #[gpui_kit::test]
    fn zoom_and_writing_modes_preserve_source_and_caret(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = test_support::open(cx, |w, c| {
            c.new(|c| DraftEditor::new(Library::global(c), w, c))
        });
        let source = "An earlier paragraph.\n\n".repeat(80) + "Final";
        cx.update_window(window.into(), |_, w, c| {
            editor.read(c).input.clone().update(c, |input, c| {
                input.focus(w, c);
                input.replace(source.clone(), w, c);
            });
        })
        .expect("seed draft");
        cx.run_until_parked();
        for (shortcut, step) in [
            ("secondary-=", 1),
            ("secondary--", 0),
            ("secondary-+", 1),
            ("secondary-0", 0),
        ] {
            cx.update_window(window.into(), |_, w, c| w.press(shortcut, c))
                .expect("zoom");
            cx.run_until_parked();
            assert_eq!(cx.update(|c| editor.read(c).modes.zoom), step);
        }
        cx.update_window(window.into(), |_, w, c| {
            w.render_frame(c);
            w.dispatch_action(Box::new(commands::ToggleTypewriter), c);
            w.dispatch_action(Box::new(commands::ToggleParagraphFocus), c);
        })
        .expect("toggle");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            w.render_frame(c);
            let view = editor.read(c);
            assert!(view.modes.paragraph && view.modes.typewriter);
            assert!(!view.focus_mode());
            assert_eq!(view.input.read(c).cursor(), source.len());
            w.input("!", c);
        })
        .expect("type");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            w.render_frame(c);
            let input = editor.read(c).input.read(c);
            let (caret, height) = input.cursor_layout().expect("caret layout");
            let y = caret.center().y + input.scroll_offset().y;
            assert!((y - input.input_bounds().center().y).abs() <= height * 2.);
            assert_eq!(input.value().as_ref(), format!("{source}!"));
        })
        .expect("verify centered line");
    }
}
