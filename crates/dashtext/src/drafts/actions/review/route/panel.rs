//! A keyboard-operated change strip with an exact preview of the staged result.
use gpui_kit::HighlightStyle;
use gpui_kit::StyledText;
use gpui_kit::TextLayout;

use super::*;

struct Navigation {
    output: Rc<ResultText>,
    scroll: ScrollHandle,
    layout: TextLayout,
    positions: Vec<usize>,
    refine: Option<Refine>,
}

impl Navigation {
    fn handle(&self, key: &str, w: &mut Window, cx: &mut App) -> bool {
        let Some(edits) = &self.output.edits else {
            return false;
        };
        match key {
            "r" => {
                let Some(refine) = self.refine.clone() else {
                    return false;
                };
                w.close_dialog(cx);
                w.defer(cx, move |w, cx| refine(w, cx));
                return true;
            }
            "left" | "right" if edits.len() > 0 => {
                edits.step(key == "right");
                // The layout belongs to the painted result receiving this event.
                if let Some(position) = self
                    .layout
                    .position_for_index(self.positions[edits.current()])
                {
                    let mut offset = self.scroll.offset();
                    let bounds = self.scroll.bounds();
                    offset.y = (offset.y + bounds.top() + bounds.size.height * 0.3 - position.y)
                        .clamp(-self.scroll.max_offset().y, Pixels::default());
                    self.scroll.set_offset(offset);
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
        let mut controls = h_flex().flex_wrap().gap_1().text_sm();
        if edits.len() > 0 {
            let counter = tr("Change %1 of %2")
                .replace("%1", &(edits.current() + 1).to_string())
                .replace("%2", &edits.len().to_string());
            controls = controls
                .child(self.button("left", "←").tooltip(tr("Previous change")))
                .child(counter)
                .child(self.button("right", "→").tooltip(tr("Next change")))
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
                        .child(edits.fragment(self.output.original(), &self.output.text)),
                );
        } else {
            controls = controls.child(tr("No changes"));
        }
        if self.refine.is_some() {
            controls = controls.child(self.button("r", tr("Refine · R")));
        }
        let nav = Rc::clone(self);
        v_flex()
            .child(controls)
            .capture_key_down(move |event, w, cx| {
                let key = &event.keystroke;
                if key.modifiers.modified() || event.prefer_character_input {
                    return;
                }
                if (event.is_held && matches!(key.key.as_str(), "r" | "space"))
                    || nav.handle(&key.key, w, cx)
                {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            })
    }
}

pub(super) fn compare(
    edits: &Edits,
    output: &Rc<ResultText>,
    refine: Option<Refine>,
    scroll: ScrollHandle,
    w: &Window,
    cx: &App,
) -> (Div, Div) {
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
        output: Rc::clone(output),
        scroll,
        layout: after.layout().clone(),
        positions: spans.iter().map(|(_, range, _)| range.start).collect(),
        refine,
    });
    let column = |label: &'static str, text: StyledText| {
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
            .child(column(tr("Original"), before))
            .child(column(tr("Result"), after)),
        nav.controls(edits),
    )
}
