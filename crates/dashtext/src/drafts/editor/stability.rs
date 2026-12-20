use std::time::Duration;

use dashtext_core::Scope;
use gpui_kit::AppContext as _;
use gpui_kit::Focusable as _;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;

use super::DraftEditor;
use super::LIVE_UPDATE_LIMIT;
use crate::library::Library;
use crate::test_support;

#[gpui_kit::test]
fn preview_and_autosave_preserve_a_backwards_selection(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx, &[]);
    let (window, editor) = test_support::open(cx, |w, c| {
        c.new(|c| DraftEditor::new(Library::global(c), w, c))
    });
    let body = "A few words about writing in Markdown. ".repeat(3) + "\n";
    let half = body.repeat(150);
    let mut text = half.repeat(2);
    let offset = half.len() + 105;
    assert!(text.len() > LIVE_UPDATE_LIMIT);
    cx.update_window(window.into(), |_, w, c| {
        editor.read(c).input.clone().update(c, |input, c| {
            input.focus(w, c);
            input.replace(text.clone(), w, c);
        });
    })
    .expect("seed draft");
    cx.run_until_parked();
    cx.update_window(window.into(), |_, w, c| {
        editor
            .read(c)
            .input
            .clone()
            .update(c, |input, c| input.set_selected_range(offset..offset, c));
        w.render_frame(c);
        w.input("é", c);
        w.press("shift-left", c);
    })
    .expect("select");
    text.insert(offset, 'é');
    cx.run_until_parked();
    let check = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, w, c| {
            w.render_frame(c);
            let input = editor.read(c).input.read(c);
            assert!(editor.focus_handle(c).is_focused(w));
            assert_eq!(input.selected_range(), offset..offset + 2);
            assert_eq!(input.cursor(), offset);
            let y = input
                .range_to_bounds(&input.selected_range())
                .expect("visible selection")
                .center()
                .y;
            assert!(y >= gpui_kit::Pixels::default() && y < w.viewport_size().height);
            input.scroll_offset()
        })
        .expect("check")
    };
    let initial = check(cx);
    let press = |cx: &mut TestAppContext, key| {
        cx.update_window(window.into(), |_, w, c| w.press(key, c))
            .expect("preview");
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                w.simulate_next_frame(c);
                w.render_frame(c);
            })
            .expect("reflow");
        }
        cx.run_until_parked();
    };
    press(cx, "secondary-shift-m");
    let position = check(cx);
    assert!(cx.update(|c| editor.read(c).split_preview()));
    // A fresh edit while split makes the next autosave reparse the preview.
    cx.update_window(window.into(), |_, w, c| {
        w.input("ö", c);
        w.press("shift-left", c);
    })
    .expect("edit");
    cx.run_until_parked();
    text.replace_range(offset..offset + 2, "ö");
    assert_eq!(check(cx), position);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(check(cx), position);
    assert_eq!(test_support::contents(cx, Scope::Inbox), [text]);
    press(cx, "secondary-shift-m");
    assert_eq!(check(cx), initial);
    press(cx, "secondary-shift-f");
    assert!(cx.update(|c| editor.read(c).focus_mode()));
    check(cx);
    press(cx, "secondary-shift-f");
    assert_eq!(check(cx), initial);

    // Page Up should keep moving the source caret, even when the right
    // pane can also scroll. Closing preview must keep the new position.
    press(cx, "secondary-shift-m");
    press(cx, "pageup");
    let page = cx.update(|c| editor.read(c).input.read(c).cursor());
    assert!(page < offset);
    press(cx, "secondary-shift-m");
    cx.update_window(window.into(), |_, w, c| {
        let input = editor.read(c).input.read(c);
        assert!(editor.focus_handle(c).is_focused(w));
        assert_eq!(input.selected_range(), page..page);
        let y = input
            .range_to_bounds(&(page..page))
            .expect("visible page")
            .center()
            .y;
        assert!(y >= gpui_kit::Pixels::default() && y < w.viewport_size().height);
    })
    .expect("keep reading position");
}

#[gpui_kit::test]
fn preview_preserves_reading_position_away_from_the_caret(cx: &mut TestAppContext) {
    let _dir = test_support::init(cx, &[]);
    let (window, editor) = test_support::open(cx, |w, c| {
        c.new(|c| DraftEditor::new(Library::global(c), w, c))
    });
    let text = ("A few words about writing in Markdown. ".repeat(4) + "\n").repeat(300);
    cx.update_window(window.into(), |_, w, c| {
        editor.read(c).input.clone().update(c, |input, c| {
            input.focus(w, c);
            input.replace(text, w, c);
            input.set_selected_range(0..0, c);
        });
    })
    .expect("seed");
    let layout = |cx: &mut TestAppContext| {
        for _ in 0..4 {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                w.simulate_next_frame(c);
                w.render_frame(c);
            })
            .expect("layout");
        }
        cx.update(|c| {
            let state = editor.read(c).input.read(c);
            assert_eq!(state.cursor(), 0);
            state.visible_row_range().expect("viewport")
        })
    };
    layout(cx);
    cx.update(|c| {
        editor.read(c).input.clone().update(c, |input, c| {
            let mut offset = input.scroll_offset();
            offset.y = -input.line_height().expect("line height") * 181.;
            input.set_scroll_offset(offset, c);
        });
    });
    let reading = layout(cx);
    assert!(reading.start > 0);
    for _ in 0..2 {
        cx.update_window(window.into(), |_, w, c| w.press("secondary-shift-m", c))
            .expect("toggle");
        let next = layout(cx);
        assert!(
            next.start.abs_diff(reading.start) <= 1,
            "{reading:?} -> {next:?}"
        );
    }
}
