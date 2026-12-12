use std::cmp::Ordering;
use std::collections::HashSet;

use dashtext_core::Draft;
use dashtext_core::DraftId;
use dashtext_core::Scope;
use dashtext_core::SearchQuery;
use dashtext_core::Sort;
use dashtext_core::Workspace;
use gpui_kit::App;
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
use gpui_kit::component::Sizable as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::list::List;
use gpui_kit::component::list::ListDelegate;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::list::ListState;
use gpui_kit::component::v_flex;
use gpui_kit::div;
use gpui_kit::prelude::FluentBuilder as _;

use crate::time_format;

/// Longest preview shown under a draft's title, in characters.
const PREVIEW_CHARS: usize = 160;

/// Presents the drafts of one scope, filtered by the search field.
///
/// The list owns presentation and search matching; the drafts window owns
/// which scope is loaded and what happens when a row is chosen.
pub struct DraftList {
    scope: Scope,
    pub(super) pins: HashSet<DraftId>,
    selected: Option<IndexPath>,
    rows: Vec<Row>,
    query: SearchQuery,
    saved: SearchQuery,
    hide_previews: bool,
    /// Indices into `rows` that match `query`, in display order.
    matches: Vec<usize>,
}

/// A draft with everything its row shows, derived once when the list is
/// loaded rather than on every frame (rows re-render on hover and scroll).
struct Row {
    draft: Draft,
    title: SharedString,
    preview: SharedString,
    date: SharedString,
    labels: Vec<SharedString>,
    /// Lowercased content, so search does not fold every draft per keystroke.
    search_text: String,
}

impl Row {
    fn new(draft: Draft) -> Self {
        Self {
            labels: draft
                .source()
                .map(|source| SharedString::from(format!("From {source}")))
                .into_iter()
                .chain(
                    draft
                        .tags()
                        .iter()
                        .map(|name| SharedString::from(format!("#{name}"))),
                )
                .collect(),
            title: draft.title().to_owned().into(),
            preview: draft.preview(PREVIEW_CHARS).into(),
            date: time_format::short(draft.modified_at()).into(),
            search_text: draft.content().to_lowercase(),
            draft,
        }
    }
}

impl DraftList {
    pub fn new(workspace: &Workspace, drafts: Vec<Draft>) -> Self {
        let mut list = Self {
            scope: workspace.scope(),
            pins: HashSet::new(),
            selected: None,
            saved: SearchQuery::parse(workspace.filter()),
            hide_previews: workspace.hide_previews(),
            rows: Vec::new(),
            query: SearchQuery::default(),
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
        self.rows.retain(|row| row.draft.id() != draft.id());
        if self.scope.contains(&draft) {
            let at = self
                .rows
                .partition_point(|row| sort.compare(&row.draft, &draft) == Ordering::Less);
            self.rows.insert(at, Row::new(draft));
        }
        self.rematch();
    }

    pub fn remove(&mut self, id: DraftId) {
        self.rows.retain(|row| row.draft.id() != id);
        self.rematch();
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

    pub fn len(&self) -> usize {
        self.matches.len()
    }

    pub fn has_query(&self) -> bool {
        !self.query.is_empty() || !self.saved.is_empty()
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
            .filter(|(_, row)| {
                self.query.matches_draft(&row.draft, &row.search_text)
                    && self.saved.matches_draft(&row.draft, &row.search_text)
            })
            .map(|(ix, _)| ix)
            .collect();
    }

    fn render_row(&self, row: &Row, selected: bool, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        let has_preview = !self.hide_previews && !row.preview.is_empty();

        // Every row has the same height (the list measures one row). A draft
        // without body text lets its title use the second line instead.
        h_flex()
            .w_full()
            .h_20()
            .my_1()
            .gap_2()
            .items_start()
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
                    .gap_0p5()
                    .child(
                        div()
                            .w_full()
                            .font_weight(FontWeight::SEMIBOLD)
                            .map(|this| {
                                if has_preview || !row.labels.is_empty() {
                                    this.truncate()
                                } else {
                                    this.line_clamp(2).text_ellipsis()
                                }
                            })
                            .map(|this| {
                                if row.title.is_empty() {
                                    this.text_color(theme.muted_foreground).child("Empty draft")
                                } else {
                                    this.child(row.title.clone())
                                }
                            }),
                    )
                    .when(has_preview, |this| {
                        this.child(
                            div()
                                .w_full()
                                .truncate()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(row.preview.clone()),
                        )
                    })
                    .when(!row.labels.is_empty(), |el| {
                        el.child(h_flex().w_full().gap_1().overflow_hidden().children(
                            row.labels.iter().map(|tag| {
                                div()
                                    .px_1p5()
                                    .rounded_sm()
                                    .bg(theme.accent)
                                    .text_color(theme.foreground)
                                    .text_xs()
                                    .whitespace_nowrap()
                                    .child(tag.clone())
                            }),
                        ))
                    }),
            )
            .child(
                h_flex()
                    .flex_none()
                    .h_6()
                    .gap_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .when(self.pins.contains(&row.draft.id()), |this| {
                        this.child(Icon::new(IconName::Pin).xsmall().text_color(theme.primary))
                    })
                    .when(row.draft.is_flagged(), |this| {
                        this.child(Icon::new(IconName::Flag).xsmall().text_color(theme.warning))
                    })
                    .child(row.date.clone()),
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
        List::new(&self.state).search_placeholder("Search").p_1()
    }
}

impl ListDelegate for DraftList {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = SearchQuery::parse(query);
        self.rematch();
        cx.notify();
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.matches.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let row = self.row_at(ix)?;
        Some(
            ListItem::new(ElementId::Uuid(row.draft.id().as_uuid()))
                .rounded(cx.theme().radius)
                .child(self.render_row(row, self.selected == Some(ix), cx)),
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
                "No matching drafts",
                "Try other words, or remove a filter.",
            )
        } else {
            match self.scope {
                Scope::Inbox => (
                    IconName::Inbox,
                    "Inbox is empty",
                    "New and captured drafts land here.",
                ),
                Scope::Flagged => (
                    IconName::Flag,
                    "No flagged drafts",
                    "Flag a draft to find it here.",
                ),
                Scope::Archive => (
                    IconName::Archive,
                    "Archive is empty",
                    "Archive drafts you are done with to keep them out of the inbox.",
                ),
                Scope::All => (
                    IconName::FileText,
                    "No drafts yet",
                    "Start typing to create one.",
                ),
                Scope::Trash => (
                    IconName::Trash,
                    "Trash is empty",
                    "Drafts in the trash are deleted after 30 days.",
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
