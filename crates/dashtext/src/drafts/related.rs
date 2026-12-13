//! Browse a system tag without importing the referenced files or web pages.
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::ClipboardItem;
use gpui_kit::ScrollHandle;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::Task;
use gpui_kit::WeakEntity;
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::input::InputState;
use gpui_kit::component::input::MoveDown;
use gpui_kit::component::input::MoveUp;

use super::tools::buttons;
use super::tools::field;
use super::*;
use crate::i18n::tr;
use crate::omatags;

#[derive(Default)]
struct Results {
    status: &'static str,
    selected: usize,
    scroll: ScrollHandle,
    tag: String,
    choices: Vec<String>,
    rows: Vec<Row>,
    pending: Option<Task<()>>,
}

#[derive(Clone)]
struct Row {
    id: String,
    label: String,
    draft: Option<DraftId>,
    target: String,
}

fn row(hit: omatags::Hit, cx: &App) -> Option<Row> {
    let target = hit.target?;
    let mut draft = None;
    let label = match (hit.kind.as_str(), hit.status.as_str()) {
        ("draft", "reference") => {
            let id = target.strip_prefix("default:")?.parse().ok()?;
            let note = Library::global(cx).read(cx).draft(id).ok()??;
            if note.folder() == Folder::Trash {
                return None;
            }
            draft = Some(id);
            tr("Open draft · %1").replace("%1", &note.title().chars().take(80).collect::<String>())
        }
        ("file", "present") => tr("Copy path · %1").replace("%1", &target),
        ("url", "reference") => tr("Copy URL · %1").replace("%1", &target),
        _ => return None,
    };
    Some(Row {
        id: hit.id,
        label,
        draft,
        target,
    })
}

fn search(results: &Rc<RefCell<Results>>, name: String, window: &mut Window, cx: &mut App) {
    let weak = Rc::downgrade(results);
    let mut state = results.borrow_mut();
    state.rows.clear();
    state.selected = 0;
    state.tag.clear();
    state.tag.clone_from(&name);
    state.status = tr("Looking for related items…");
    state.pending = Some(window.spawn(cx, async move |cx| {
        let found = cx
            .background_spawn(async move { omatags::find(&name) })
            .await;
        _ = cx.update(|w, c| {
            let Some(results) = weak.upgrade() else {
                return;
            };
            let mut state = results.borrow_mut();
            if let Ok(hits) = found {
                let truncated = hits.len() > 50;
                state.rows = hits
                    .into_iter()
                    .take(50)
                    .filter_map(|hit| row(hit, c))
                    .collect();
                state.scroll.scroll_to_item(0);
                state.status = if truncated {
                    tr("First 50 matches checked. Choose a more specific tag to narrow the list.")
                } else if state.rows.is_empty() {
                    tr("No available drafts, files or URLs.")
                } else {
                    tr("Select a draft to open it or copy a path or URL.")
                };
            } else {
                state.status = tr("Couldn’t search Omatags. Check the tag and try again.");
            }
            w.refresh();
        });
    }));
    window.refresh();
}

fn suggest(results: &Rc<RefCell<Results>>, query: String, w: &mut Window, c: &mut App) {
    let weak = Rc::downgrade(results);
    let mut state = results.borrow_mut();
    state.rows.clear();
    state.selected = 0;
    state.tag.clear();
    state.choices.clear();
    state.status = tr("Type a tag and press Enter, or choose a suggestion.");
    state.pending = Some(w.spawn(c, async move |cx| {
        cx.background_executor().timer(omatags::DELAY).await;
        let result = cx
            .background_spawn(async move {
                let choices = omatags::suggest(&query)?;
                let key = omatags::key(&query);
                Ok::<_, anyhow::Error>(
                    choices
                        .names
                        .into_iter()
                        .filter(|s| !choices.legacy || omatags::key(s).starts_with(&key))
                        .take(6)
                        .collect::<Vec<_>>(),
                )
            })
            .await;
        _ = cx.update(|w, _| {
            let Some(results) = weak.upgrade() else {
                return;
            };
            let mut state = results.borrow_mut();
            if let Ok(names) = result {
                state.choices = names;
            } else {
                state.status = tr("Check that Omatags is installed and initialized.");
            }
            w.refresh();
        });
    }));
    w.refresh();
}

fn activate(row: &Row, owner: &WeakEntity<DraftsWindow>, w: &mut Window, c: &mut App) {
    if let Some(id) = row.draft {
        w.close_dialog(c);
        _ = owner.update(c, |this, c| this.open_id(id, w, c));
    } else {
        c.write_to_clipboard(ClipboardItem::new_string(row.target.clone()));
        w.push_notification(Notification::info(tr("Copied")), c);
    }
}

fn step(results: &RefCell<Results>, forward: bool, w: &mut Window, c: &mut App) {
    let mut state = results.borrow_mut();
    let len = state.rows.len();
    if len == 0 {
        return;
    }
    c.stop_propagation();
    state.selected = (state.selected + if forward { 1 } else { len - 1 }) % len;
    state.scroll.scroll_to_item(state.selected);
    w.refresh();
}

fn search_field(input: &Entity<InputState>, results: &Rc<RefCell<Results>>) -> impl IntoElement {
    let up = Rc::clone(results);
    let down = Rc::clone(results);
    div()
        .capture_action(move |_: &MoveUp, w, c| step(&up, false, w, c))
        .capture_action(move |_: &MoveDown, w, c| step(&down, true, w, c))
        .child(Input::new(input))
}

pub(super) fn browse(window: &mut Window, cx: &mut Context<DraftsWindow>) {
    let owner = cx.weak_entity();
    let results = Rc::new(RefCell::new(Results::default()));
    let input = field("", tr("Tag name"), window, cx);
    let focus = input.focus_handle(cx);
    let weak = Rc::downgrade(&results);
    let subscription = window.subscribe(&input, cx, move |input, event: &InputEvent, w, c| {
        if matches!(event, InputEvent::Change)
            && let Some(state) = weak.upgrade()
        {
            suggest(&state, input.read(c).value().trim().to_owned(), w, c);
        }
    });
    suggest(&results, String::new(), window, cx);
    window.open_dialog(cx, move |dialog, _, _| {
        let _keep_alive = &subscription;
        let state = results.borrow();
        let options = state.choices.iter().map(|name| {
            let results = Rc::clone(&results);
            let name = name.clone();
            Button::new(SharedString::from(name.clone()))
                .ghost()
                .small()
                .label(name.clone())
                .on_click(move |_, w, c| search(&results, name.clone(), w, c))
        });
        let rows = state.rows.iter().enumerate().map(|(i, item)| {
            let owner = owner.clone();
            let item = item.clone();
            Button::new(SharedString::from(item.id.clone()))
                .ghost()
                .small()
                .flex_none()
                .selected(i == state.selected)
                .label(item.label.clone())
                .tooltip(item.label.clone())
                .on_click(move |_, w, c| activate(&item, &owner, w, c))
        });
        let owner = owner.clone();
        let selected = state.rows.get(state.selected).cloned();
        let results = Rc::clone(&results);
        let query = input.clone();
        dialog
            .title(tr("Browse Omatags"))
            .child(search_field(&input, &results))
            .child(h_flex().flex_wrap().children(options))
            .when(!state.tag.is_empty(), |d| {
                d.child(div().text_sm().child(state.tag.clone()))
            })
            .child(state.status)
            .child(
                v_flex()
                    .id("related-items")
                    .max_h_48()
                    .overflow_y_scroll()
                    .track_scroll(&state.scroll)
                    .children(rows),
            )
            .footer(buttons(match &selected {
                None => tr("Find"),
                Some(row) if row.draft.is_some() => tr("Open"),
                Some(_) => tr("Copy"),
            }))
            .on_ok(move |_, w, c| {
                if let Some(row) = &selected {
                    activate(row, &owner, w, c);
                    return false;
                }
                let name = query.read(c).value().trim().to_owned();
                if !name.is_empty() {
                    search(&results, name, w, c);
                }
                false
            })
    });
    focus.focus(window, cx);
}
