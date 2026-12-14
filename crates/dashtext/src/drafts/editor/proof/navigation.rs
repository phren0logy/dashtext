//! Navigate existing marks without rerunning Harper or changing draft content.
use gpui_kit::Action;
use gpui_kit::Div;
use gpui_kit::EntityId;
use gpui_kit::MouseButton;
use gpui_kit::MouseUpEvent;
use gpui_kit::Pixels;
use gpui_kit::Point;
use gpui_kit::component::input;

use super::*;
use crate::commands;

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Apply,
    Ignore,
    Learn,
}

#[derive(Clone, PartialEq, Action)]
#[action(no_json, no_register)]
struct Choose {
    owner: EntityId,
    revision: u64,
    row: usize,
    choice: Choice,
}

impl Report {
    pub(super) fn change(&self, f: &Finding) -> String {
        let original = &self.text[f.range.clone()];
        match f.replacement.as_deref() {
            Some("") => tr("Remove “%1”").replace("%1", original),
            Some(s) => format!("{original} → {s}"),
            None => tr("Select “%1”").replace("%1", original),
        }
    }

    fn adjacent(&self, selection: &Range<usize>, backwards: bool) -> Option<&Finding> {
        let rows = &self.findings;
        if backwards {
            let end = rows.partition_point(|f| f.range.end <= selection.start);
            rows[..end].last().or_else(|| rows.last())
        } else {
            let start = rows.partition_point(|f| f.range.start < selection.end);
            rows.get(start).or_else(|| rows.first())
        }
    }
}

impl DraftEditor {
    pub(in crate::drafts::editor) fn writing_review_commands(
        div: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        div.on_action(cx.listener(|this, _: &commands::CheckWriting, w, c| {
            this.check_writing(Visit::List, w, c);
        }))
        .on_action(
            cx.listener(|this, _: &commands::NextWritingSuggestion, w, c| {
                this.check_writing(Visit::Next, w, c);
            }),
        )
        .on_action(
            cx.listener(|this, _: &commands::PreviousWritingSuggestion, w, c| {
                this.check_writing(Visit::Previous, w, c);
            }),
        )
        .on_action(cx.listener(Self::choose))
        .capture_any_mouse_up(cx.listener(Self::prepare_menu))
    }

    pub(super) fn visit(&self, visit: Visit, w: &mut Window, c: &mut Context<Self>) {
        if matches!(visit, Visit::List) {
            self.review_proof(w, c);
            return;
        }
        let Some(report) = &self.proof.result else {
            return;
        };
        let Some(f) = report.adjacent(&self.selection(c), matches!(visit, Visit::Previous)) else {
            w.push_notification(Notification::info(tr("No writing suggestions.")), c);
            return;
        };
        self.input
            .update(c, |input, c| input.set_selected_range(f.range.clone(), c));
    }

    // GPUI invokes the menu builder inside an EditorState update. Read the
    // selection here, after right-button down placed the caret, to avoid
    // borrowing the input recursively when GPUI builds its menu.
    fn prepare_menu(&mut self, event: &MouseUpEvent, _: &mut Window, c: &mut Context<Self>) {
        if event.button == MouseButton::Right
            && let Some(report) = &self.proof.result
        {
            let state = self.input.read(c);
            self.proof.menu_row = report.hit(state, event.position);
            self.proof.menu_copyable = state.is_copyable();
        }
    }

    pub(in crate::drafts::editor) fn proof_menu(
        &self,
        editor: input::Editor,
        c: &Context<Self>,
    ) -> input::Editor {
        if !self.has_suggestions() {
            return editor;
        }
        let owner = c.weak_entity();
        editor.context_menu(move |menu, _, c| {
            let Some(owner) = owner.upgrade() else {
                return menu;
            };
            let editor = owner.read(c);
            let copy = editor.proof.menu_copyable;
            let editable = editor.writable().is_some();
            let mut menu = menu;
            if editable
                && let Some(report) = editor.proof.result.as_ref()
                && let Some(row) = editor.proof.menu_row
            {
                let f = &report.findings[row];
                let action = |choice| {
                    Box::new(Choose {
                        owner: owner.entity_id(),
                        revision: editor.proof.revision,
                        row,
                        choice,
                    })
                };
                menu = menu
                    .menu(report.change(f), action(Choice::Apply))
                    .menu(tr("Ignore once"), action(Choice::Ignore));
                if f.spelling {
                    menu = menu.menu(tr("Add to dictionary"), action(Choice::Learn));
                }
                menu = menu.separator();
            }
            // Editor::context_menu replaces the standard text commands.
            menu.menu_with_disabled(tr("Cut"), !copy || !editable, Box::new(input::Cut))
                .menu_with_disabled(tr("Copy"), !copy, Box::new(input::Copy))
                .menu_with_disabled(tr("Paste"), !editable, Box::new(input::Paste))
                .separator()
                .menu(tr("Select All"), Box::new(input::SelectAll))
        })
    }

    fn choose(&mut self, action: &Choose, w: &mut Window, c: &mut Context<Self>) {
        if action.owner != c.entity_id() || action.revision != self.proof.revision {
            return;
        }
        let Some(mut report) = self.proof.result.clone() else {
            return;
        };
        match action.choice {
            Choice::Apply => self.apply_finding(&report, action.row, w, c),
            Choice::Ignore | Choice::Learn => {
                self.dismiss_finding(
                    &mut report,
                    action.row,
                    action.choice == Choice::Learn,
                    w,
                    c,
                );
            }
        }
    }
}

impl Report {
    fn hit(&self, input: &input::EditorState, point: Point<Pixels>) -> Option<usize> {
        // GPUI moves the caret on a secondary click except within a selection.
        // Check glyph bounds too, so blank space beyond the line never matches.
        let selection = input.selected_range();
        let first = self
            .findings
            .partition_point(|f| f.range.end < selection.start);
        self.findings
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, f)| f.range.start <= selection.end)
            .find_map(|(index, f)| {
                let start = input.range_to_bounds(&(f.range.start..f.range.start))?;
                let end = input.range_to_bounds(&(f.range.end..f.range.end))?;
                (point.y >= start.top()
                    && point.y < end.bottom()
                    && (point.y >= start.bottom() || point.x >= start.left())
                    && (point.y < end.top() || point.x < end.left()))
                .then_some(index)
            })
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::library::Library;
    use crate::test_support;

    #[gpui_kit::test]
    fn keyboard_visits_marks_and_menu_checks_the_report(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = test_support::open(cx, |w, c| {
            c.new(|c| DraftEditor::new(Library::global(c), w, c))
        });
        let text = "é teh\nAnother teh";
        cx.update_window(window.into(), |_, w, c| {
            editor.focus_handle(c).focus(w, c);
            w.input(text, c);
        })
        .expect("type");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        let (tx, rx) = async_channel::bounded(1);
        editor.update(cx, |ed, _| ed.proof.worker = Some(tx));
        let press = |cx: &mut TestAppContext, key| {
            cx.update_window(window.into(), |_, w, c| w.press(key, c))
                .expect("key");
            cx.run_until_parked();
        };
        press(cx, "f8");
        let findings = [3..6, 15..18]
            .into_iter()
            .map(|range| Finding {
                range,
                spelling: true,
                line: 1,
                message: "typo".into(),
                replacement: Some("the".into()),
            })
            .collect();
        rx.try_recv()
            .expect("one check")
            .reply
            .try_send(findings)
            .expect("reply");
        cx.run_until_parked();
        let selection = |cx: &mut TestAppContext| cx.update(|c| editor.read(c).selection(c));
        assert_eq!(selection(cx), 3..6);
        press(cx, "shift-f8");
        assert_eq!(selection(cx), 15..18);
        press(cx, "f8");
        assert_eq!(selection(cx), 3..6);
        press(cx, "f8");
        assert_eq!(selection(cx), 15..18);
        let mut choice = Choose {
            owner: editor.entity_id(),
            revision: cx.update(|c| editor.read(c).proof.revision),
            row: 0,
            choice: Choice::Ignore,
        };
        cx.update_window(window.into(), |_, w, c| {
            w.render_frame(c);
            assert!(!w.has_active_dialog(c));
            editor.update(c, |ed, c| {
                let input = ed.input.read(c);
                let rect = input.range_to_bounds(&(15..18)).expect("visible");
                let report = ed.proof.result.as_ref().expect("report");
                assert_eq!(report.hit(input, rect.center()), Some(1));
                assert_eq!(report.hit(input, rect.top_right()), None);
                ed.choose(&choice, w, c);
                choice.choice = Choice::Apply;
                // The old row now points at another word.
                ed.choose(&choice, w, c);
                assert_eq!(ed.action_text(c), text);
                choice.revision = ed.proof.revision;
                ed.choose(&choice, w, c);
            });
        })
        .expect("menu");
        cx.run_until_parked();
        assert_eq!(
            cx.update(|c| editor.read(c).action_text(c)),
            "é teh\nAnother the"
        );
        press(cx, "secondary-z");
        assert_eq!(cx.update(|c| editor.read(c).action_text(c)), text);
    }

    // On Linux the native context menu uses GPUI's testable popup. The other
    // backends would enter an OS menu loop, outside the test window.
    #[cfg(target_os = "linux")]
    #[gpui_kit::test]
    fn right_click_opens_the_actual_editor_menu(cx: &mut TestAppContext) {
        use gpui_kit::MouseDownEvent;
        use gpui_kit::PlatformInput;
        let _dir = test_support::init(cx, &[]);
        let (window, editor) = test_support::open(cx, |w, c| {
            c.new(|c| DraftEditor::new(Library::global(c), w, c))
        });
        cx.update_window(window.into(), |_, w, c| {
            editor.focus_handle(c).focus(w, c);
            w.input("teh word", c);
        })
        .expect("type");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        editor.update(cx, |ed, c| {
            ed.mark_report(
                Rc::new(Report {
                    id: ed.writable().expect("draft"),
                    text: "teh word".into(),
                    findings: vec![Finding {
                        range: 0..3,
                        spelling: true,
                        line: 1,
                        message: "typo".into(),
                        replacement: Some("the".into()),
                    }],
                }),
                c,
            );
        });
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            w.render_frame(c);
            let position = editor
                .read(c)
                .input
                .read(c)
                .range_to_bounds(&(0..3))
                .expect("word")
                .center();
            w.simulate_mouse_move(position, c);
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button: MouseButton::Right,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button: MouseButton::Right,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
        })
        .expect("right click");
        cx.run_until_parked();
        assert_eq!(cx.update(|c| editor.read(c).proof.menu_row), Some(0));
        for key in ["down", "enter"] {
            cx.update_window(window.into(), |_, w, c| {
                w.render_frame(c);
                w.press(key, c);
            })
            .expect("choose correction");
            cx.run_until_parked();
        }
        assert_eq!(cx.update(|c| editor.read(c).action_text(c)), "the word");
    }
}
