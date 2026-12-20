//! Local collection filters follow Heddly's Tab-to-pin convention.
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputState;
use gpui_kit::component::input::MoveDown;
use gpui_kit::component::input::MoveUp;

use super::*;

fn complete(input: &Entity<InputState>, query: &str, w: &mut Window, c: &mut App) {
    input.update(c, |field, c| field.replace_all(query.to_owned(), w, c));
    input.focus_handle(c).focus(w, c);
}

pub(super) fn view(inbox: &Rc<Inbox>, input: &Entity<InputState>) -> impl IntoElement {
    let up = Rc::clone(inbox);
    let down = Rc::clone(inbox);
    let options = inbox.live.suggestions();
    let first = options.first().map(|choice| choice.query.clone());
    let field = input.clone();
    let typed = !inbox.live.filter.borrow().ends_with(char::is_whitespace)
        && !inbox.live.filter.borrow().is_empty();
    v_flex()
        .gap_1()
        .child(
            div()
                .capture_action(move |_: &MoveUp, w, _| up.live.step(false, w))
                .capture_action(move |_: &MoveDown, w, _| down.live.step(true, w))
                .capture_action(move |_: &gpui_kit::component::input::IndentInline, w, c| {
                    if typed && let Some(query) = first.as_deref() {
                        c.stop_propagation();
                        w.prevent_default();
                        complete(&field, query, w, c);
                    }
                })
                .child(Input::new(input)),
        )
        .when(!options.is_empty(), |v| {
            v.child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .children(options.into_iter().map(|choice| {
                        let field = input.clone();
                        Button::new(SharedString::from(format!("collection-tag-{}", choice.tag)))
                            .ghost()
                            .small()
                            .label(format!("#{} · {}", truncate(&choice.tag, 24), choice.count))
                            .tooltip(choice.tag)
                            .on_click(move |_, w, c| complete(&field, &choice.query, w, c))
                    })),
            )
        })
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn tab_pins_two_tags_in_the_same_filter(cx: &mut gpui_kit::TestAppContext) {
        let dir = test_support::init(cx, &[]);
        std::fs::write(
            dir.path().join("note.md"),
            "---\ntype: Note\ntitle: Pilot\ntags: [Work/Plan, Team]\n---\n",
        )
        .expect("note");
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let inbox = Rc::new(Inbox {
            paths: Paths::in_dir(dir.path()),
            folder: dir.path().to_owned(),
            mode: Mode::Collections,
            live: live::Live::default(),
            count: Cell::new(None),
        });
        cx.update_window(window.into(), |_, w, c| {
            live::Live::start(&inbox, w, c);
            let (input, subscription) = Inbox::filter(&inbox, w, c);
            let owner = Rc::clone(&inbox);
            let focus = input.focus_handle(c);
            w.open_dialog(c, move |dialog, _, _| {
                let _keep_alive = &subscription;
                dialog.child(view(&owner, &input))
            });
            focus.focus(w, c);
        })
        .expect("filter");
        cx.run_until_parked();
        for key in ["pilot #wo", "tab", "#te", "tab"] {
            cx.update_window(window.into(), |_, w, c| {
                if key == "tab" {
                    w.press(key, c);
                } else {
                    w.input(key, c);
                }
            })
            .expect("key");
            cx.run_until_parked();
        }
        assert_eq!(
            inbox.live.filter.borrow().as_str(),
            "pilot #Work/Plan #Team "
        );
    }
}
