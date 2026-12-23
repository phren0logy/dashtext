//! Version History: an earlier version beside the current draft.
use dashtext_core::Timestamp;
use gpui_kit::component::input::Editor;
use gpui_kit::component::input::EditorState;
use gpui_kit::component::select::SearchableVec;
use gpui_kit::component::select::Select;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::select::SelectState;

use super::tools::buttons;
use super::*;
use crate::changes::Comparison;

struct Versions {
    all: Vec<(i64, Timestamp, String)>,
    picker: Entity<SelectState<SearchableVec<String>>>,
    current: Entity<EditorState>,
    earlier: Entity<EditorState>,
    comparison: Entity<Comparison>,
    _on_pick: Subscription,
}

fn reader(text: &str, window: &mut Window, cx: &mut gpui_kit::App) -> Entity<EditorState> {
    cx.new(|cx| {
        let mut editor = EditorState::new(window, cx)
            .soft_wrap(true)
            .line_number(false)
            .folding(false);
        editor.set_value(text.to_owned(), window, cx);
        editor
    })
}

impl Versions {
    fn new(
        all: Vec<(i64, Timestamp, String)>,
        current: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let labels: Vec<String> = all
            .iter()
            .map(|(revision, date, _)| {
                let time = chrono::DateTime::from_timestamp_millis(date.as_millis()).map_or_else(
                    || date.as_millis().to_string(),
                    |d| {
                        d.with_timezone(&chrono::Local)
                            .format("%b %-d, %Y  %H:%M:%S")
                            .to_string()
                    },
                );
                format!("{time}  ·  Revision {revision}")
            })
            .collect();
        let picker = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(labels),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let on_pick = cx.subscribe_in(
            &picker,
            window,
            |this, _, _: &SelectEvent<SearchableVec<String>>, w, cx| this.show(w, cx),
        );
        let newest = all.first().map_or("", |(_, _, text)| text.as_str());
        let earlier = reader(newest, window, cx);
        let current = reader(current, window, cx);
        let comparison = cx.new(|cx| Comparison::new(earlier.clone(), current.clone(), true, cx));
        Self {
            all,
            picker,
            current,
            earlier,
            comparison,
            _on_pick: on_pick,
        }
    }

    fn selected(&self, cx: &gpui_kit::App) -> Option<&str> {
        let ix = self.picker.read(cx).selected_index(cx)?;
        self.all.get(ix.row).map(|(_, _, text)| text.as_str())
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.earlier = reader(self.selected(cx).unwrap_or_default(), window, cx);
        self.comparison.update(cx, Comparison::clear);
        let (earlier, current) = (self.earlier.clone(), self.current.clone());
        self.comparison = cx.new(|cx| Comparison::new(earlier, current, true, cx));
        cx.notify();
    }
}

impl Render for Versions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let column = |label: &'static str, input: &Entity<EditorState>| {
            v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .gap_1()
                .child(
                    div()
                        .flex_none()
                        .px_2()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(Editor::new(input).readonly(true).appearance(false).h_full()),
                )
        };
        let sides = if is_wide(window) { h_flex() } else { v_flex() };
        // Leave room for the title, picker and buttons in a short window.
        let height = (window.viewport_size().height - window.rem_size() * 18.)
            .clamp(window.rem_size() * 9., window.rem_size() * 36.);
        v_flex()
            .gap_2()
            .child(Select::new(&self.picker))
            .child(div().flex_none().child(self.comparison.clone()))
            .child(
                sides
                    .items_stretch()
                    .flex_none()
                    .gap_3()
                    .h(height)
                    .child(column(tr("Selected version"), &self.earlier))
                    .child(column(tr("Current draft"), &self.current)),
            )
    }
}

/// Short windows keep both texts side by side, where stacking leaves each
/// only a line or two.
fn is_wide(window: &Window) -> bool {
    let size = window.viewport_size();
    size.width >= window.rem_size() * 48. || size.height < window.rem_size() * 40.
}

impl DraftsWindow {
    pub(super) fn history(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, DraftEditor::save);
        let Some(draft) = self
            .current_draft(cx)
            .filter(|d| d.folder() != Folder::Trash)
        else {
            return;
        };
        if self.editor.read(cx).error().is_some() {
            window.push_notification(
                Notification::error(tr("Save the draft before restoring history.")),
                cx,
            );
            return;
        }
        let versions = match self.library.read(cx).history(draft.id()) {
            Ok(v) if v.is_empty() => {
                window.push_notification(Notification::info(tr("No previous versions yet.")), cx);
                return;
            }
            Ok(v) => v,
            Err(e) => {
                report(window, cx, tr("Couldn’t read history."), &e);
                return;
            }
        };
        let id = draft.id();
        let editor = self.editor.clone();
        let versions = cx.new(|cx| Versions::new(versions, draft.content(), window, cx));
        window.show_dialog(cx, move |dialog, window, _| {
            let editor = editor.clone();
            let shown = versions.clone();
            let room = window.viewport_size().width - window.rem_size() * 2.;
            let width = if is_wide(window) { 64. } else { 32. };
            dialog
                .title(tr("Version History"))
                .w(room.min(window.rem_size() * width))
                .child(versions.clone())
                .child(tr("Restoring keeps the current text in history."))
                .footer(buttons(tr("Restore")))
                .on_ok(move |_, window, cx| {
                    if editor.read(cx).draft_id() != Some(id) {
                        return false;
                    }
                    let Some(text) = shown.read(cx).selected(cx).map(str::to_owned) else {
                        return false;
                    };
                    editor.update(cx, |editor, cx| editor.restore(text, window, cx));
                    editor.read(cx).error().is_none()
                })
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn compares_the_picked_version_with_the_current_draft(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let all = vec![
            (2, Timestamp::from_millis(2), "Plant basil and thyme".into()),
            (1, Timestamp::from_millis(1), "Plant basil".into()),
        ];
        let (handle, view) = test_support::open(cx, |w, c| {
            c.new(|c| Versions::new(all, "Plant mint and thyme", w, c))
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, c| {
            view.update(c, |v, c| {
                let first = v.comparison.read(c);
                assert_eq!(first.found(), Some([(6..11, 6..10)].as_slice()));
                assert_eq!(first.marked(c), [1, 1]);
                v.picker.update(c, |p, c| {
                    p.set_selected_index(Some(IndexPath::new(1)), w, c);
                });
                v.show(w, c);
            });
        })
        .expect("pick");
        cx.run_until_parked();
        view.update(cx, |v, c| {
            assert_eq!(v.earlier.read(c).value().as_ref(), "Plant basil");
            v.comparison.update(c, |shown, c| {
                let count = shown.found().map_or(0, <[_]>::len);
                assert!(count > 0);
                shown.step(false, c);
                assert_eq!(shown.at(), count - 1);
                // The picked version's highlights replaced the first one's.
                assert_eq!(shown.marked(c)[1], count);
            });
        });
    }

    #[gpui_kit::test]
    fn escape_closes_while_a_text_has_focus(cx: &mut TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        let _dir = test_support::init(cx, &[]);
        let all = vec![(1, Timestamp::from_millis(1), "Plant basil".into())];
        let (handle, view) =
            test_support::open(cx, |w, c| c.new(|c| Versions::new(all, "Plant mint", w, c)));
        cx.update_window(handle.into(), |_, w, c| {
            let shown = view.clone();
            w.show_dialog(c, move |dialog, _, _| dialog.child(shown.clone()));
        })
        .expect("open history");
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, c| {
            assert!(w.has_active_dialog(c));
            let text = view.read(c).earlier.focus_handle(c);
            text.focus(w, c);
            w.press("escape", c);
        })
        .expect("escape");
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, c| assert!(!w.has_active_dialog(c)))
            .expect("closed");
    }
}
