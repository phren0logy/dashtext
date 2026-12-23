//! Searchable draft chooser shared by capture, navigation and batch commands.
use std::collections::HashSet;

use dashtext_core::Draft;
use dashtext_core::DraftId;
use dashtext_core::Scope;
use dashtext_core::Sort;
use dashtext_core::SortKey;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::ElementId;
use gpui_kit::Focusable as _;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement as _;
use gpui_kit::Styled as _;
use gpui_kit::Task;
use gpui_kit::Window;
use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::list::List;
use gpui_kit::component::list::ListDelegate;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::list::ListState;
use gpui_kit::component::notification::Notification;
use gpui_kit::div;

use crate::dialogs::Dialogs as _;
use crate::i18n::tr;
use crate::library::Library;

pub struct Entry {
    pub id: DraftId,
    pub label: String,
    search: String,
}

impl Entry {
    pub fn new(d: &Draft, prefix: &str) -> Self {
        Self::from_title(d.id(), d.title(), &d.tags().join(" "), prefix)
    }

    fn from_title(id: DraftId, title: &str, tags: &str, prefix: &str) -> Self {
        let label = format!("{prefix}{title:.80}");
        let search = format!("{title} {tags}").to_lowercase();
        Self { id, label, search }
    }
}

pub fn append_entries(
    library: &Library,
    exclude: Option<DraftId>,
    stars: &HashSet<DraftId>,
    recent: &[DraftId],
) -> anyhow::Result<Vec<Entry>> {
    let pins = library.pins()?;
    let mut entries = library.recent_titles(|id, title, tags| {
        let prefix = if stars.contains(&id) {
            "★  "
        } else if recent.contains(&id) {
            "↶  "
        } else if pins.contains(&id) {
            "📌  "
        } else {
            ""
        };
        Entry::from_title(id, title, tags, prefix)
    })?;
    if let Some(source) = exclude {
        entries.retain(|entry| entry.id != source);
    }
    // Preserve access order within each group and pinned-first ties among favorites.
    if !stars.is_empty() || !recent.is_empty() || !pins.is_empty() {
        entries.sort_by_key(|entry| {
            let rank = if stars.contains(&entry.id) {
                0
            } else {
                recent
                    .iter()
                    .position(|id| *id == entry.id)
                    .map_or(usize::MAX, |n| n + 1)
            };
            (rank, !pins.contains(&entry.id))
        });
    }
    Ok(entries)
}

pub fn recent(library: &Library) -> anyhow::Result<(Vec<Draft>, HashSet<DraftId>)> {
    let mut notes = library.drafts(
        Scope::All,
        Sort {
            key: SortKey::Accessed,
            ..Sort::default()
        },
    )?;
    let pins = library.pins()?;
    notes.sort_by_key(|d| !pins.contains(&d.id()));
    Ok((notes, pins))
}

type Pick = Box<dyn Fn(DraftId, &mut Window, &mut App)>;
pub struct Picker {
    entries: Vec<Entry>,
    matches: Vec<usize>,
    selected: Option<IndexPath>,
    pick: Option<Pick>,
    checked: HashSet<DraftId>,
}

impl Picker {
    pub fn list(
        entries: Vec<Entry>,
        pick: Option<Pick>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<ListState<Self>> {
        let picker = Self {
            matches: (0..entries.len()).collect(),
            entries,
            pick,
            selected: None,
            checked: HashSet::new(),
        };
        cx.new(|cx| {
            let mut list = ListState::new(picker, window, cx).searchable(true);
            list.set_selected_index(Some(IndexPath::new(0)), window, cx);
            list
        })
    }
    pub fn ids(&self) -> Vec<DraftId> {
        self.entries
            .iter()
            .filter(|e| self.checked.contains(&e.id))
            .map(|e| e.id)
            .collect()
    }
    pub fn select_matches(&mut self) {
        let matching = self
            .matches
            .iter()
            .filter_map(|&ix| self.entries.get(ix).map(|e| e.id));
        if matching.clone().all(|id| self.checked.contains(&id)) {
            for id in matching {
                self.checked.remove(&id);
            }
        } else {
            self.checked.extend(matching);
        }
    }
    fn entry(&self, ix: IndexPath) -> Option<&Entry> {
        self.entries.get(*self.matches.get(ix.row)?)
    }
}

use gpui_kit::Entity;
pub fn choose(
    title: &'static str,
    entries: Vec<Entry>,
    window: &mut Window,
    cx: &mut App,
    pick: impl Fn(DraftId, &mut Window, &mut App) + 'static,
) {
    if entries.is_empty() {
        window.push_notification(Notification::info(tr("No matching drafts.")), cx);
        return;
    }
    let list = Picker::list(entries, Some(Box::new(pick)), window, cx);
    let focus = list.focus_handle(cx);
    window.show_dialog(cx, move |dialog, _, _| {
        dialog.title(title).child(
            List::new(&list)
                .search_placeholder(tr("Search titles and tags…"))
                .h_56(),
        )
    });
    focus.focus(window, cx);
}

fn score(text: &str, query: &str) -> Option<usize> {
    if let Some(pos) = text.find(query) {
        return Some(pos);
    }
    let mut chars = text.chars();
    let mut cost = 1000;
    for needle in query.chars() {
        cost += chars.position(|ch| ch == needle)?;
    }
    Some(cost)
}

impl ListDelegate for Picker {
    type Item = ListItem;
    fn items_count(&self, _: usize, _: &App) -> usize {
        self.matches.len()
    }
    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        let query = query.trim().to_lowercase();
        let mut scored: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| score(&e.search, &query).map(|cost| (cost, i)))
            .collect();
        scored.sort_unstable();
        self.matches = scored.into_iter().map(|(_, i)| i).collect();
        let list = cx.weak_entity();
        window.defer(cx, move |w, c| {
            _ = list.update(c, |list, c| {
                let selected = (!list.delegate().matches.is_empty()).then_some(IndexPath::new(0));
                list.set_selected_index(selected, w, c);
                c.notify();
            });
        });
        cx.notify();
        Task::ready(())
    }
    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div().p_4().child(tr("No matching drafts"))
    }
    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let e = self.entry(ix)?;
        let prefix = if self.pick.is_some() {
            ""
        } else if self.checked.contains(&e.id) {
            "[x]  "
        } else {
            "[  ]  "
        };
        Some(
            ListItem::new(ElementId::Uuid(e.id.as_uuid()))
                .py_2()
                .child(div().truncate().child(format!("{prefix}{}", e.label))),
        )
    }
    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }
    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(id) = self.selected.and_then(|ix| self.entry(ix)).map(|e| e.id) else {
            return;
        };
        if let Some(pick) = self.pick.take() {
            window.close_dialog(cx);
            window.defer(cx, move |w, c| pick(id, w, c));
        } else {
            if !self.checked.insert(id) {
                self.checked.remove(&id);
            }
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn append_ranks_destinations_and_searches_beyond_the_label(cx: &mut gpui_kit::TestAppContext) {
        let heading = format!("# {}Éclair", "β".repeat(80));
        let _dir = crate::test_support::init(cx, &["Pin", "Recent", &heading, "Other", "Source"]);
        cx.update(|cx| {
            let library = Library::global(cx);
            let lib = library.read(cx);
            let (drafts, _) = recent(lib).expect("drafts");
            let [source, other, star, last, pin]: &[Draft; 5] =
                drafts.as_slice().try_into().expect("five drafts");
            lib.toggle_pin(pin.id()).expect("pin");
            let rows = append_entries(
                lib,
                Some(source.id()),
                &HashSet::from([star.id()]),
                &[last.id(), star.id()],
            )
            .expect("entries");
            assert_eq!(
                rows.iter().map(|row| row.id).collect::<Vec<_>>(),
                [star.id(), last.id(), pin.id(), other.id()]
            );
            assert_eq!(rows[0].label, format!("★  {}", "β".repeat(80)));
            assert!(rows[0].search.contains("éclair"));
            assert_eq!(rows[1].label, "↶  Recent");
            assert_eq!(rows[2].label, "📌  Pin");
        });
    }

    #[test]
    fn fuzzy_search_preserves_character_order() {
        assert!(score("résumé reading", "résrd").is_some());
        assert_eq!(score("notes", "tsn"), None);
        assert!(score("abc", "abc") < score("a b c", "abc"));
    }
}
