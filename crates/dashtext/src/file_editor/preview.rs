//! Share the parsed Markdown and viewport behavior across both editors.
use std::time::Duration;

use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::Pixels;
use gpui_kit::SharedString;
use gpui_kit::Task;
use gpui_kit::Window;
use gpui_kit::component::input::EditorState;
use gpui_kit::component::input::RopeExt as _;
use gpui_kit::component::text::TextViewState;

pub(crate) const LIVE_UPDATE_LIMIT: usize = 32 * 1024;

pub(crate) struct MarkdownPreview {
    pub(crate) source: SharedString,
    pub(crate) state: Entity<TextViewState>,
    pub(crate) visible: bool,
    scroll: Pixels,
    reveal: Option<Task<()>>,
}

impl MarkdownPreview {
    pub(crate) fn open(
        cache: &mut Option<Self>,
        input: &Entity<EditorState>,
        source: SharedString,
        cx: &mut App,
    ) -> Entity<TextViewState> {
        if let Some(preview) = cache {
            let reopening = !preview.visible;
            if preview.source == source {
                preview.visible = true;
                if reopening {
                    preview.follow(input, true, cx);
                }
                return preview.state.clone();
            }
            // GPUI reparses the last block plus the suffix for exact appends,
            // even if the preview was hidden while the writer typed. A reference
            // definition can change links outside that block in either direction,
            // so retain the fresh parse on reopen when one might be present.
            // For short notes a fresh synchronous parse measured slightly faster.
            if preview.visible
                || (preview.source.len() > LIVE_UPDATE_LIMIT
                    && source.starts_with(preview.source.as_ref())
                    && !source.contains("]:"))
            {
                preview
                    .state
                    .update(cx, |state, cx| state.set_text(&source, cx));
                preview.source = source;
                preview.visible = true;
                if reopening {
                    preview.follow(input, true, cx);
                }
                return preview.state.clone();
            }
        }
        let mut preview = Self::prepare(source, cx);
        preview.visible = true;
        preview.follow(input, true, cx);
        let state = preview.state.clone();
        *cache = Some(preview);
        state
    }

    pub(crate) fn prepare(source: SharedString, cx: &mut App) -> Self {
        Self {
            state: cx.new(|cx| TextViewState::markdown(&source, cx)),
            source,
            visible: false,
            scroll: Pixels::default(),
            reveal: None,
        }
    }

    pub(crate) fn hide(&mut self) {
        self.visible = false;
        // Cancel delayed source mapping before the editor rewraps at full
        // width. Reopening follows the new viewport using the cached parse.
        self.reveal = None;
    }

    // GPUI indexes rendered text lazily. Coalesce wheel events and wait for
    // wrapping and any pending source anchor adjustment before mapping offsets.
    pub(crate) fn follow(&mut self, input: &Entity<EditorState>, opening: bool, cx: &mut App) {
        let scroll = input.read(cx).scroll_offset().y;
        if scroll == self.scroll && (!opening || scroll == Pixels::default()) {
            return;
        }
        self.scroll = scroll;
        let state = self.state.downgrade();
        let input = input.downgrade();
        self.reveal = Some(cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            cx.update(|c| {
                let (Some(input), Some(state)) = (input.upgrade(), state.upgrade()) else {
                    return;
                };
                let editor = input.read(c);
                let Some(rows) = editor.visible_row_range().filter(|r| !r.is_empty()) else {
                    return;
                };
                let rendered = state.read(c).rendered_text();
                if editor.text() != rendered.source() || state.read(c).is_selecting() {
                    return;
                }
                let text = editor.text();
                let end = text.line_end_offset(rows.end.saturating_sub(1));
                let start = if editor.scroll_offset().y == Pixels::default() {
                    0
                } else {
                    let center = editor.input_bounds().center().y;
                    let row = rows
                        .clone()
                        .find(|&row| {
                            let last = text.line_end_offset(row);
                            editor
                                .range_to_bounds(&(last..last))
                                .is_some_and(|b| b.bottom() > center)
                        })
                        .unwrap_or(rows.start);
                    wrapped_anchor(editor, row, center)
                };
                let range = start..end;
                if let Some(range) = rendered.range_for_source(range) {
                    state.update(c, |s, c| {
                        _ = s.reveal_range(range, c);
                    });
                }
            });
        }));
    }
}

// A logical row can span many screens. Locate the start of the wrapped
// line containing y using the current layout and UTF-8 byte boundaries.
pub(super) fn wrapped_anchor(input: &EditorState, row: usize, target: Pixels) -> usize {
    let text = input.text();
    let mut start = text.line_start_offset(row);
    let mut end = text.line_end_offset(row);
    if input
        .range_to_bounds(&(start..start))
        .is_none_or(|b| b.bottom() > target)
    {
        return start;
    }
    while start < end {
        let mid = text.floor_char_boundary(usize::midpoint(start, end));
        if input
            .range_to_bounds(&(mid..mid))
            .is_none_or(|b| b.bottom() > target)
        {
            end = mid;
        } else {
            start = text.ceil_char_boundary(mid + 1);
        }
    }
    start
}

// GPUI keeps the previous pixel offset when paragraphs rewrap. Preserve
// the caret when editing, or the first visible paragraph when reading.
pub(crate) fn preserve_position<T: 'static, K: Eq + 'static>(
    input: &Entity<EditorState>,
    identity: fn(&T) -> K,
    id: K,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    cx.notify();
    let handle = input.downgrade();
    let input = input.read(cx);
    let Some((caret, line_height)) = input.cursor_layout() else {
        return;
    };
    let viewport = input.input_bounds();
    let offset = input.scroll_offset();
    let y = caret.center().y + offset.y - viewport.origin.y;
    let reading = if y < gpui_kit::Pixels::default() || y >= viewport.size.height {
        let Some(rows) = input.visible_row_range() else {
            return;
        };
        let start = wrapped_anchor(input, rows.start, viewport.origin.y);
        let Some(bounds) = input.range_to_bounds(&(start..start)) else {
            return;
        };
        Some((rows.start, start, bounds.origin.y - viewport.origin.y))
    } else {
        None
    };
    let cursor = input.cursor();
    let length = input.text().len();
    let anchor = move |this: &mut T, cx: &mut Context<T>, expected| {
        let input = handle.upgrade()?;
        let state = input.read(cx);
        let bounds = state.input_bounds();
        if identity(this) != id
            || state.cursor() != cursor
            || state.text().len() != length
            || (bounds.size.width == viewport.size.width
                && state.line_height() == Some(line_height))
            || state.scroll_offset() != expected
        {
            return None;
        }
        let mut target = expected;
        if let Some((row, start, top)) = reading {
            let visible = state.visible_row_range()?;
            if visible.contains(&row) {
                let line = state.range_to_bounds(&(start..start))?;
                target.y += top + bounds.origin.y - line.origin.y;
            } else {
                // Only visible rows have bounds. Estimate from the wrapped
                // height so far, then refine once the paragraph is laid out.
                let height = state.line_height()?;
                let ratio = (height * row) / (height * visible.start.max(1));
                target.y = expected.y * ratio;
            }
        } else {
            let (caret, _) = state.cursor_layout()?;
            target.y = y + bounds.origin.y - caret.center().y;
        }
        if target == expected {
            return None;
        }
        input.update(cx, |input, cx| input.set_scroll_offset(target, cx));
        Some(target)
    };
    // GPUI runs frame callbacks before drawing. Wait for the new size,
    // then refine once if a wrapped row initially lay outside the layout.
    cx.on_next_frame(window, move |_, w, c| {
        c.on_next_frame(w, move |this, w, c| {
            if let Some(target) = anchor(this, c, offset) {
                c.on_next_frame(w, move |this, _, c| {
                    anchor(this, c, target);
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use gpui_kit::TestAppContext;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    #[ignore = "manual Markdown parser timing without pane layout"]
    fn preview_parse_benchmark(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        for repeats in [4, 1024] {
            let text = "# Notes\n\n- [ ] Follow up with café staff about next week’s menu.\n\n"
                .repeat(repeats);
            let mut times = [Duration::ZERO; 7];
            for t in &mut times {
                let start = Instant::now();
                let state = cx.update(|c| c.new(|c| TextViewState::markdown(&text, c)));
                cx.run_until_parked();
                *t = start.elapsed();
                cx.update(|c| {
                    assert_eq!(state.read(c).rendered_text().source(), text);
                });
            }
            times.sort_unstable();
            eprintln!("{} bytes parse_only={:?}", text.len(), times[3]);
        }
    }
}
