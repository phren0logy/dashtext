//! Arrow selection is explicit in dialogs. Enter still saves typed names directly.
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Entity;
use gpui_kit::InteractiveElement as _;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement as _;
use gpui_kit::Styled as _;
use gpui_kit::Subscription;
use gpui_kit::Task;
use gpui_kit::Window;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::input::InputState;
use gpui_kit::component::input::MoveDown;
use gpui_kit::component::input::MoveUp;
use gpui_kit::component::v_flex;
use gpui_kit::div;
use gpui_kit::prelude::FluentBuilder as _;

use super::omatags;
use crate::i18n::tr;

#[derive(Default)]
struct State {
    selected: Option<usize>,
    choices: Option<omatags::Choices>,
    lookup: Option<Task<()>>,
}

pub struct DialogSuggestions {
    input: Entity<InputState>,
    local: Option<Vec<String>>,
    state: Rc<RefCell<State>>,
    _subscription: Subscription,
}

impl DialogSuggestions {
    pub fn new(
        input: &Entity<InputState>,
        local: Option<Vec<String>>,
        initial: Option<omatags::Choices>,
        w: &mut Window,
        c: &mut App,
    ) -> Self {
        let state = Rc::new(RefCell::new(State {
            choices: initial,
            ..State::default()
        }));
        let weak = Rc::downgrade(&state);
        let is_local = local.is_some();
        let subscription = w.subscribe(input, c, move |input, event: &InputEvent, w, c| {
            if !matches!(event, InputEvent::Change | InputEvent::Focus) {
                return;
            }
            let Some(state) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.selected = None;
            w.refresh();
            if (is_local && crate::preferences::Preferences::current(c).tag_source != 1)
                || state.choices.as_ref().is_some_and(|choices| choices.legacy)
                || (!is_local && matches!(event, InputEvent::Focus))
            {
                return;
            }
            let query = super::query(&input, c);
            state.choices = None;
            let weak = std::rc::Weak::clone(&weak);
            state.lookup = Some(w.spawn(c, async move |cx| {
                cx.background_executor().timer(omatags::DELAY).await;
                let result = cx
                    .background_spawn(async move {
                        if is_local {
                            super::local_choices(query.trim_start_matches('#'))
                        } else {
                            omatags::suggest(&query)
                        }
                    })
                    .await;
                if let Ok(choices) = result {
                    _ = cx.update(|w, _| {
                        if let Some(state) = weak.upgrade() {
                            state.borrow_mut().choices = Some(choices);
                            w.refresh();
                        }
                    });
                }
            }));
        });
        Self {
            input: input.clone(),
            local,
            state,
            _subscription: subscription,
        }
    }

    fn names<'a>(&'a self, state: &'a State, cx: &App) -> Vec<&'a String> {
        if let Some(local) = &self.local {
            super::suggestions(&self.input, local, state.choices.as_ref(), cx)
        } else if let Some(system) = &state.choices {
            super::system_suggestions(&self.input, system, cx)
        } else {
            vec![]
        }
    }

    pub fn label(&self, c: &App) -> &'static str {
        let state = self.state.borrow();
        if state
            .selected
            .is_some_and(|index| index < self.names(&state, c).len())
        {
            tr("Add tags")
        } else {
            tr("Save")
        }
    }

    pub fn accept(&self, w: &mut Window, c: &mut App) -> bool {
        let mut state = self.state.borrow_mut();
        let Some(index) = state.selected.take() else {
            return false;
        };
        let names = self.names(&state, c);
        let Some(tag) = names.get(index) else {
            return false;
        };
        super::complete(&self.input, tag, w, c);
        true
    }

    pub fn render(&self, disabled: bool, cx: &App) -> impl IntoElement {
        let state = self.state.borrow();
        let names = if disabled {
            vec![]
        } else {
            self.names(&state, cx)
        };
        let count = names.len();
        let input = self.input.clone();
        let tab = Rc::clone(&self.state);
        let option = names
            .get(state.selected.unwrap_or_default())
            .map(|tag| (*tag).clone());
        let up = Rc::clone(&self.state);
        let down = Rc::clone(&self.state);
        v_flex()
            .gap_1()
            .capture_action(move |_: &gpui_kit::component::input::IndentInline, w, c| {
                if let Some(name) = &option
                    && (tab.borrow().selected.is_some() || !super::query(&input, c).is_empty())
                {
                    c.stop_propagation();
                    super::complete(&input, name, w, c);
                }
            })
            .capture_action(move |_: &MoveUp, w, c| step(&up, count, false, w, c))
            .capture_action(move |_: &MoveDown, w, c| step(&down, count, true, w, c))
            .child(Input::new(&self.input).disabled(disabled))
            .when(count > 0, |view| {
                view.child(h_flex().flex_wrap().children(super::suggestion_buttons(
                    &self.input,
                    names,
                    state.selected,
                )))
                .child(div().text_xs().child(tr(
                    "↑ ↓ choose · Tab completes · Enter adds selection or saves",
                )))
            })
    }
}

fn step(state: &RefCell<State>, count: usize, forward: bool, w: &mut Window, c: &mut App) {
    if count == 0 {
        return;
    }
    c.stop_propagation();
    let mut state = state.borrow_mut();
    let current = state.selected.filter(|i| *i < count);
    state.selected = Some(if forward {
        current.map_or(0, |i| (i + 1) % count)
    } else {
        current.map_or(count - 1, |i| (i + count - 1) % count)
    });
    w.refresh();
}

#[cfg(test)]
mod tests {
    use gpui_kit::AppContext as _;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use crate::drafts::DraftsWindow;
    use crate::library::Library;
    use crate::test_support;

    #[gpui_kit::test]
    fn local_tags_accept_then_save_without_a_mouse(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["Seed"]);
        let id = cx.update(|cx| {
            Library::global(cx).update(cx, |library, cx| {
                library
                    .create_tagged("Source", false, "work/calls, work/notes", cx)
                    .expect("seed tags");
                library
                    .create_tagged("Current", false, "existing", cx)
                    .expect("create draft")
                    .id()
            })
        });
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update_window(window.into(), |_, w, c| {
            drafts.update(c, |view, c| view.open_id(id, w, c));
        })
        .expect("open current draft");
        cx.run_until_parked();
        for key in ["secondary-shift-t", "work/", "up", "enter", "work/", "tab"] {
            cx.update_window(window.into(), |_, w, c| {
                if key == "work/" {
                    w.input(key, c);
                } else {
                    w.press(key, c);
                }
            })
            .expect("type");
            cx.run_until_parked();
        }
        let tags = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                Library::global(cx)
                    .read(cx)
                    .draft(id)
                    .expect("fetch")
                    .expect("draft")
                    .tags()
                    .to_owned()
            })
        };
        assert_eq!(tags(cx), ["existing"]);
        cx.update_window(window.into(), |_, w, c| w.press("enter", c))
            .expect("save");
        cx.run_until_parked();
        assert_eq!(tags(cx), ["existing", "work/calls", "work/notes"]);
    }
}
