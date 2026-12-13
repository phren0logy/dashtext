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
use gpui_kit::component::input::MovePageDown;
use gpui_kit::component::input::MovePageUp;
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
    suggestion: Option<usize>,
    hits: Vec<omatags::Hit>,
    page: usize,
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

const PAGE_SIZE: usize = 50;

impl Results {
    fn clear(&mut self) {
        self.rows.clear();
        self.choices.clear();
        self.hits.clear();
        self.page = 0;
        self.selected = 0;
        self.suggestion = None;
        self.tag.clear();
    }

    fn pages(&self) -> usize {
        self.hits.len().div_ceil(PAGE_SIZE)
    }

    // Keep the bounded CLI response in memory. Only resolve draft references on
    // the requested page, including pages after an entirely unavailable one.
    fn load_page(&mut self, page: usize, cx: &App) {
        self.page = page.min(self.pages().saturating_sub(1));
        self.rows = self
            .hits
            .iter()
            .skip(self.page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .filter_map(|hit| row(hit, cx))
            .collect();
        self.selected = 0;
        self.scroll.scroll_to_item(0);
        self.status = if self.rows.is_empty() {
            tr("No available drafts, files or URLs.")
        } else {
            tr("Select a draft to open it or copy a path or URL.")
        };
    }

    fn step(&mut self, forward: bool) -> bool {
        let count = self.rows.len();
        if count > 0 {
            self.selected = (self.selected + if forward { 1 } else { count - 1 }) % count;
            self.scroll.scroll_to_item(self.selected);
            return true;
        }
        let count = self.choices.len();
        if count == 0 {
            return false;
        }
        self.suggestion = Some(if forward {
            self.suggestion.map_or(0, |i| (i + 1) % count)
        } else {
            self.suggestion
                .map_or(count - 1, |i| (i + count - 1) % count)
        });
        true
    }
}

fn row(hit: &omatags::Hit, cx: &App) -> Option<Row> {
    let target = hit.target.as_ref()?;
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
        ("file", "present") => tr("Copy path · %1").replace("%1", target),
        ("url", "reference") => tr("Copy URL · %1").replace("%1", target),
        _ => return None,
    };
    Some(Row {
        id: hit.id.clone(),
        label,
        draft,
        target: target.clone(),
    })
}

fn search(results: &Rc<RefCell<Results>>, name: String, window: &mut Window, cx: &mut App) {
    let weak = Rc::downgrade(results);
    let mut state = results.borrow_mut();
    state.clear();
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
                state.hits = hits;
                state.load_page(0, c);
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
    state.clear();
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
    if results.borrow_mut().step(forward) {
        c.stop_propagation();
        w.refresh();
    }
}

fn page(results: &RefCell<Results>, forward: bool, w: &mut Window, c: &mut App) {
    let mut state = results.borrow_mut();
    if state.pages() < 2 {
        return;
    }
    c.stop_propagation();
    let next = if forward {
        state.page + 1
    } else {
        state.page.saturating_sub(1)
    };
    if next < state.pages() && next != state.page {
        state.load_page(next, c);
        w.refresh();
    }
}

fn pager(results: &Rc<RefCell<Results>>, state: &Results) -> impl IntoElement {
    let prev = Rc::clone(results);
    let next = Rc::clone(results);
    let count = format!("{} / {}", state.page + 1, state.pages());
    h_flex()
        .items_center()
        .justify_between()
        .child(
            Button::new("previous-page")
                .small()
                .ghost()
                .label(tr("Previous page"))
                .disabled(state.page == 0)
                .on_click(move |_, w, c| page(&prev, false, w, c)),
        )
        .child(
            div()
                .text_xs()
                .child(tr("Page %1 · Page Up / Page Down").replace("%1", &count)),
        )
        .child(
            Button::new("next-page")
                .small()
                .ghost()
                .label(tr("Next page"))
                .disabled(state.page + 1 >= state.pages())
                .on_click(move |_, w, c| page(&next, true, w, c)),
        )
}

fn search_field(input: &Entity<InputState>, results: &Rc<RefCell<Results>>) -> impl IntoElement {
    let up = Rc::clone(results);
    let down = Rc::clone(results);
    let prev = Rc::clone(results);
    let next = Rc::clone(results);
    div()
        .capture_action(move |_: &MoveUp, w, c| step(&up, false, w, c))
        .capture_action(move |_: &MoveDown, w, c| step(&down, true, w, c))
        .capture_action(move |_: &MovePageUp, w, c| page(&prev, false, w, c))
        .capture_action(move |_: &MovePageDown, w, c| page(&next, true, w, c))
        .child(Input::new(input))
}

pub(super) fn browse(window: &mut Window, cx: &mut Context<DraftsWindow>) {
    let owner = cx.weak_entity();
    window
        .spawn(cx, async move |cx| {
            if !cx
                .background_spawn(async { !cfg!(test) && omatags::summon_browser() })
                .await
            {
                _ = cx.update(|w, c| compatibility_browser(owner, w, c));
            }
        })
        .detach();
}

fn compatibility_browser(owner: WeakEntity<DraftsWindow>, window: &mut Window, cx: &mut App) {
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
        let options = state.choices.iter().enumerate().map(|(i, name)| {
            let results = Rc::clone(&results);
            let name = name.clone();
            Button::new(SharedString::from(name.clone()))
                .ghost()
                .small()
                .selected(state.suggestion == Some(i))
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
        let suggestion = state.suggestion.and_then(|i| state.choices.get(i)).cloned();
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
            .when(state.pages() > 1, |d| d.child(pager(&results, &state)))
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
                let name = suggestion
                    .clone()
                    .unwrap_or_else(|| query.read(c).value().trim().to_owned());
                if !name.is_empty() {
                    search(&results, name, w, c);
                }
                false
            })
    });
    focus.focus(window, cx);
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;

    #[test]
    fn arrows_choose_suggestions_only_after_explicit_selection() {
        let mut results = Results {
            choices: vec!["Travel".into(), "Trees".into()],
            ..Results::default()
        };
        assert_eq!(results.suggestion, None);
        assert!(results.step(true));
        assert_eq!(results.suggestion, Some(0));
        assert!(results.step(false));
        assert_eq!(results.suggestion, Some(1));
        results.clear();
        assert!(!results.step(false));
        assert_eq!(results.suggestion, None);
    }

    #[gpui_kit::test]
    fn paging_reaches_matches_after_unavailable_items(cx: &mut TestAppContext) {
        let mut results = Results::default();
        for n in 0..PAGE_SIZE {
            results.hits.push(omatags::Hit {
                id: n.to_string(),
                kind: "file".into(),
                status: "missing".into(),
                target: None,
            });
        }
        for (kind, status, target) in [
            ("file", "present", "/tmp/Example"),
            ("url", "reference", "https://example.com/"),
            (
                "draft",
                "reference",
                "other:00000000-0000-0000-0000-000000000000",
            ),
        ] {
            results.hits.push(omatags::Hit {
                id: kind.into(),
                kind: kind.into(),
                status: status.into(),
                target: Some(target.into()),
            });
        }
        cx.update(|cx| {
            results.load_page(0, cx);
            assert_eq!(results.pages(), 2);
            assert!(results.rows.is_empty());
            results.load_page(1, cx);
            assert_eq!(results.rows.len(), 2);
            assert_eq!(results.rows.first().expect("file").target, "/tmp/Example");
            assert!(results.step(false));
            assert_eq!(
                results.rows.get(results.selected).expect("url").target,
                "https://example.com/"
            );
            results.load_page(0, cx);
            assert_eq!(results.selected, 0);
            assert!(results.rows.is_empty());
        });
    }
}
