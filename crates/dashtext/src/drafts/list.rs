use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::HashSet;

use dashtext_core::Draft;
use dashtext_core::DraftId;
use dashtext_core::Scope;
use dashtext_core::SearchQuery;
use dashtext_core::Sort;
use dashtext_core::Workspace;
use gpui_kit::App;
use gpui_kit::ClickEvent;
use gpui_kit::Context;
use gpui_kit::ElementId;
use gpui_kit::Entity;
use gpui_kit::FontWeight;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement as _;
use gpui_kit::Render;
use gpui_kit::SharedString;
use gpui_kit::Styled as _;
use gpui_kit::Task;
use gpui_kit::Window;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::IndexPath;
use gpui_kit::component::SelectionKey;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::list::List;
use gpui_kit::component::list::ListDelegate;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::list::ListState;
use gpui_kit::component::v_flex;
use gpui_kit::div;
use gpui_kit::prelude::FluentBuilder as _;

use crate::i18n::tr;
use crate::time_format;

/// Longest preview shown under a draft's title, in characters.
const PREVIEW_CHARS: usize = 160;
/// Reserve space for the modification date even with a long list of tags.
const VISIBLE_LABELS: usize = 2;

/// Presents the drafts of one scope, filtered by the search field.
///
/// The list owns presentation and search matching; the drafts window owns
/// which scope is loaded and what happens when a row is chosen.
pub struct DraftList {
    scope: Scope,
    pub(super) pins: HashSet<DraftId>,
    selected: Option<IndexPath>,
    /// A click without modifiers opens its draft for editing. The list only
    /// reports that a row was selected, as it does for the arrow keys.
    pub(super) plain_click: bool,
    rows: Vec<Row>,
    query: SearchQuery,
    // Preserve spelling, operators and quoted phrases for New Workspace.
    pub(super) search_text: String,
    saved: SearchQuery,
    hide_previews: bool,
    /// Indices into `rows` that match `query`, in display order.
    matches: Vec<usize>,
}

/// Searching and sorting need only the draft and its searchable text.
struct Row {
    draft: Draft,
    display: OnceCell<Box<RowDisplay>>,
    /// Only keep a second copy when lowercasing actually changes the text.
    lowercase: Option<Box<str>>,
}

/// Format only rows the virtual list requests, then reuse them on hover and scroll.
struct RowDisplay {
    title: SharedString,
    preview: SharedString,
    date: SharedString,
    labels: Vec<SharedString>,
    more_labels: Option<SharedString>,
}

impl RowDisplay {
    fn new(draft: &Draft) -> Self {
        let label_count = draft.tags().len() + usize::from(draft.source().is_some());
        Self {
            labels: draft
                .source()
                .map(|source| SharedString::from(tr("From %1").replace("%1", source)))
                .into_iter()
                .chain(
                    draft
                        .tags()
                        .iter()
                        .map(|name| SharedString::from(format!("#{name}"))),
                )
                .take(VISIBLE_LABELS)
                .collect(),
            more_labels: (label_count > VISIBLE_LABELS)
                .then(|| format!("+{}", label_count - VISIBLE_LABELS).into()),
            title: draft.title().to_owned().into(),
            preview: draft.preview(PREVIEW_CHARS).into(),
            date: time_format::short(draft.modified_at()).into(),
        }
    }
}

impl Row {
    fn new(draft: Draft) -> Self {
        let lowercase = draft.content().to_lowercase();
        Self {
            display: OnceCell::new(),
            lowercase: (lowercase != draft.content()).then(|| lowercase.into_boxed_str()),
            draft,
        }
    }

    fn display(&self) -> &RowDisplay {
        self.display
            .get_or_init(|| Box::new(RowDisplay::new(&self.draft)))
    }

    fn search_text(&self) -> &str {
        self.lowercase
            .as_deref()
            .unwrap_or_else(|| self.draft.content())
    }

    fn display_title(&self) -> SharedString {
        if self.display().title.is_empty() {
            tr("Empty draft").into()
        } else {
            self.display().title.clone()
        }
    }

    // GPUI does not derive a list item's accessible name from its children.
    // Include the pin state at render time since it can change without a new draft.
    fn accessible_name(&self, pinned: bool) -> String {
        let mut name = self.display_title().to_string();
        if pinned {
            name.push_str(tr(", pinned"));
        }
        if self.draft.is_flagged() {
            name.push_str(tr(", flagged"));
        }
        if let Some(source) = self.draft.source() {
            name.push_str(&tr(", from %1").replace("%1", source));
        }
        for tag in self.draft.tags() {
            name.push_str(", #");
            name.push_str(tag);
        }
        name.push_str(&tr(", modified %1").replace("%1", &self.display().date));
        name
    }

    fn render_footer(&self, detail: gpui_kit::Hsla, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .w_full()
            .gap_1()
            .text_xs()
            .text_color(detail)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .overflow_hidden()
                    .children(self.display().labels.iter().map(|label| {
                        div()
                            .min_w_0()
                            .px_1p5()
                            .rounded_sm()
                            .bg(theme.accent)
                            .text_color(theme.accent_foreground)
                            .truncate()
                            .child(label.clone())
                    })),
            )
            .when_some(self.display().more_labels.clone(), |el, count| {
                el.child(div().flex_none().child(count))
            })
            .child(div().flex_none().pl_1().child(self.display().date.clone()))
    }
}

impl DraftList {
    pub(super) fn refresh_language(&mut self) {
        for row in &mut self.rows {
            row.display.take();
        }
    }

    pub fn new(workspace: &Workspace, drafts: Vec<Draft>) -> Self {
        let mut list = Self {
            scope: workspace.scope(),
            pins: HashSet::new(),
            selected: None,
            plain_click: false,
            saved: SearchQuery::parse(workspace.filter()),
            hide_previews: workspace.hide_previews(),
            rows: Vec::new(),
            query: SearchQuery::default(),
            search_text: String::new(),
            matches: Vec::new(),
        };
        list.set_drafts(workspace, drafts);
        list
    }

    /// Replaces the drafts shown, keeping the search query.
    pub fn set_drafts(&mut self, workspace: &Workspace, drafts: Vec<Draft>) {
        self.scope = workspace.scope();
        self.saved = SearchQuery::parse(workspace.filter());
        self.hide_previews = workspace.hide_previews();
        self.rows = drafts.into_iter().map(Row::new).collect();
        self.rematch();
    }

    /// Applies one draft's new state: updates its row, inserts it where
    /// `sort` places it, or drops it once it no longer belongs to the scope.
    pub fn apply(&mut self, draft: Draft, sort: Sort) {
        if !self.scope.contains(&draft) {
            self.remove(draft.id());
            return;
        }

        let old = self
            .rows
            .iter()
            .position(|row| row.draft.id() == draft.id());
        let mut at = self
            .rows
            .partition_point(|row| sort.compare(&row.draft, &draft) == Ordering::Less);
        // The insertion point was calculated with the previous row still present.
        if old.is_some_and(|ix| ix < at) {
            at -= 1;
        }
        let row = Row::new(draft);
        let visible = !self.has_query() || self.matches_row(&row);
        if old == Some(at)
            && let Some(slot) = self.rows.get_mut(at)
        {
            *slot = row;
        } else {
            if let Some(ix) = old {
                self.remove_at(ix);
            }
            self.rows.insert(at, row);
            let start = self.matches.partition_point(|&ix| ix < at);
            for ix in self.matches.iter_mut().skip(start) {
                *ix += 1;
            }
        }
        match (self.matches.binary_search(&at), visible) {
            (Ok(ix), false) => {
                self.matches.remove(ix);
            }
            (Err(ix), true) => self.matches.insert(ix, at),
            _ => {}
        }
    }

    pub fn remove(&mut self, id: DraftId) {
        if let Some(ix) = self.rows.iter().position(|row| row.draft.id() == id) {
            self.remove_at(ix);
        }
    }

    fn remove_at(&mut self, at: usize) {
        self.rows.remove(at);
        let start = self.matches.partition_point(|&ix| ix < at);
        if self.matches.get(start) == Some(&at) {
            self.matches.remove(start);
        }
        for ix in self.matches.iter_mut().skip(start) {
            *ix -= 1;
        }
    }

    fn matches_row(&self, row: &Row) -> bool {
        self.query.matches_draft(&row.draft, row.search_text())
            && self.saved.matches_draft(&row.draft, row.search_text())
    }

    fn row_at(&self, ix: IndexPath) -> Option<&Row> {
        self.matches
            .get(ix.row)
            .and_then(|row_ix| self.rows.get(*row_ix))
    }

    pub fn draft_at(&self, ix: IndexPath) -> Option<&Draft> {
        self.row_at(ix).map(|row| &row.draft)
    }

    pub fn position_of(&self, id: DraftId) -> Option<IndexPath> {
        self.matches
            .iter()
            .position(|row_ix| {
                self.rows
                    .get(*row_ix)
                    .is_some_and(|row| row.draft.id() == id)
            })
            .map(IndexPath::new)
    }

    /// The number of drafts shown (matching the search).
    pub fn visible_drafts(&self) -> Vec<Draft> {
        self.matches
            .iter()
            .filter_map(|&ix| self.rows.get(ix).map(|r| r.draft.clone()))
            .collect()
    }

    pub fn visible_ids(&self) -> impl Iterator<Item = DraftId> {
        self.matches
            .iter()
            .filter_map(|&ix| self.rows.get(ix).map(|row| row.draft.id()))
    }

    pub fn len(&self) -> usize {
        self.matches.len()
    }

    pub fn has_query(&self) -> bool {
        !self.query.is_empty() || !self.saved.is_empty()
    }

    fn search(&mut self, query: &str) {
        query.clone_into(&mut self.search_text);
        let next = SearchQuery::parse(query);
        if next == self.query {
            return;
        }
        let narrow = next.narrows(&self.query);
        self.query = next;
        if narrow {
            // Existing matches already satisfy the saved workspace filter.
            self.matches.retain(|&ix| {
                self.rows
                    .get(ix)
                    .is_some_and(|row| self.query.matches_draft(&row.draft, row.search_text()))
            });
        } else {
            self.rematch();
        }
    }

    fn rematch(&mut self) {
        if !self.has_query() {
            self.matches = (0..self.rows.len()).collect();
            return;
        }
        self.matches = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| self.matches_row(row))
            .map(|(ix, _)| ix)
            .collect();
    }

    fn render_row(&self, row: &Row, selected: bool, pinned: bool, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        let has_preview = !self.hide_previews && !row.display().preview.is_empty();
        let detail = if selected {
            theme.foreground
        } else {
            theme.muted_foreground
        };

        // The virtual list measures one row for the entire workspace. Give the
        // title a second line only when the preview slot would otherwise be empty.
        let title = div()
            .flex_1()
            .min_w_0()
            .font_weight(if selected {
                FontWeight::BOLD
            } else {
                FontWeight::SEMIBOLD
            })
            .when(row.display().title.is_empty(), |el| el.text_color(detail))
            .map(|el| {
                if self.hide_previews || has_preview {
                    el.truncate()
                } else {
                    el.line_clamp(2).text_ellipsis()
                }
            })
            .child(row.display_title());

        let heading = h_flex().w_full().gap_1().items_start().child(title).when(
            pinned || row.draft.is_flagged(),
            |el| {
                el.child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .h_6()
                        .when(pinned, |icons| {
                            icons.child(Icon::new(IconName::Pin).xsmall().text_color(theme.primary))
                        })
                        .when(row.draft.is_flagged(), |icons| {
                            icons
                                .child(Icon::new(IconName::Flag).xsmall().text_color(theme.warning))
                        }),
                )
            },
        );

        h_flex()
            .w_full()
            .map(|el| {
                if self.hide_previews {
                    el.h_12()
                } else {
                    el.h_20()
                }
            })
            .my_1()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .w_0p5()
                    .flex_none()
                    .h_full()
                    .rounded_full()
                    .when(selected, |bar| bar.bg(theme.primary)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .justify_between()
                    .child(heading)
                    .when(has_preview, |el| {
                        el.child(
                            div()
                                .w_full()
                                .truncate()
                                .text_sm()
                                .text_color(detail)
                                .child(row.display().preview.clone()),
                        )
                    })
                    .child(row.render_footer(detail, cx)),
            )
    }
}

/// The list as its own view, so the drafts window can cache it: typing in
/// the editor then does not re-render the list, and hovering rows does not
/// re-render the editor.
pub struct DraftListView {
    state: Entity<ListState<DraftList>>,
}

impl DraftListView {
    pub fn new(state: Entity<ListState<DraftList>>) -> Self {
        Self { state }
    }
}

impl Render for DraftListView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        List::new(&self.state)
            .search_placeholder(tr("Search"))
            .p_1()
    }
}

impl ListDelegate for DraftList {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.search(query);
        // A list with multiple selection drops its cursor for a new search.
        // Put it on the first match so Enter opens that, unless something
        // else is selected by then. This also deselects drafts the search
        // hides, so a command never changes a draft that isn't shown.
        cx.defer_in(window, |list, window, cx| {
            let has_results = list.delegate().len() > 0;
            if has_results != list.selected_index().is_some() {
                list.set_selected_index(has_results.then(IndexPath::default), window, cx);
                cx.notify();
            }
        });
        cx.notify();
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.matches.len()
    }

    // Follow drafts, not positions, when saving or syncing reorders the list.
    fn item_key(&self, ix: IndexPath, _: &App) -> Option<SelectionKey> {
        // The low half of a UUIDv7 is random.
        self.draft_at(ix)
            .map(|draft| draft.id().as_uuid().as_u64_pair().1.into())
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let row = self.row_at(ix)?;
        let pinned = self.pins.contains(&row.draft.id());
        Some(
            ListItem::new(ElementId::Uuid(row.draft.id().as_uuid()))
                .rounded(cx.theme().radius)
                .accessibility_label(row.accessible_name(pinned))
                .on_click(cx.listener(|list, event: &ClickEvent, _, _| {
                    list.delegate_mut().plain_click = !event.modifiers().modified();
                }))
                .child(self.render_row(row, self.selected == Some(ix), pinned, cx)),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let (icon, title, detail) = if self.has_query() {
            (
                IconName::Search,
                tr("No matching drafts"),
                tr("Try other words, or remove a filter."),
            )
        } else {
            match self.scope {
                Scope::Inbox => (
                    IconName::Inbox,
                    tr("Inbox is empty"),
                    tr("New and captured drafts land here."),
                ),
                Scope::Flagged => (
                    IconName::Flag,
                    tr("No flagged drafts"),
                    tr("Flag a draft to find it here."),
                ),
                Scope::Archive => (
                    IconName::Archive,
                    tr("Archive is empty"),
                    tr("Archive drafts you are done with to keep them out of the inbox."),
                ),
                Scope::All => (
                    IconName::FileText,
                    tr("No drafts yet"),
                    tr("Start typing to create one."),
                ),
                Scope::Trash => (
                    IconName::Trash,
                    tr("Trash is empty"),
                    tr("Drafts in the trash are deleted after 30 days."),
                ),
            }
        };

        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .p_6()
            .text_center()
            .child(
                Icon::new(icon)
                    .large()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().font_weight(FontWeight::MEDIUM).child(title))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(detail),
            )
    }

    // Mirror the list cursor for the active row’s accent stripe.
    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }
}

#[cfg(test)]
mod tests {
    use dashtext_core::Folder;
    use dashtext_core::Store;

    use super::*;

    #[test]
    fn search_reuses_unchanged_text_and_caches_unicode_lowercase() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("library.db")).expect("library");
        for text in ["café 猫", "CAFÉ", "ΟΣ", "İstanbul"] {
            let row = Row::new(
                store
                    .create_draft(text, Folder::Inbox, false)
                    .expect("draft"),
            );
            assert_eq!(row.search_text(), text.to_lowercase());
            assert_eq!(row.lowercase.is_none(), text == "café 猫");
        }
    }

    #[test]
    fn search_skips_formatting_and_only_visible_rows_rebuild_after_language_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("library.db")).expect("library");
        let mut draft = store
            .create_draft("One", Folder::Inbox, false)
            .expect("draft");
        let other = store
            .create_draft("Two", Folder::Inbox, false)
            .expect("draft");
        let workspace = Workspace::new("Test");
        let mut list = DraftList::new(&workspace, vec![other, draft.clone()]);
        list.search("one");
        assert_eq!(list.len(), 1);
        assert!(list.rows.iter().all(|row| row.display.get().is_none()));
        let first = IndexPath::new(0);
        let row = list.row_at(first).expect("match");
        assert_eq!(row.display_title(), "One");
        assert!(row.display.get().is_some());
        list.refresh_language();
        assert!(list.rows.iter().all(|row| row.display.get().is_none()));
        assert_eq!(list.row_at(first).expect("match").display_title(), "One");
        draft = store
            .save_edit(draft.id(), draft.content(), "One revised")
            .expect("edit");
        list.apply(draft, workspace.sort());
        assert_eq!(
            list.row_at(first).expect("edited").display_title(),
            "One revised"
        );
    }

    #[test]
    fn visible_labels_are_bounded_but_accessible_name_includes_every_tag() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("library.db")).expect("library");
        let draft = store
            .create_tagged(
                "# Quote\nDo not read the body",
                Folder::Inbox,
                true,
                "a, b, c, d",
            )
            .expect("draft");
        let row = Row::new(draft);
        assert_eq!(row.display().labels.len(), 2);
        assert_eq!(row.display().more_labels.as_deref(), Some("+2"));
        assert_eq!(
            row.accessible_name(true),
            format!(
                "Quote, pinned, flagged, #a, #b, #c, #d, modified {}",
                row.display().date
            )
        );
        assert!(!row.accessible_name(false).contains("pinned"));
    }

    #[test]
    fn empty_draft_has_a_spoken_title_and_no_extra_label_count() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("library.db")).expect("library");
        let row = Row::new(store.create_draft("", Folder::Inbox, false).expect("draft"));
        assert_eq!(row.display_title(), "Empty draft");
        assert!(
            row.accessible_name(false)
                .starts_with("Empty draft, modified ")
        );
        assert!(row.display().more_labels.is_none());
    }
    #[test]
    fn incremental_updates_match_a_fresh_filtered_list() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("library.db")).expect("library");
        let mut workspace = Workspace::new("Reading");
        workspace.set_filter("tag:book");
        let sort = workspace.sort();
        let mut list = DraftList::new(&workspace, vec![]);
        list.query = SearchQuery::parse("café");
        let mut check = |draft: Draft| {
            list.apply(draft, sort);
            let mut fresh = DraftList::new(
                &workspace,
                store.drafts(workspace.scope(), sort).expect("rows"),
            );
            fresh.query = list.query.clone();
            fresh.rematch();
            assert_eq!(list.matches, fresh.matches);
            assert_eq!(list.visible_drafts(), fresh.visible_drafts());
        };
        let mut ids = Vec::new();
        for title in ["Café", "Other", "CAFÉ", "Café again"] {
            let draft = store
                .create_tagged(title, Folder::Inbox, false, "book")
                .expect("create");
            ids.push(draft.id());
            check(draft);
        }
        for id in ids.iter().rev() {
            check(store.set_tags(*id, "other").expect("hide"));
            check(store.set_tags(*id, "book").expect("show"));
            check(store.move_to(*id, Folder::Trash).expect("hide in trash"));
            check(store.move_to(*id, Folder::Inbox).expect("restore"));
        }
        for id in ids {
            list.remove(id);
            list.remove(id);
            let expected = list.matches.clone();
            list.rematch();
            assert_eq!(expected, list.matches);
        }
    }

    #[test]
    fn typing_and_backspacing_match_a_full_search() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("library.db")).expect("library");
        let mut workspace = Workspace::new("Reading");
        workspace.set_filter("-tag:hidden");
        for (text, tags) in [
            ("Café blue", "work"),
            ("Café red", "hidden"),
            ("Cat blue", "work/home"),
            ("tag:work", ""),
        ] {
            store
                .create_tagged(text, Folder::Inbox, false, tags)
                .expect("seed");
        }
        let mut list = DraftList::new(
            &workspace,
            store
                .drafts(workspace.scope(), workspace.sort())
                .expect("rows"),
        );
        for query in [
            "c",
            "ca",
            "caf",
            "CAFÉ",
            "café b",
            "café bl",
            "ca",
            "-ca",
            "-caf",
            "tag:",
            "tag:w",
            "tag:work",
            "tag:work/home",
            "is:tagged",
            "is:untagged",
            "source:m",
            r#""cat"#,
            r#""cat blue""#,
            "",
        ] {
            list.search(query);
            let incremental = list.matches.clone();
            list.rematch();
            assert_eq!(list.matches, incremental, "{query}");
        }
    }

    #[test]
    #[ignore = "manual large-library benchmark"]
    fn narrowing_search_benchmark() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("library.db")).expect("library");
        let workspace = Workspace::new("Test");
        let text = "Other text ".repeat(64);
        store
            .populate_empty_inbox(&vec![text.as_str(); 10_000])
            .expect("seed");
        store
            .create_draft("Matching text", Folder::Inbox, false)
            .expect("draft");
        let drafts = store
            .drafts(workspace.scope(), workspace.sort())
            .expect("rows");
        let begin = std::time::Instant::now();
        let mut list = DraftList::new(&workspace, drafts);
        eprintln!("Build list of {} rows: {:?}", list.len(), begin.elapsed());
        // Time both extremes. A selective first letter should save work,
        // while a broad prefix still visits essentially the whole list.
        for (word, count) in [("matching", 1), ("other", 10_000)] {
            for incremental in [false, true] {
                let start = std::time::Instant::now();
                for _ in 0..5 {
                    list.search("");
                    for end in 1..=word.len() {
                        let prefix = &word[..end];
                        if incremental {
                            list.search(prefix);
                        } else {
                            prefix.clone_into(&mut list.search_text);
                            list.query = SearchQuery::parse(prefix);
                            list.rematch();
                        }
                    }
                }
                eprintln!(
                    "Five searches for {word}, incremental={incremental}: {:?}",
                    start.elapsed()
                );
                assert_eq!(list.len(), count);
            }
        }
    }

    #[test]
    #[ignore = "manual large-library benchmark"]
    fn filtered_autosave_benchmark() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("library.db")).expect("library");
        let workspace = Workspace::new("Test");
        let text = "Other text ".repeat(64);
        store
            .populate_empty_inbox(&vec![text.as_str(); 10_000])
            .expect("seed");
        let rows = store
            .drafts(workspace.scope(), workspace.sort())
            .expect("rows");
        let draft = store
            .create_draft("Matching text", Folder::Inbox, false)
            .expect("draft");
        let mut list = DraftList::new(&workspace, rows);
        list.query = SearchQuery::parse("matching");
        list.rematch();
        list.apply(draft.clone(), workspace.sort());
        let start = std::time::Instant::now();
        for _ in 0..100 {
            list.apply(draft.clone(), workspace.sort());
        }
        eprintln!("100 filtered updates: {:?}", start.elapsed());
        assert_eq!(list.len(), 1);
    }
}
