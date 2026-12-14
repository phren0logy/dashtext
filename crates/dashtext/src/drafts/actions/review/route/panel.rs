//! A keyboard-operated change strip with an exact preview of the staged result.
use gpui_kit::HighlightStyle;
use gpui_kit::StyledText;
use gpui_kit::TextLayout;

use super::*;

struct Navigation {
    history: Rc<History>,
    selected: Rc<Cell<Route>>,
    layout: TextLayout,
    positions: Vec<usize>,
}

impl Navigation {
    fn handle(&self, key: &str, w: &mut Window, cx: &mut App) -> bool {
        let output = self.history.output();
        let Some(edits) = &output.edits else {
            return false;
        };
        match key {
            "r" => {
                let Some(refine) = output.refine.clone() else {
                    return false;
                };
                self.selected.set(Route::Copy);
                let previous = self.history.as_ref().clone();
                w.defer(cx, move |w, cx| refine(previous, w, cx));
                return true;
            }
            "p" | "n" if self.history.entries.len() > 1 => {
                self.history.step(key == "n");
                self.selected.set(Route::Copy);
            }
            "left" | "right" | "shift-space" if edits.len() > 0 => {
                if key == "shift-space" {
                    edits.toggle();
                }
                edits.step(key != "left");
                // The layout belongs to the painted result receiving this event.
                if let Some(&index) = self.positions.get(edits.current())
                    && let Some(position) = self.layout.position_for_index(index)
                {
                    let mut offset = output.scroll.offset();
                    let bounds = output.scroll.bounds();
                    offset.y = (offset.y + bounds.top() + bounds.size.height * 0.3 - position.y)
                        .clamp(-output.scroll.max_offset().y, Pixels::default());
                    output.scroll.set_offset(offset);
                }
            }
            "space" if edits.len() > 0 => edits.toggle(),
            _ => return false,
        }
        w.refresh();
        true
    }

    fn button(self: &Rc<Self>, key: &'static str, label: &'static str) -> Button {
        let nav = Rc::clone(self);
        Button::new(key)
            .small()
            .label(label)
            .on_click(move |_, w, cx| {
                nav.handle(key, w, cx);
            })
    }

    fn controls(self: &Rc<Self>, edits: &Edits) -> Div {
        let output = self.history.output();
        let mut controls = h_flex().flex_wrap().gap_1().text_sm();
        if edits.len() > 0 {
            let counter = tr("Change %1 of %2")
                .replace("%1", &(edits.current() + 1).to_string())
                .replace("%2", &edits.len().to_string());
            controls = controls
                .child(
                    self.button("left", "←")
                        .accessibility_label(tr("Previous change"))
                        .tooltip(tr("Previous change")),
                )
                .child(counter)
                .child(
                    self.button("right", "→")
                        .accessibility_label(tr("Next change"))
                        .tooltip(tr("Next change")),
                )
                .child(self.button(
                    "space",
                    if edits.included() {
                        tr("Reject · Space")
                    } else {
                        tr("Accept · Space")
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(edits.fragment(output.original(), &output.text)),
                );
        } else {
            controls = controls.child(tr("No changes"));
        }
        if self.history.entries.len() > 1 {
            controls = controls
                .child(
                    self.button("p", "P ‹")
                        .accessibility_label(tr("Previous suggestion"))
                        .tooltip(tr("Previous suggestion")),
                )
                .child(format!(
                    "{}/{}",
                    self.history.current.get() + 1,
                    self.history.entries.len()
                ))
                .child(
                    self.button("n", "› N")
                        .accessibility_label(tr("Next suggestion"))
                        .tooltip(tr("Next suggestion")),
                );
        }
        if output.refine.is_some() {
            controls = controls.child(self.button("r", tr("Refine · R")));
        }
        let nav = Rc::clone(self);
        v_flex()
            .child(controls)
            .capture_key_down(move |event, w, cx| {
                let key = &event.keystroke;
                if event.prefer_character_input {
                    return;
                }
                let command = match key.key.as_str() {
                    "space" if key.modifiers == gpui_kit::Modifiers::shift() => "shift-space",
                    plain if !key.modifiers.modified() => plain,
                    _ => return,
                };
                if (event.is_held && matches!(command, "r" | "space" | "shift-space"))
                    || nav.handle(command, w, cx)
                {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            })
    }
}

pub(super) fn compare(
    edits: &Edits,
    history: &Rc<History>,
    selected: &Rc<Cell<Route>>,
    w: &Window,
    cx: &App,
) -> (Div, Div) {
    let output = history.output();
    // Keep both sides in view in a standard Quick Capture panel.
    let wide = w.viewport_size().width >= w.rem_size() * 30.;
    let (result, spans) = edits.compose(output.original(), &output.text);
    let mark = |old: bool| {
        spans
            .iter()
            .enumerate()
            .filter_map(move |(ix, (before, after, included))| {
                let range = if old { before } else { after };
                if range.is_empty() {
                    return None;
                }
                let current = edits.current() == ix;
                let color = if !included {
                    cx.theme().muted_foreground
                } else if old {
                    cx.theme().danger
                } else {
                    cx.theme().success
                };
                Some((
                    range.clone(),
                    HighlightStyle {
                        background_color: Some(color.opacity(if current { 0.34 } else { 0.15 })),
                        font_weight: current.then_some(FontWeight::BOLD),
                        ..Default::default()
                    },
                ))
            })
    };
    let before = StyledText::new(output.original().to_owned()).with_highlights(mark(true));
    let after = StyledText::new(result).with_highlights(mark(false));
    let nav = Rc::new(Navigation {
        history: Rc::clone(history),
        selected: Rc::clone(selected),
        layout: after.layout().clone(),
        positions: spans.iter().map(|(_, range, _)| range.start).collect(),
    });
    let result_label = if spans.is_empty() {
        tr("Result").to_owned()
    } else {
        let count = spans.iter().filter(|(_, _, included)| *included).count();
        tr("Result · %1 of %2 included")
            .replace("%1", &count.to_string())
            .replace("%2", &spans.len().to_string())
    };
    let column = |label: String, text: StyledText| {
        let panel = v_flex().gap_2().min_w_0();
        let panel = if wide {
            panel.flex_1()
        } else {
            panel.flex_none()
        };
        panel
            .child(
                div()
                    .px_2()
                    .py_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(cx.theme().muted)
                    .rounded(cx.theme().radius)
                    .child(label),
            )
            .child(div().px_2().child(text))
    };
    let body = if wide {
        div().flex().flex_row()
    } else {
        v_flex()
    };
    (
        body.gap_3()
            .child(column(tr("Original").to_owned(), before))
            .child(column(result_label, after)),
        nav.controls(edits),
    )
}
