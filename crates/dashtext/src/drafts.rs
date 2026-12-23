//! The drafts window: the library's scopes, the draft list and the editor.

mod actions;
pub(crate) use actions::action_keys;
pub(crate) use actions::assist::SAVE_AS_KEY;
pub(crate) use actions::assist::assist_capture;
mod clients;
mod editor;
pub(crate) use editor::outline::jump_heading;
pub(crate) use editor::outline::open_outline;
mod history;
mod list;
mod navigation;
mod processing;
pub(crate) use processing::processing_keys;
mod recovery;
mod related;
pub(crate) mod scratchpad;
mod selection;
pub(crate) mod send;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod sync;
pub(crate) mod system_tags;
mod tools;
mod transfer;
mod welcome;

use std::time::Duration;

use dashtext_core::Draft;
use dashtext_core::DraftId;
use dashtext_core::Folder;
use dashtext_core::Scope;
use dashtext_core::Workspace;
use gpui_kit::Action;
use gpui_kit::AnimationExt as _;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Div;
use gpui_kit::Entity;
use gpui_kit::FocusHandle;
use gpui_kit::Focusable;
use gpui_kit::FontWeight;
use gpui_kit::InteractiveElement as _;
use gpui_kit::IntoElement;
use gpui_kit::MouseButton;
use gpui_kit::ParentElement as _;
use gpui_kit::Render;
use gpui_kit::SharedString;
use gpui_kit::StyleRefinement;
use gpui_kit::Styled as _;
use gpui_kit::Subscription;
use gpui_kit::Window;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::IconName as ComponentIconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::TitleBar;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::list::ListEvent;
use gpui_kit::component::list::ListState;
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::resizable::h_resizable;
use gpui_kit::component::resizable::resizable_panel;
use gpui_kit::component::sidebar::Sidebar;
use gpui_kit::component::sidebar::SidebarFooter;
use gpui_kit::component::sidebar::SidebarGroup;
use gpui_kit::component::sidebar::SidebarMenu;
use gpui_kit::component::sidebar::SidebarMenuItem;
use gpui_kit::component::v_flex;
use gpui_kit::div;
use gpui_kit::prelude::FluentBuilder as _;

pub(crate) use self::editor::DraftEditor;
use self::editor::DraftEditorEvent;
use self::list::DraftList;
use self::list::DraftListView;
use crate::commands;
use crate::commands::DRAFTS_CONTEXT;
use crate::dialogs::Dialogs as _;
use crate::i18n::tr;
use crate::library::Library;
use crate::library::LibraryEvent;
use crate::menus;
use crate::menus::MenuState;
use crate::notices::Notification;
use crate::time_format;

/// How often the status bar's relative time ("5 minutes ago") is redrawn.
const STATUS_CLOCK_INTERVAL: Duration = Duration::from_mins(1);

// One short, stationary fade keyed to the new view. The animation wrapper
// respects GPUI reduced motion and stops requesting frames on completion.
fn switch_animation() -> gpui_kit::Animation {
    gpui_kit::Animation::new(Duration::from_millis(100)).with_easing(|t| 1. - (1. - t).powi(3))
}

pub struct DraftsWindow {
    welcome: bool,
    pending_reviews: Vec<DraftId>,
    library: Entity<Library>,
    workspace: Workspace,
    workspaces: Vec<Workspace>,
    inactive_since: Option<std::time::Instant>,
    library_focused: bool,
    editor_only: bool,
    list: Entity<ListState<DraftList>>,
    list_view: Entity<DraftListView>,
    editor: Entity<DraftEditor>,
    app_menu_bar: Entity<AppMenuBar>,
    menu_state: Option<MenuState>,
    focus_handle: FocusHandle,
    processing: FocusHandle,
    last_move: Option<processing::LastMove>,
    /// How many drafts are selected in the list, for the selection bar.
    selected_count: usize,
    _subscriptions: Vec<Subscription>,
}

impl DraftsWindow {
    pub fn new(scope: Option<Scope>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = Library::global(cx);
        let welcome = Self::first_visit(library.read(cx));
        let mut workspace = library
            .read(cx)
            .default_workspace()
            .unwrap_or_else(|error| {
                log::error!("could not load the workspace: {error:#}");
                Workspace::new("Drafts")
            });
        if let Some(scope) = scope.filter(|scope| *scope != workspace.scope()) {
            select_scope(&library, &mut workspace, scope, cx);
        }
        let workspaces = library
            .read(cx)
            .workspaces()
            .unwrap_or_else(|_| vec![workspace.clone()]);
        if scope.is_none()
            && let Some(active) = library.read(cx).setting("workspace")
            && let Some(view) = workspaces.iter().find(|v| v.id().to_string() == active)
        {
            workspace = view.clone();
        } else if scope.is_some()
            && let Err(error) = library
                .read(cx)
                .set_setting("workspace", &workspace.id().to_string())
        {
            log::warn!("Couldn’t remember workspace: {error}");
        }
        let list = Self::new_list(&library, &workspace, window, cx);
        let selection = list.read(cx).selection_events().clone();
        let list_view = cx.new(|_| DraftListView::new(list.clone()));
        let editor = cx.new(|cx| DraftEditor::new(library.clone(), window, cx));

        let processing = cx.focus_handle();
        let subscriptions = vec![
            cx.observe_global::<crate::i18n::Language>(Self::language_changed),
            cx.on_blur(&processing, window, |_, _, cx| cx.notify()),
            cx.subscribe_in(&library, window, |this, _, event, window, cx| match event {
                LibraryEvent::Saved(draft) => this.apply_saved(draft, window, cx),
                LibraryEvent::Deleted(id) => this.apply_deleted(*id, window, cx),
                LibraryEvent::Reloaded => this.reload(window, cx),
            }),
            cx.subscribe_in(&list, window, Self::on_list_event),
            cx.subscribe(&selection, |this, _, _, cx| this.count_selected(cx)),
            // Commands apply to every selected draft while the list is in
            // use, and only to the open draft while it is being edited.
            cx.on_focus_in(&editor.focus_handle(cx), window, Self::select_open_draft),
            cx.subscribe_in(&editor, window, |this, _, event, window, cx| match event {
                DraftEditorEvent::Created(id) => this.select_in_list(*id, window, cx),
                DraftEditorEvent::Conflict(id) => {
                    if this.editor.read(cx).draft_id()==Some(*id){this.select_in_list(*id,window,cx);}
                    window.push_notification(Notification::warning(tr("Another edit arrived. Saved your text as a new Inbox draft tagged conflict.")),cx);
                }
            }),
            cx.observe_window_activation(window, Self::activation_changed),
            cx.observe_window_appearance(window, |_, window, cx| {
                crate::theme::sync_system_appearance(window, cx);
            }),
        ];

        let closing_editor = editor.clone();
        window.on_window_should_close(cx, move |_, cx| {
            closing_editor.update(cx, DraftEditor::finish)
        });

        // The status bar reads the clock, which no entity tracks; redraw it as
        // time passes instead of waiting for an unrelated change.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STATUS_CLOCK_INTERVAL).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();

        let mut this = Self {
            welcome,
            pending_reviews: Self::pending_reviews(library.read(cx)),
            library,
            workspace,
            workspaces,
            inactive_since: None,
            library_focused: false,
            editor_only: false,
            list,
            list_view,
            editor,
            app_menu_bar: AppMenuBar::new(cx),
            menu_state: None,
            focus_handle: cx.focus_handle(),
            processing,
            last_move: None,
            selected_count: 0,
            _subscriptions: subscriptions,
        };
        this.open_first(window, cx);
        this.sync_menus(cx);

        // Start with the cursor in the editor, ready to type.
        let editor_focus = this.editor.focus_handle(cx);
        window.defer(cx, move |window, cx| editor_focus.focus(window, cx));
        this
    }

    fn new_list(
        library: &Entity<Library>,
        workspace: &Workspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ListState<DraftList>> {
        let drafts = load_drafts(library, workspace, cx);
        cx.new(|cx| {
            let mut delegate = DraftList::new(workspace, drafts);
            delegate.pins = library.read(cx).pins().unwrap_or_default();
            ListState::new(delegate, window, cx)
                .searchable(true)
                .multiple(true)
        })
    }

    fn activation_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() {
            self.inactive_since = Some(std::time::Instant::now());
        } else if let Some(start) = self.inactive_since.take() {
            let minutes = crate::preferences::Preferences::current(cx).away_minutes;
            if minutes > 0
                && start.elapsed() >= Duration::from_secs(u64::from(minutes) * 60)
                && !window.has_active_dialog(cx)
            {
                self.start_new_draft(window, cx);
            }
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_close(cx) {
            window.remove_window();
        }
    }

    pub fn can_close(&self, cx: &mut Context<Self>) -> bool {
        self.editor.update(cx, DraftEditor::finish)
    }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub fn flush_for_sync(&self, id: DraftId, cx: &mut Context<Self>) -> bool {
        self.editor.read(cx).draft_id() != Some(id) || self.save_pending(cx)
    }

    fn save_pending(&self, cx: &mut Context<Self>) -> bool {
        self.editor.update(cx, DraftEditor::save);
        self.editor.read(cx).error().is_none()
    }

    fn language_changed(&mut self, cx: &mut Context<Self>) {
        self.list.update(cx, |list, cx| {
            list.delegate_mut().refresh_language();
            cx.notify();
        });
        self.menu_state = None;
        self.sync_menus(cx);
        cx.notify();
    }

    fn scope(&self) -> Scope {
        self.workspace.scope()
    }

    fn current_draft(&self, cx: &gpui_kit::App) -> Option<Draft> {
        self.editor.read(cx).draft().cloned()
    }

    /// Brings the menus in line with the open draft; rebuilt only on change.
    fn sync_menus(&mut self, cx: &mut Context<Self>) {
        let state = MenuState {
            draft: self
                .current_draft(cx)
                .map(|draft| (draft.folder(), draft.is_flagged())),
            trash_is_empty: self.library.read(cx).counts().get(Scope::Trash) == 0,
        };
        if self.menu_state != Some(state) {
            self.menu_state = Some(state);
            menus::install(state, &self.app_menu_bar, cx);
        }
    }

    fn pending_reviews(library: &Library) -> Vec<DraftId> {
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        if crate::sync::available() {
            return library
                .sync_reader()
                .sync_conflicts()
                .unwrap_or_else(|error| {
                    log::warn!("Could not count sync conflicts: {error}");
                    Vec::new()
                });
        }
        Vec::new()
    }

    /// Re-reads the whole scope. Used when many drafts may have changed.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_reviews = Self::pending_reviews(self.library.read(cx));
        if self.welcome {
            let counts = self.library.read(cx).counts();
            self.welcome = counts.get(Scope::All) == 0 && counts.get(Scope::Trash) == 0;
        }
        let drafts = load_drafts(&self.library, &self.workspace, cx);
        let workspace = self.workspace.clone();
        self.editor
            .update(cx, |editor, cx| editor.refresh(window, cx));
        let pins = self.library.read(cx).pins().unwrap_or_default();
        self.update_list(window, cx, |list| {
            list.pins = pins;
            list.set_drafts(&workspace, drafts);
        });
    }

    /// Patches the list for one saved draft; this runs after every autosave,
    /// so it must not re-read the library.
    fn apply_saved(&mut self, draft: &Draft, window: &mut Window, cx: &mut Context<Self>) {
        self.welcome = false;
        let sort = self.workspace.sort();
        let row = draft.clone();
        self.editor
            .update(cx, |editor, cx| editor.sync_saved(draft, window, cx));
        self.update_list(window, cx, |list| list.apply(row, sort));
    }

    fn apply_deleted(&mut self, id: DraftId, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).draft_id() == Some(id) {
            self.editor
                .update(cx, |editor, cx| editor.refresh(window, cx));
        }
        self.update_list(window, cx, |list| list.remove(id));
    }

    /// Changes the list's rows, keeps the open draft selected, and refreshes
    /// the counts and menus that depend on the library.
    fn update_list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut DraftList),
    ) {
        let selected = self.editor.read(cx).draft_id();
        let many = self.selected_many(cx);
        self.list.update(cx, |list, cx| {
            change(list.delegate_mut());
            let ix = selected.and_then(|id| list.delegate().position_of(id));
            list.set_selected_index(ix, window, cx);
            cx.notify();
        });
        if !many.is_empty() {
            self.select_many(&many, window, cx);
        }
        self.sync_menus(cx);
        cx.notify();
    }

    pub(crate) fn show_scope(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(default) = self.workspaces.first().cloned()
            && (self.workspace.id() != default.id() || self.list.read(cx).delegate().has_query())
        {
            self.switch_workspace(default, window, cx);
        }
        self.set_scope(scope, window, cx);
    }

    fn set_scope(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        if scope == self.scope() {
            return;
        }
        if !self.save_pending(cx) {
            return;
        }
        if self.processing.is_focused(window) {
            self.focus_editor(window, cx);
        }
        select_scope(&self.library, &mut self.workspace, scope, cx);
        if let Some(view) = self
            .workspaces
            .iter_mut()
            .find(|v| v.id() == self.workspace.id())
        {
            view.set_scope(scope);
        }
        self.reload(window, cx);
        self.open_first(window, cx);
    }

    /// Opens the first draft in the list, or a new draft when it is empty.
    fn open_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self
            .list
            .read(cx)
            .delegate()
            .draft_at(IndexPath::new(0))
            .cloned();
        match first {
            Some(draft) => self.open(draft, window, cx),
            None => self.new_draft(window, cx),
        }
    }

    fn open(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let id = draft.id();
        self.editor
            .update(cx, |editor, cx| editor.open(draft, window, cx));
        if self.editor.read(cx).error().is_none() {
            self.select_in_list(id, window, cx);
        }
        self.sync_menus(cx);
    }

    fn select_in_list(&mut self, id: DraftId, window: &mut Window, cx: &mut Context<Self>) {
        self.list.update(cx, |list, cx| {
            let ix = list.delegate().position_of(id);
            list.set_selected_index(ix, window, cx);
            if ix.is_some() {
                list.scroll_to_selected_item(window, cx);
            }
            // Selecting does not notify; the list view is cached.
            cx.notify();
        });
    }

    /// The New Draft command: new drafts land in the inbox, so show it when
    /// the current view could not list the draft, then put the cursor in it.
    fn start_new_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list.read(cx).delegate().has_query() || self.scope() != Scope::Inbox {
            self.show_scope(Scope::Inbox, window, cx);
        }
        self.new_draft(window, cx);
        self.focus_editor(window, cx);
    }

    fn new_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.new_draft(window, cx));
        if self.editor.read(cx).error().is_some() {
            return;
        }
        self.list.update(cx, |list, cx| {
            list.set_selected_index(None, window, cx);
            // Selecting does not notify; the list view is cached.
            cx.notify();
        });
        self.sync_menus(cx);
        cx.notify();
    }

    fn on_list_event(
        &mut self,
        list: &Entity<ListState<DraftList>>,
        event: &ListEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (ix, focus_editor) = match event {
            ListEvent::Select(ix) => (*ix, false),
            ListEvent::Confirm(ix) => (*ix, true),
            ListEvent::Cancel => {
                // Clear only the live query, never the saved workspace filter.
                let clear = !list.read(cx).delegate().search_text.is_empty();
                if clear {
                    list.update(cx, |list, cx| list.set_query("", window, cx));
                }
                if let Some(id) = self.editor.read(cx).draft_id() {
                    self.select_in_list(id, window, cx);
                }
                if !clear {
                    self.focus_editor(window, cx);
                }
                return;
            }
        };
        let clicked = list.update(cx, |list, _| {
            std::mem::take(&mut list.delegate_mut().plain_click)
        });
        let focus_editor = focus_editor || clicked;
        let Some(draft) = list.read(cx).delegate().draft_at(ix).cloned() else {
            return;
        };
        if !list.read(cx).selected_indices(cx).contains(&ix) {
            self.deselected(window, cx);
            return;
        }
        self.editor
            .update(cx, |editor, cx| editor.open(draft, window, cx));
        if self.editor.read(cx).error().is_some() {
            let current = self.editor.read(cx).draft_id();
            self.list.update(cx, |list, cx| {
                let selected = current.and_then(|id| list.delegate().position_of(id));
                list.set_selected_index(selected, window, cx);
                cx.notify();
            });
        }
        self.sync_menus(cx);
        if focus_editor {
            self.focus_editor(window, cx);
        }
        cx.notify();
    }

    /// Picks the draft to show after the current one leaves the list: the
    /// next one, or the previous one at the end.
    fn neighbor_of(&self, id: DraftId, cx: &gpui_kit::App) -> Option<Draft> {
        let list = self.list.read(cx).delegate();
        let ix = list.position_of(id)?;
        list.draft_at(IndexPath::new(ix.row + 1))
            .or_else(|| {
                ix.row
                    .checked_sub(1)
                    .and_then(|row| list.draft_at(IndexPath::new(row)))
            })
            .cloned()
    }

    fn toggle_flag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let many = self.selected_many(cx);
        if !many.is_empty() {
            self.flag_many(&many, window, cx);
            return;
        }
        // Unflagging can remove the open row and advance to another draft.
        if !self.save_pending(cx) {
            return;
        }
        // Trashed drafts are readonly; restore one to change it.
        let Some(draft) = self
            .current_draft(cx)
            .filter(|d| d.folder() != Folder::Trash)
        else {
            return;
        };
        let neighbor = self.neighbor_of(draft.id(), cx);
        let result = self.library.update(cx, |library, cx| {
            library.set_flagged(draft.id(), !draft.is_flagged(), cx)
        });
        match result {
            // Unflagging in the Flagged view takes the draft out of the list.
            Ok(saved) => self.move_on_if_gone(&saved, neighbor, window, cx),
            Err(error) => report(window, cx, tr("Couldn’t change the flag."), &error),
        }
    }

    /// Shows `neighbor` (or a new draft) when `draft` no longer belongs to
    /// the current scope.
    fn move_on_if_gone(
        &mut self,
        draft: &Draft,
        neighbor: Option<Draft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Library events arrive after this update; the editor must see the
        // new folder and flag before it decides whether to keep the draft.
        self.editor.update(cx, |editor, cx| editor.adopt(draft, cx));
        if self.scope().contains(draft) {
            return;
        }
        match neighbor {
            Some(next) => self.open(next, window, cx),
            None => self.new_draft(window, cx),
        }
    }

    /// Moves the current draft to `folder`, then shows its neighbor if it
    /// left the current scope. Offers to undo the move.
    fn move_current(&mut self, folder: Folder, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_pending(cx) {
            return;
        }
        let Some(draft) = self.current_draft(cx) else {
            return;
        };
        let from = draft.folder();
        let neighbor = self.neighbor_of(draft.id(), cx);

        let moved = match self
            .library
            .update(cx, |library, cx| library.move_to(draft.id(), folder, cx))
        {
            Ok(moved) => moved,
            Err(error) => {
                if error
                    .downcast_ref::<dashtext_core::StoreError>()
                    .is_some_and(dashtext_core::StoreError::requires_move_review)
                {
                    let notice = Notification::warning(tr(
                        "Review the sync conflict before moving this draft.",
                    ));
                    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                    let notice = if crate::sync::available() {
                        sync::review_action(notice, cx.weak_entity(), draft.id())
                    } else {
                        notice
                    };
                    window.push_notification(notice, cx);
                } else {
                    report(window, cx, tr("Couldn’t move the draft."), &error);
                }
                return;
            }
        };

        self.move_on_if_gone(&moved, neighbor, window, cx);

        let message = match folder {
            Folder::Inbox => tr("Moved to Inbox"),
            Folder::Archive => tr("Archived"),
            Folder::Trash => tr("Moved to Trash"),
        };
        let movement = processing::LastMove {
            moves: vec![(moved.id(), from)],
            to: folder,
        };
        self.offer_undo(message.to_owned(), movement, window, cx);
    }

    fn toggle_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let many = self.selected_many(cx);
        if !many.is_empty() {
            self.archive_many(&many, window, cx);
            return;
        }
        let Some(draft) = self
            .current_draft(cx)
            .filter(|d| d.folder() != Folder::Trash)
        else {
            return;
        };
        let target = if draft.folder() == Folder::Inbox {
            Folder::Archive
        } else {
            Folder::Inbox
        };
        self.move_current(target, window, cx);
    }

    fn toggle_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let many = self.selected_many(cx);
        if !many.is_empty() {
            self.trash_many(&many, window, cx);
            return;
        }
        let Some(draft) = self.current_draft(cx) else {
            return;
        };
        let target = if draft.folder() == Folder::Trash {
            Folder::Inbox
        } else {
            Folder::Trash
        };
        self.move_current(target, window, cx);
    }

    fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.current_draft(cx) else {
            return;
        };
        if draft.folder() != Folder::Trash {
            return;
        }
        let title = match draft.title() {
            "" => tr("Delete this draft?").to_owned(),
            title => tr("Delete “%1”?").replace("%1", &truncate(title, 40)),
        };
        let this = cx.entity().downgrade();
        window.show_alert(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .title(title.clone())
                .description(tr("This can’t be undone."))
                .ok_text(tr("Delete"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    if let Err(error) = this.update(cx, |this, cx| this.delete_current(window, cx))
                    {
                        log::debug!("drafts window closed before deleting: {error}");
                    }
                    true
                })
        });
    }

    fn delete_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.current_draft(cx) else {
            return;
        };
        let neighbor = self.neighbor_of(draft.id(), cx);
        if let Err(error) = self
            .library
            .update(cx, |library, cx| library.delete(draft.id(), cx))
        {
            report(window, cx, tr("Couldn’t delete the draft."), &error);
            return;
        }
        match neighbor {
            Some(next) => self.open(next, window, cx),
            None => self.new_draft(window, cx),
        }
    }

    fn confirm_empty_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.library.read(cx).counts().get(Scope::Trash);
        if count == 0 {
            return;
        }
        let this = cx.entity().downgrade();
        let title = if count == 1 {
            tr("Delete 1 draft in the trash?").to_owned()
        } else {
            tr("Delete %1 drafts in the trash?").replace("%1", &count.to_string())
        };
        window.show_alert(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .title(title.clone())
                .description(tr("This can’t be undone."))
                .ok_text(tr("Empty Trash"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let result =
                        this.update(cx, |this, cx| this.library.update(cx, Library::empty_trash));
                    match result {
                        Ok(Ok(_)) => {
                            if let Err(error) = this.update(cx, |this, cx| {
                                if this.scope() == Scope::Trash {
                                    this.new_draft(window, cx);
                                }
                            }) {
                                log::debug!("drafts window closed: {error}");
                            }
                        }
                        Ok(Err(error)) => {
                            report(window, cx, tr("Couldn’t empty the trash."), &error);
                        }
                        Err(error) => log::debug!("drafts window closed: {error}"),
                    }
                    true
                })
        });
    }

    fn primary_menu(inbox: SidebarMenuItem, pending: usize) -> SidebarMenu {
        SidebarMenu::new()
            .child(inbox)
            .child(
                SidebarMenuItem::new(tr("Collections"))
                    .icon(IconName::Folder)
                    .on_click(|_, w, c| {
                        w.dispatch_action(commands::ShowCollections.boxed_clone(), c);
                    }),
            )
            .child(
                SidebarMenuItem::new(tr("Review"))
                    .suffix(move |_, cx| {
                        div()
                            .text_xs()
                            .text_color(cx.theme().warning)
                            .when(pending > 0, |item| item.child(pending.to_string()))
                    })
                    .icon(IconName::Eye)
                    .on_click(|_, w, c| w.dispatch_action(commands::ShowReview.boxed_clone(), c)),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let counts = self.library.read(cx).counts();
        let current = self.scope();
        let scope_item = |scope| {
            let count = counts.get(scope);
            SidebarMenuItem::new(scope_label(scope))
                .icon(scope_icon(scope))
                .active(scope == current)
                .suffix(move |_, cx| {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .when(count > 0, |this| this.child(count.to_string()))
                })
                .on_click(cx.listener(move |this, _, window, cx| this.set_scope(scope, window, cx)))
        };
        let main = Self::primary_menu(scope_item(Scope::Inbox), self.pending_reviews.len());
        let items = Scope::ALL.into_iter().skip(1).map(scope_item);
        let sidebar = Sidebar::new("scopes")
            .collapsible(false)
            .w_56()
            // Room for the traffic lights, level with the pane headers.
            .when(cfg!(target_os = "macos"), |this| this.header(div().h_9()))
            .child(SidebarGroup::new("Dashtext").child(main))
            .child(SidebarGroup::new(tr("Library")).child(SidebarMenu::new().children(items)))
            .child(self.workspace_menu(cx))
            .when(
                crate::preferences::Preferences::current(cx).tag_source == 1,
                |sidebar| {
                    sidebar.child(
                        SidebarGroup::new(tr("System")).child(
                            SidebarMenu::new().child(
                                SidebarMenuItem::new("Heddly…")
                                    .icon(IconName::Tags)
                                    .on_click(|_, w, c| {
                                        w.dispatch_action(
                                            commands::BrowseSystemTags.boxed_clone(),
                                            c,
                                        );
                                    }),
                            ),
                        ),
                    )
                },
            )
            .footer(
                SidebarFooter::new().child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .child(
                            Button::new("daily-note")
                                .ghost()
                                .small()
                                .w_full()
                                .icon(IconName::CalendarDays)
                                .label(tr("Today’s Note"))
                                .tooltip_with_action(
                                    tr("Open today’s note"),
                                    &commands::DailyNote,
                                    Some(DRAFTS_CONTEXT),
                                )
                                .on_click(|_, w, c| {
                                    w.dispatch_action(commands::DailyNote.boxed_clone(), c);
                                }),
                        )
                        .child(
                            Button::new("quick-capture")
                                .primary()
                                .small()
                                .w_full()
                                .icon(IconName::Zap)
                                .label(tr("Quick Capture"))
                                .tooltip_with_action(
                                    tr("Open quick capture"),
                                    &commands::QuickCapture,
                                    None,
                                )
                                .on_click(|_, window, cx| {
                                    window
                                        .dispatch_action(commands::QuickCapture.boxed_clone(), cx);
                                }),
                        ),
                ),
            );

        div()
            .relative()
            .h_full()
            .child(sidebar)
            .when(cfg!(target_os = "macos"), |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h_12()
                        .map(title_bar_area),
                )
            })
    }

    fn compact(window: &Window) -> bool {
        window.viewport_size().width < window.rem_size() * 56.
    }

    fn focus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_open_draft(window, cx);
        self.library_focused = false;
        self.editor.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(crate) fn focus_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.save_pending(cx) {
            self.editor
                .update(cx, |editor, cx| editor.leave_writing_mode(window, cx));
            self.editor_only = false;
            self.library_focused = true;
            self.list.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    fn toggle_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).split_preview() || self.editor.read(cx).focus_mode() {
            self.focus_library(window, cx);
            return;
        }
        let compact = Self::compact(window);
        if (compact && !self.library_focused) || (!compact && self.editor_only) {
            self.focus_library(window, cx);
        } else {
            self.editor_only = !compact;
            self.focus_editor(window, cx);
        }
    }

    fn render_list_header(
        &self,
        compact: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let scope = self.scope();
        let count = self.list.read(cx).delegate().len();

        h_flex()
            .h_12()
            .bg(cx.theme().title_bar)
            .flex_none()
            .px_4()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .map(title_bar_area)
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(scope_label(scope)),
            )
            .child(
                div()
                    .text_xs()
                    .px_2()
                    .rounded_full()
                    .bg(cx.theme().accent)
                    .text_color(cx.theme().accent_foreground)
                    .child(count.to_string()),
            )
            .child(div().flex_1())
            .when(compact, |this| {
                this.child(
                    Button::new("show-editor")
                        .ghost()
                        .small()
                        .label(tr("Editor"))
                        .tooltip_with_action(
                            tr("Editor"),
                            &commands::ToggleLibrary,
                            Some(DRAFTS_CONTEXT),
                        )
                        .on_click(|_, w, c| {
                            w.dispatch_action(commands::ToggleLibrary.boxed_clone(), c);
                        }),
                )
            })
            .when(scope == Scope::Trash, |this| {
                this.child(
                    Button::new("empty-trash")
                        .ghost()
                        .small()
                        .label(tr("Empty Trash…"))
                        .disabled(count == 0)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm_empty_trash(window, cx);
                        })),
                )
            })
            .child(
                toolbar_button("new-draft", tr("New draft"), &commands::NewDraft, window)
                    .icon(IconName::SquarePen)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_new_draft(window, cx);
                    })),
            )
    }

    fn render_list_pane(
        &self,
        compact: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .size_full()
            .key_context(commands::LIST_CONTEXT)
            .capture_action(cx.listener(Self::cancel_selection))
            .on_action(cx.listener(Self::select_all_drafts))
            // The same height either way, so rows stay under the pointer.
            .child(if self.selected_count > 1 {
                self.render_selection_bar(window, cx).into_any_element()
            } else {
                self.render_list_header(compact, window, cx)
                    .into_any_element()
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(
                        self.list_view
                            .clone()
                            .cached(StyleRefinement::default().size_full()),
                    )
                    .with_animation(
                        self.workspace.id().to_string(),
                        switch_animation(),
                        |list, t| list.opacity(0.8 + 0.2 * t),
                    ),
            )
    }

    fn location_label(&self, folder: Option<Folder>) -> Option<&'static str> {
        // Views spanning folders say where the draft lives; elsewhere the
        // list header already does.
        match (self.scope(), folder) {
            (Scope::Flagged | Scope::All, Some(Folder::Inbox)) => Some(tr("In Inbox")),
            (Scope::Flagged | Scope::All, Some(Folder::Archive)) => Some(tr("In Archive")),
            (_, None) => Some(tr("New draft")),
            _ => None,
        }
    }

    fn render_toolbar(
        &self,
        single: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let draft = self.current_draft(cx);
        let exists = draft.is_some();
        let flagged = draft.as_ref().is_some_and(Draft::is_flagged);
        let folder = draft.as_ref().map(Draft::folder);
        let pinned = draft
            .as_ref()
            .is_some_and(|d| self.list.read(cx).delegate().pins.contains(&d.id()));
        let in_trash = folder == Some(Folder::Trash);
        let location = self.location_label(folder);
        h_flex()
            .h_12()
            .bg(cx.theme().title_bar)
            .flex_none()
            .px_4()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .map(title_bar_area)
            .when(single && !self.processing.is_focused(window), |bar| {
                clear_window_buttons(bar, window)
            })
            .child(library_toggle(single, window))
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .min_w_0()
                    .truncate()
                    .children(location),
            )
            .when(
                draft
                    .as_ref()
                    .is_some_and(|d| self.pending_reviews.contains(&d.id())),
                |bar| {
                    bar.child(
                        Button::new("pending-review")
                            .small()
                            .icon(IconName::Eye)
                            .label(tr("Review"))
                            .tooltip(tr("Review the sync conflict before moving this draft."))
                            .on_click(|_, w, c| {
                                w.dispatch_action(commands::ShowReview.boxed_clone(), c);
                            }),
                    )
                },
            )
            .child(
                toolbar_button("send-to", tr("Send To…"), &commands::SendTo, window)
                    .icon(IconName::Share)
                    .disabled(!exists)
                    .on_click(|_, w, c| w.dispatch_action(commands::SendTo.boxed_clone(), c)),
            )
            .child(
                toolbar_button(
                    "pin",
                    if pinned {
                        tr("Unpin draft")
                    } else {
                        tr("Pin draft")
                    },
                    &commands::TogglePin,
                    window,
                )
                .icon(IconName::Pin)
                .selected(pinned)
                .toggled(pinned)
                .disabled(!exists || in_trash)
                .on_click(|_, w, c| w.dispatch_action(commands::TogglePin.boxed_clone(), c)),
            )
            .child(
                toolbar_button("tags", tr("Edit tags"), &commands::EditTags, window)
                    .icon(IconName::Tags)
                    .on_click(|_, w, c| w.dispatch_action(commands::EditTags.boxed_clone(), c)),
            )
            .child(
                toolbar_button(
                    "preview",
                    tr("Markdown preview"),
                    &commands::ToggleSplitPreview,
                    window,
                )
                .icon(IconName::Eye)
                .selected(self.editor.read(cx).split_preview())
                .on_click(|_, w, c| {
                    w.dispatch_action(commands::ToggleSplitPreview.boxed_clone(), c);
                }),
            )
            .map(|this| {
                if in_trash {
                    this.child(Self::trash_buttons(cx))
                } else {
                    let archived = folder == Some(Folder::Archive);
                    this.child(Self::draft_buttons(exists, flagged, archived, window, cx))
                }
            })
    }

    /// Flag, archive and trash commands for a draft outside the trash.
    fn draft_buttons(
        exists: bool,
        flagged: bool,
        archived: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .gap_1()
            .child(
                toolbar_button(
                    "toggle-flag",
                    if flagged { tr("Unflag") } else { tr("Flag") },
                    &commands::ToggleFlag,
                    window,
                )
                .icon(IconName::Flag)
                .selected(flagged)
                .toggled(flagged)
                .disabled(!exists)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_flag(window, cx))),
            )
            .child(
                toolbar_button(
                    "toggle-archive",
                    if archived {
                        tr("Move to Inbox")
                    } else {
                        tr("Archive")
                    },
                    &commands::ToggleArchive,
                    window,
                )
                .icon(if archived {
                    IconName::ArchiveRestore
                } else {
                    IconName::Archive
                })
                .disabled(!exists)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_archive(window, cx))),
            )
            .child(
                toolbar_button(
                    "move-to-trash",
                    tr("Move to Trash"),
                    &commands::ToggleTrash,
                    window,
                )
                .icon(IconName::Trash)
                .disabled(!exists)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_trash(window, cx))),
            )
    }

    /// Restore and delete commands for a draft in the trash.
    fn trash_buttons(cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_1()
            .child(
                Button::new("restore")
                    .ghost()
                    .small()
                    .icon(ComponentIconName::Undo2)
                    .label(tr("Restore"))
                    .tooltip_with_action(
                        tr("Move to Inbox"),
                        &commands::ToggleTrash,
                        Some(DRAFTS_CONTEXT),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_trash(window, cx))),
            )
            .child(
                Button::new("delete")
                    .ghost()
                    .small()
                    .label(tr("Delete…"))
                    .tooltip_with_action(
                        tr("Delete permanently"),
                        &commands::DeleteDraft,
                        Some(DRAFTS_CONTEXT),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_delete(window, cx))),
            )
    }

    fn status_hint(&self, window: &Window, cx: &gpui_kit::App) -> Option<Div> {
        if self.list.focus_handle(cx).contains_focused(window, cx) {
            let list = self.list.read(cx);
            if list.selected_index().is_some() {
                return crate::guide::action(
                    tr("Edit"),
                    &gpui_kit::base::actions::Confirm { secondary: false },
                    "List",
                    window,
                    cx,
                );
            }
            let label = if list.delegate().search_text.is_empty() {
                tr("Editor")
            } else {
                tr("Clear")
            };
            return crate::guide::action(
                label,
                &gpui_kit::base::actions::Cancel,
                "List",
                window,
                cx,
            );
        }
        if self.editor.focus_handle(cx).contains_focused(window, cx) {
            if self.editor.read(cx).has_suggestions() {
                return crate::guide::action(
                    tr("Next suggestion"),
                    &commands::NextWritingSuggestion,
                    commands::EDITOR_CONTEXT,
                    window,
                    cx,
                );
            }
            return crate::guide::action(
                tr("Focus list"),
                &commands::FocusList,
                commands::EDITOR_CONTEXT,
                window,
                cx,
            );
        }
        None
    }

    fn render_status_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let stats = editor.stats();
        let words = crate::i18n::count_label(stats.words(), "%1 word", "%1 words");
        let characters =
            crate::i18n::count_label(stats.characters(), "%1 character", "%1 characters");
        let modified: Option<SharedString> = editor.draft().map(|draft| {
            tr("Modified %1")
                .replace("%1", &time_format::relative(draft.modified_at()))
                .into()
        });
        let error = editor.error().map(ToOwned::to_owned);

        h_flex()
            .min_h_8()
            .flex_wrap()
            .bg(cx.theme().status_bar)
            .flex_none()
            .px_3()
            .py_1()
            .gap_x_3()
            .gap_y_1()
            .border_t_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .map(|this| match error {
                Some(error) => this
                    .child(
                        LiveRegion::new("save-error", error)
                            .assertive()
                            .flex_1()
                            .text_color(cx.theme().danger),
                    )
                    .child(
                        Button::new("retry-save")
                            .small()
                            .label(tr("Retry"))
                            .on_click(|_, w, c| {
                                w.dispatch_action(commands::SaveDraft.boxed_clone(), c);
                            }),
                    ),
                None => this
                    .child(
                        h_flex()
                            .flex_auto()
                            .min_w_0()
                            .flex_wrap()
                            .gap_x_3()
                            .gap_y_1()
                            .child(div().truncate().child(format!("{words} · {characters}")))
                            .children(modified.map(|text| div().truncate().child(text))),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_x_3()
                            .gap_y_1()
                            .children(editor.proof_label().map(|label| {
                                let label = if editor.has_suggestions()
                                    && self.editor.focus_handle(cx).contains_focused(window, cx)
                                    && let Some(key) = crate::guide::binding(
                                        &commands::CheckWriting,
                                        commands::EDITOR_CONTEXT,
                                        window,
                                    ) {
                                    format!("{key}  {label}")
                                } else {
                                    label
                                };
                                let editor = self.editor.clone();
                                Button::new("review-writing")
                                    .ghost()
                                    .small()
                                    .label(label)
                                    .on_click(move |_, w, c| {
                                        editor.update(c, |editor, c| editor.review_proof(w, c));
                                    })
                            }))
                            .children(self.status_hint(window, cx))
                            .children(crate::guide::action(
                                tr("Keyboard shortcuts"),
                                &commands::KeyboardShortcuts,
                                DRAFTS_CONTEXT,
                                window,
                                cx,
                            )),
                    ),
            })
    }
}

impl Focusable for DraftsWindow {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl DraftsWindow {
    fn render_panes(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = Self::compact(window);
        let focus = self.editor.read(cx).focus_mode();
        let single = compact || self.editor_only || focus || self.editor.read(cx).split_preview();
        let panes = h_flex().flex_1().min_h_0().items_stretch();
        if compact && self.library_focused {
            return panes.child(self.render_sidebar(cx)).child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(self.render_list_pane(true, window, cx)),
                    )
                    .children(
                        self.status_hint(window, cx).map(|hint| {
                            hint.flex_none().min_h_8().px_3().bg(cx.theme().status_bar)
                        }),
                    ),
            );
        }
        let editor = v_flex()
            .size_full()
            .min_w_0()
            .when(!focus, |pane| {
                pane.child(self.render_toolbar(single, window, cx))
            })
            .when(
                focus && has_window_buttons(window) && !self.processing.is_focused(window),
                |pane| pane.child(title_bar_area(div().flex_none().h_9())),
            )
            .when(
                !focus
                    && self.welcome
                    && self.scope() == Scope::Inbox
                    && self.editor.read(cx).draft_id().is_none(),
                |pane| pane.child(Self::welcome_panel(cx)),
            )
            .child(
                self.editor
                    .clone()
                    .cached(StyleRefinement::default().flex_1().min_h_0()),
            )
            .when(!focus || self.editor.read(cx).error().is_some(), |pane| {
                pane.child(self.render_status_bar(window, cx))
            });
        if single {
            return panes.child(editor);
        }
        let rem = window.rem_size();
        let max_list = (window.viewport_size().width - rem * 38.).min(rem * 36.);
        panes.child(self.render_sidebar(cx)).child(
            div().flex_1().min_w_0().h_full().child(
                h_resizable("drafts-split")
                    .child(
                        resizable_panel()
                            .size((rem * 22.).min(max_list))
                            .size_range(rem * 16. ..max_list)
                            .child(self.render_list_pane(false, window, cx)),
                    )
                    // Spare width is shared by size, so this keeps the list at 40%.
                    .child(resizable_panel().size(rem * 33.).child(editor)),
            ),
        )
    }

    fn command_root(&self, cx: &mut Context<Self>) -> Div {
        let root = Self::navigation_actions(
            v_flex()
                .key_context(DRAFTS_CONTEXT)
                .on_action(crate::guide::open),
            cx,
        );
        #[cfg(target_os = "macos")]
        let root = menus::panel::guard_library(root);
        let root = root
            .on_action(cx.listener(|this, _: &commands::RunAction, window, cx| {
                actions::show(this, None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::SectionHandoff, w, c| {
                this.editor.update(c, DraftEditor::save);
                let editor = this.editor.read(c);
                if !editor.draft().is_some_and(|d| d.folder() == Folder::Trash) {
                    crate::section_handoff::open_draft(
                        &editor.section_input(),
                        this.editor.downgrade(),
                        editor.draft_id(),
                        w,
                        c,
                    );
                }
            }))
            .on_action(cx.listener(|this, _: &commands::AssistText, window, cx| {
                actions::assist::open(this, window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::TextActions, window, cx| {
                actions::builder::open(this, window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::ActionLog, window, cx| {
                actions::log(this, window, cx);
            }))
            .on_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    let key = &event.keystroke;
                    let mods = key.modifiers;
                    if !event.is_held
                        && !event.prefer_character_input
                        && mods.alt
                        && !mods.shift
                        && mods.platform == cfg!(target_os = "macos")
                        && mods.control != cfg!(target_os = "macos")
                        && let Ok(slot @ 1..=9) = key.key.parse::<u8>()
                    {
                        actions::show(this, Some(slot), window, cx);
                        cx.stop_propagation();
                    }
                }),
            );

        #[cfg(unix)]
        let root = root.on_action(cx.listener(|_, _: &commands::ManageActions, window, cx| {
            Self::manage_actions(window, cx);
        }));

        root.track_focus(&self.focus_handle)
            .on_drop(crate::capture::drop_files::receive)
            .size_full()
            .text_color(cx.theme().foreground)
            .on_action(
                cx.listener(|this, _: &commands::ImportFolder, w, c| this.import_folder(w, c)),
            )
            .on_action(cx.listener(|this, _: &commands::RecoverLibrary, w, c| {
                if this.save_pending(c) {
                    recovery::choose(w, c);
                }
            }))
            .on_action(cx.listener(|this, _: &commands::BackupLibrary, w, c| this.backup(w, c)))
            .on_action(
                cx.listener(|this, _: &commands::ExportView, w, c| this.export_view(false, w, c)),
            )
            .on_action(
                cx.listener(|this, _: &commands::ExportWithFrontmatter, w, c| {
                    this.export_view(true, w, c);
                }),
            )
            .on_action(cx.listener(|_, _: &commands::BrowseSystemTags, w, c| related::browse(w, c)))
            .on_action(cx.listener(|this, _: &commands::EditTags, w, c| this.edit_tags(w, c)))
            .on_action(cx.listener(system_tags::edit_current))
            .on_action(cx.listener(|this, _: &commands::ToggleSplitPreview, w, c| {
                this.focus_editor(w, c);
                this.editor
                    .update(c, |editor, c| editor.toggle_preview(w, c));
            }))
            .on_action(cx.listener(|this, _: &commands::History, w, c| this.history(w, c)))
            .on_action(cx.listener(|this, _: &commands::NewWorkspace, w, c| {
                this.edit_workspace(true, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::EditWorkspace, w, c| {
                this.edit_workspace(false, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::DeleteWorkspace, w, c| {
                this.delete_workspace(w, c);
            }))
            .on_action(cx.listener(|_, _: &commands::CaptureClients, w, c| clients::manage(w, c)))
            .on_action(cx.listener(|_, _: &commands::Settings, w, c| Self::settings(w, c)))
    }
}

impl Render for DraftsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.command_root(cx)
            .on_action(
                cx.listener(|this, _: &commands::ProcessInbox, w, c| this.process_inbox(w, c)),
            )
            .on_action(cx.listener(|this, _: &commands::UndoMove, w, c| this.undo_move(w, c)))
            .on_action(crate::file_editor::choose)
            .on_action(crate::file_editor::recent)
            .on_action(cx.listener(|this, _: &commands::SaveDraft, _, cx| {
                this.editor.update(cx, DraftEditor::save);
            }))
            .on_action(cx.listener(|this, _: &commands::NewDraft, window, cx| {
                this.start_new_draft(window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::FocusSearch, window, cx| {
                this.focus_library(window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::FocusList, window, cx| {
                this.focus_library(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &commands::ToggleLibrary, window, cx| {
                    this.toggle_library(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &commands::ToggleFlag, window, cx| {
                this.toggle_flag(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &commands::ToggleArchive, window, cx| {
                    this.toggle_archive(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &commands::ToggleTrash, window, cx| {
                this.toggle_trash(window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::DeleteDraft, window, cx| {
                this.confirm_delete(window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::EmptyTrash, window, cx| {
                this.confirm_empty_trash(window, cx);
            }))
            .on_action(
                cx.listener(|_, _: &commands::ShowCollections, w, c| send::browse(false, w, c)),
            )
            .on_action(cx.listener(|this, _: &commands::ShowReview, w, c| {
                #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                if !this.pending_reviews.is_empty() {
                    sync::reviews(c.weak_entity(), this.current_draft(c).map(|d| d.id()), w, c);
                    return;
                }
                send::browse(true, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::ShowInbox, window, cx| {
                this.set_scope(Scope::Inbox, window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::ShowFlagged, window, cx| {
                this.set_scope(Scope::Flagged, window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::ShowArchive, window, cx| {
                this.set_scope(Scope::Archive, window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::ShowAll, window, cx| {
                this.set_scope(Scope::All, window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::ShowTrash, window, cx| {
                this.set_scope(Scope::Trash, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &commands::CloseWindow, window, cx| this.close(window, cx)),
            )
            // macOS has no title bar row: the traffic lights sit in the
            // sidebar and the menus in the system menu bar.
            .when(!cfg!(target_os = "macos"), |this| {
                this.child(
                    TitleBar::new()
                        .on_close_window(cx.listener(|this, _, window, cx| this.close(window, cx)))
                        .child(self.app_menu_bar.clone()),
                )
            })
            .when(self.processing.is_focused(window), |root| {
                root.child(self.processing_bar(window, cx))
            })
            .child(self.render_panes(window, cx))
    }
}

fn library_toggle(single: bool, window: &Window) -> Button {
    toolbar_button(
        "toggle-library",
        if single {
            tr("Show library")
        } else {
            tr("Hide library")
        },
        &commands::ToggleLibrary,
        window,
    )
    .icon(if single {
        ComponentIconName::PanelLeftOpen
    } else {
        ComponentIconName::PanelLeftClose
    })
    .on_click(|_, w, c| {
        w.dispatch_action(commands::ToggleLibrary.boxed_clone(), c);
    })
}

fn toolbar_button(
    id: &'static str,
    label: &'static str,
    action: &dyn Action,
    window: &Window,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .accessibility_label(crate::guide::label(label, action, DRAFTS_CONTEXT, window))
        .tooltip_with_action(label, action, Some(DRAFTS_CONTEXT))
}

/// Whether the red, yellow and green buttons cover the window's top left
/// corner. macOS hides them in full screen.
fn has_window_buttons(window: &Window) -> bool {
    cfg!(target_os = "macos") && !window.is_fullscreen()
}

/// Starts a bar in the window's top left corner after the window buttons.
/// macOS draws those in fixed pixels, whatever the text size.
fn clear_window_buttons(bar: Div, window: &Window) -> Div {
    bar.when(has_window_buttons(window), |bar| bar.pl(gpui_kit::px(84.)))
}

/// Lets a header stand in for the title bar on macOS: dragging its empty
/// space moves the window and double-clicking it zooms (or whatever the
/// system setting says). Buttons inside prevent default on mouse down, so
/// they keep their clicks.
fn title_bar_area(area: Div) -> Div {
    if !cfg!(target_os = "macos") {
        return area;
    }
    area.on_mouse_down(MouseButton::Left, |event, window, _| {
        if window.default_prevented() {
            return;
        }
        if event.click_count == 2 {
            window.titlebar_double_click();
        } else {
            window.start_window_move();
        }
    })
}

fn select_scope(
    library: &Entity<Library>,
    workspace: &mut Workspace,
    scope: Scope,
    cx: &gpui_kit::App,
) {
    workspace.set_scope(scope);
    if let Err(error) = library.read(cx).save_workspace(workspace) {
        log::warn!("could not remember the selected scope: {error:#}");
    }
}

fn load_drafts(library: &Entity<Library>, workspace: &Workspace, cx: &gpui_kit::App) -> Vec<Draft> {
    library
        .read(cx)
        .drafts(workspace.scope(), workspace.sort())
        .unwrap_or_else(|error| {
            log::error!("could not load drafts: {error:#}");
            Vec::new()
        })
}

fn scope_label(scope: Scope) -> &'static str {
    match scope {
        Scope::Inbox => tr("Inbox"),
        Scope::Flagged => tr("Flagged"),
        Scope::Archive => tr("Archive folder"),
        Scope::All => tr("All"),
        Scope::Trash => tr("Trash"),
    }
}

fn scope_icon(scope: Scope) -> IconName {
    match scope {
        Scope::Inbox => IconName::Inbox,
        Scope::Flagged => IconName::Flag,
        Scope::Archive => IconName::Archive,
        Scope::All => IconName::FileText,
        Scope::Trash => IconName::Trash,
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        let mut truncated: String = text.chars().take(max_chars - 1).collect();
        truncated.push('…');
        truncated
    }
}

/// Shows a recoverable error to the user and logs the details.
fn report(window: &mut Window, cx: &mut gpui_kit::App, message: &str, error: &anyhow::Error) {
    log::error!("{message} {error:#}");
    window.push_notification(Notification::error(message.to_owned()), cx);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dashtext_core::Scope;
    use gpui_kit::AppContext as _;
    use gpui_kit::Entity;
    use gpui_kit::TestAppContext;
    use gpui_kit::WindowHandle;
    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;

    use super::DraftsWindow;
    use crate::test_support;

    fn open_drafts(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<DraftsWindow>) {
        test_support::open(cx, |window, cx| {
            cx.new(|cx| DraftsWindow::new(None, window, cx))
        })
    }

    fn open_content(cx: &mut TestAppContext, drafts: &Entity<DraftsWindow>) -> Option<String> {
        cx.update(|cx| {
            drafts
                .read(cx)
                .current_draft(cx)
                .map(|draft| draft.content().to_owned())
        })
    }

    fn type_keys(cx: &mut TestAppContext, window: WindowHandle<Root>, keys: &[&str]) {
        cx.update_window(window.into(), |_, window, cx| {
            for key in keys {
                match key.strip_prefix("text:") {
                    Some(text) => window.input(text, cx),
                    None => window.press(key, cx),
                }
            }
        })
        .expect("drafts window is open");
        // Let the autosave debounce elapse.
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    #[ignore = "requires a new HEDDLY_DB path and heddly on PATH"]
    fn system_tag_editor_round_trip(cx: &mut TestAppContext) {
        let path = std::path::PathBuf::from(
            std::env::var_os("HEDDLY_DB").expect("temporary library path"),
        );
        assert!(path.is_absolute() && !path.exists());
        assert!(
            std::process::Command::new("heddly")
                .arg("init")
                .output()
                .expect("init")
                .status
                .success()
        );
        let _library = test_support::init(cx, &["Local only"]);
        let (window, drafts) = open_drafts(cx);
        let id = cx.update(|cx| drafts.read(cx).current_draft(cx).expect("draft").id());
        type_keys(cx, window, &["secondary-shift-t"]);
        cx.update_window(window.into(), |_, w, c| super::system_tags::open(id, w, c))
            .expect("open");
        cx.run_until_parked();
        type_keys(cx, window, &["text:Work, Travel/"]);
        type_keys(cx, window, &["enter"]);
        assert!(
            crate::heddly::get(id)
                .expect("invalid edit rejected")
                .is_empty()
        );
        // Correct the trailing slash in place. Both names must still be in the editor.
        type_keys(cx, window, &["backspace"]);
        type_keys(cx, window, &["enter"]);
        let mut tags = crate::heddly::get(id).expect("system tags");
        tags.sort();
        assert_eq!(tags, ["Travel", "Work"]);
        type_keys(cx, window, &["text:Local"]);
        type_keys(cx, window, &["enter"]);
        cx.update(|cx| {
            assert_eq!(
                drafts.read(cx).current_draft(cx).expect("draft").tags(),
                ["local"]
            );
            cx.set_global(crate::preferences::Preferences {
                tag_source: 1,
                ..Default::default()
            });
        });
        // Push Travel out of the initial popular tags so a v2 completion must query "tra".
        let (_, choices) = crate::heddly::load(id).expect("load tags");
        let other = dashtext_core::DraftId::default();
        let fillers = (0..16)
            .map(|n| format!("A{n}"))
            .collect::<Vec<_>>()
            .join(",");
        let request = crate::heddly::edit(choices.legacy, other, &[], &fillers).expect("seed");
        crate::heddly::apply(&request).expect("populate suggestions");
        check_system_tag_shortcut(cx, window, id);
        if !choices.legacy {
            assert!(
                !crate::heddly::suggest("")
                    .expect("popular")
                    .names
                    .iter()
                    .any(|s| s == "Travel")
            );
        }
        let (capture, _) = test_support::open(cx, |window, cx| {
            cx.new(|cx| crate::capture::CaptureWindow::new(window, cx))
        });
        for key in [
            "text:Journey",
            "secondary-shift-t",
            "text:tra",
            "enter",
            "secondary-enter",
        ] {
            type_keys(cx, capture, &[key]);
            cx.executor().advance_clock(crate::heddly::DELAY);
            cx.run_until_parked();
        }
        let saved = cx.update(|cx| {
            drafts
                .read(cx)
                .library
                .read(cx)
                .drafts(Scope::Inbox, dashtext_core::Sort::default())
                .expect("inbox")
                .into_iter()
                .find(|draft| draft.content() == "Journey")
                .expect("capture")
        });
        assert_eq!(saved.tags(), ["travel"]);
        assert!(
            crate::heddly::get(saved.id())
                .expect("system tags")
                .is_empty()
        );
        capture_then_assign_system_tags(cx);
    }

    fn check_system_tag_shortcut(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
        id: dashtext_core::DraftId,
    ) {
        for key in ["secondary-alt-shift-t", "text:A1", "down", "enter"] {
            type_keys(cx, window, &[key]);
            cx.executor().advance_clock(crate::heddly::DELAY);
            cx.run_until_parked();
        }
        assert_eq!(crate::heddly::get(id).expect("still editing").len(), 2);
        type_keys(cx, window, &["enter"]);
        let mut tags = crate::heddly::get(id).expect("saved suggestion");
        tags.sort();
        assert_eq!(tags, ["A10", "Travel", "Work"]);
    }

    fn capture_then_assign_system_tags(cx: &mut TestAppContext) {
        let (capture, _) = test_support::open(cx, |w, c| {
            c.new(|c| crate::capture::CaptureWindow::new(w, c))
        });
        for key in [
            "text:From capture",
            "secondary-shift-t",
            "text:Garden",
            "secondary-alt-t",
        ] {
            type_keys(cx, capture, &[key]);
        }
        let draft = cx.update(|c| {
            crate::library::Library::global(c)
                .read(c)
                .drafts(Scope::Inbox, dashtext_core::Sort::default())
                .expect("inbox")
                .into_iter()
                .find(|draft| draft.content() == "From capture")
                .expect("saved before system confirmation")
        });
        assert_eq!(draft.tags(), ["garden"]);
        assert!(
            crate::heddly::get(draft.id())
                .expect("no implicit assignments")
                .is_empty()
        );
        type_keys(cx, capture, &["enter"]);
        assert_eq!(
            crate::heddly::get(draft.id()).expect("assigned"),
            ["Garden"]
        );
        let hits = crate::heddly::find("Garden").expect("search");
        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits.first().and_then(|h| h.target.clone()),
            Some(format!("default:{}", draft.id()))
        );
        assert_eq!(
            test_support::contents(cx, Scope::Inbox)
                .iter()
                .filter(|s| s.as_str() == "From capture")
                .count(),
            1
        );
        type_keys(cx, capture, &["escape"]);
        let (window, drafts) = open_drafts(cx);
        type_keys(cx, window, &["secondary-n"]);
        assert_ne!(open_content(cx, &drafts).as_deref(), Some("From capture"));
        for key in ["secondary-alt-y", "text:Garden", "enter", "down", "enter"] {
            type_keys(cx, window, &[key]);
        }
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("From capture"));
    }

    #[gpui_kit::test]
    fn process_inbox_moves_and_restores_without_stealing_editor_keys(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["First", "Second"]);
        let (window, drafts) = open_drafts(cx);
        type_keys(cx, window, &["secondary-alt-i"]);
        type_keys(cx, window, &["j"]);
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("First"));
        type_keys(cx, window, &["k", "f"]);
        assert_eq!(test_support::contents(cx, Scope::Flagged), ["Second"]);
        type_keys(cx, window, &["a"]);
        assert_eq!(test_support::contents(cx, Scope::Archive), ["Second"]);
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("First"));
        type_keys(cx, window, &["z"]);
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("Second"));
        type_keys(cx, window, &["t"]);
        assert_eq!(test_support::contents(cx, Scope::Trash), ["Second"]);
        type_keys(cx, window, &["secondary-alt-z"]);
        assert!(test_support::contents(cx, Scope::Trash).is_empty());
        type_keys(cx, window, &["enter"]);
        type_keys(cx, window, &["text:atoz"]);
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("Secondatoz"));
    }

    #[gpui_kit::test]
    fn typing_in_a_new_draft_adds_it_to_the_inbox(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        let (window, drafts) = open_drafts(cx);
        assert_eq!(
            open_content(cx, &drafts),
            None,
            "an empty library opens a new draft"
        );

        type_keys(cx, window, &["text:Groceries", "enter", "text:oat milk"]);

        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Groceries\noat milk"]
        );
        assert_eq!(
            open_content(cx, &drafts).as_deref(),
            Some("Groceries\noat milk")
        );
    }

    #[gpui_kit::test]
    fn drafts_left_blank_are_recoverable_in_trash(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        let (window, _) = open_drafts(cx);

        type_keys(cx, window, &["text:x"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["x"]);

        type_keys(cx, window, &["backspace", "secondary-n"]);
        assert!(test_support::contents(cx, Scope::All).is_empty());
        assert_eq!(test_support::contents(cx, Scope::Trash), ["x"]);
    }

    #[gpui_kit::test]
    fn blank_draft_pending_sync_review_allows_close(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Keep for review"]);
        let path = dir.path().join("library.db");
        dashtext_core::Store::open(&path)
            .expect("store")
            .sync_init()
            .expect("enable sync schema");
        let (window, drafts) = open_drafts(cx);
        let db = rusqlite::Connection::open(path).expect("fixture connection");
        db.execute(
            "INSERT INTO draft_sync (draft_id,content,tags,flagged,folder,document,conflict)
             SELECT id,content,'[]',flagged,folder,X'01',1 FROM drafts",
            [],
        )
        .expect("record pending review");

        type_keys(cx, window, &["secondary-a", "backspace"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), [""]);
        assert!(cx.update(|c| drafts.update(c, |drafts, c| drafts.can_close(c))));
        assert_eq!(test_support::contents(cx, Scope::Inbox), [""]);
        assert!(test_support::contents(cx, Scope::Trash).is_empty());
        assert_eq!(
            db.query_row("SELECT conflict FROM draft_sync", [], |row| row
                .get::<_, i64>(0))
                .expect("pending review"),
            1
        );
        assert_eq!(
            db.query_row(
                "SELECT content FROM revisions ORDER BY revision DESC LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .expect("saved revision"),
            "Keep for review"
        );
    }

    #[gpui_kit::test]
    fn preview_shortcuts_share_an_editable_source_in_a_narrow_window(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["# Saturday"]);
        let (window, drafts) = open_drafts(cx);
        cx.simulate_window_resize(
            window.into(),
            gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(400.)),
        );
        cx.run_until_parked();
        let split =
            |cx: &mut TestAppContext| cx.update(|c| drafts.read(c).editor.read(c).split_preview());
        type_keys(cx, window, &["secondary-f"]);
        type_keys(cx, window, &["secondary-p"]);
        assert!(split(cx));
        assert!(!cx.update(|c| drafts.read(c).library_focused));
        type_keys(cx, window, &["secondary-end", "text: market"]);
        assert_eq!(
            open_content(cx, &drafts).as_deref(),
            Some("# Saturday market")
        );
        type_keys(cx, window, &["secondary-shift-m"]);
        assert!(!split(cx));
        type_keys(cx, window, &["secondary-p"]);
        assert!(split(cx));
        type_keys(cx, window, &["secondary-p"]);
        assert!(!split(cx));
    }

    #[gpui_kit::test]
    fn narrow_tile_switches_between_search_and_editing(cx: &mut TestAppContext) {
        use gpui_kit::px;
        use gpui_kit::size;
        let _dir = test_support::init(cx, &["Saturday", "Sunday"]);
        let (window, drafts) = open_drafts(cx);
        cx.simulate_window_resize(window.into(), size(px(640.), px(480.)));
        cx.run_until_parked();
        type_keys(cx, window, &["secondary-f"]);
        assert!(cx.update(|cx| drafts.read(cx).library_focused));
        type_keys(cx, window, &["text:Saturday"]);
        type_keys(cx, window, &["enter"]);
        assert!(!cx.update(|cx| drafts.read(cx).library_focused));
        type_keys(cx, window, &["text: market"]);
        assert_eq!(
            open_content(cx, &drafts).as_deref(),
            Some("Saturday market")
        );
        type_keys(cx, window, &["secondary-shift-b"]);
        assert!(cx.update(|cx| drafts.read(cx).library_focused));
        type_keys(cx, window, &["secondary-n"]);
        assert!(!cx.update(|cx| drafts.read(cx).library_focused));
        cx.simulate_window_resize(window.into(), size(px(1200.), px(800.)));
        cx.run_until_parked();
        type_keys(cx, window, &["secondary-shift-b"]);
        assert!(cx.update(|cx| drafts.read(cx).editor_only));
        type_keys(cx, window, &["secondary-f"]);
        assert!(!cx.update(|cx| drafts.read(cx).editor_only));
    }

    #[gpui_kit::test]
    fn quick_open_and_templates_use_stable_ids(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["Saturday market", "Sunday"]);
        let (window, drafts) = open_drafts(cx);
        for key in ["secondary-o", "text:strdymrkt", "enter", "secondary-alt-p"] {
            type_keys(cx, window, &[key]);
        }
        assert_eq!(
            open_content(cx, &drafts).as_deref(),
            Some("Saturday market")
        );
        cx.update(|cx| {
            let view = drafts.read(cx);
            let library = view.library.clone();
            let id = view.current_draft(cx).expect("open").id();
            assert!(library.read(cx).pins().expect("pins").contains(&id));
            library
                .update(cx, |l, c| {
                    l.create_tagged("Meeting [[date]]", false, "template,project", c)
                })
                .expect("template");
        });
        for key in [
            "secondary-alt-t",
            "enter",
            "secondary-alt-d",
            "secondary-alt-d",
        ] {
            type_keys(cx, window, &[key]);
        }
        let notes = test_support::contents(cx, Scope::All);
        assert_eq!(notes.len(), 5);
        assert_eq!(
            notes.iter().filter(|s| s.starts_with("Meeting ")).count(),
            2
        );
        assert!(open_content(cx, &drafts).expect("daily").starts_with("# "));
    }

    #[gpui_kit::test]
    fn switching_immediately_keeps_the_last_edit(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["Original"]);
        let (window, _) = open_drafts(cx);
        type_keys(cx, window, &["text: change", "secondary-n"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Original change"]
        );
        type_keys(cx, window, &["text:New", "secondary-n"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["New", "Original change"]
        );
    }

    #[gpui_kit::test]
    fn agent_edit_during_typing_preserves_both_versions(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Original"]);
        let (window, drafts) = open_drafts(cx);
        let agent = dashtext_core::Store::open(&dir.path().join("library.db")).expect("agent");
        let original = cx.update(|cx| drafts.read(cx).current_draft(cx).expect("draft"));
        // Do not advance the clock. The editor's last keystrokes are still pending.
        cx.update_window(window.into(), |_, window, cx| window.input(" human", cx))
            .expect("type");
        let saved = agent
            .replace_content_if_hash(original.id(), &original.content_hash(), "Original agent")
            .expect("external edit");
        cx.update(|cx| {
            let library = drafts.read(cx).library.clone();
            library.update(cx, crate::library::Library::reload);
        });
        cx.run_until_parked();
        type_keys(cx, window, &["secondary-s"]);
        let copy = cx.update(|cx| drafts.read(cx).current_draft(cx).expect("copy"));
        assert_ne!(copy.id(), original.id());
        assert_eq!(copy.content(), "Original human");
        assert_eq!(copy.tags(), ["conflict"]);
        assert_eq!(agent.draft(original.id()).expect("read"), Some(saved));
        assert_eq!(agent.inbox_count().expect("count"), 2);
    }

    #[gpui_kit::test]
    fn failed_save_blocks_navigation_and_close_until_retry(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Original"]);
        let (window, drafts) = open_drafts(cx);
        let db = rusqlite::Connection::open(dir.path().join("library.db")).expect("db");
        db.execute_batch("CREATE TRIGGER fail BEFORE UPDATE OF content ON drafts BEGIN SELECT RAISE(ABORT,'busy'); END;").expect("trigger");
        type_keys(cx, window, &["text: change"]);
        type_keys(cx, window, &["secondary-n", "secondary-w"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Original"]);
        assert!(cx.update(|cx| drafts.read(cx).editor.read(cx).error().is_some()));
        db.execute_batch("DROP TRIGGER fail").expect("retry");
        type_keys(cx, window, &["secondary-s"]);
        assert_eq!(
            open_content(cx, &drafts).as_deref(),
            Some("Original change")
        );
        assert!(cx.update(|cx| drafts.read(cx).editor.read(cx).error().is_none()));
        type_keys(cx, window, &["secondary-n"]);
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Original change"]
        );
        assert_eq!(open_content(cx, &drafts), None);
    }

    #[gpui_kit::test]
    fn archiving_moves_on_to_the_next_draft(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Older", "Newer"]);
        let (window, drafts) = open_drafts(cx);
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("Newer"));

        type_keys(cx, window, &["secondary-shift-a"]);

        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Older"]);
        assert_eq!(test_support::contents(cx, Scope::Archive), ["Newer"]);
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("Older"));
    }

    #[gpui_kit::test]
    fn trash_and_restore(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Keep me"]);
        let (window, drafts) = open_drafts(cx);

        type_keys(cx, window, &["secondary-shift-backspace", "secondary-5"]);
        assert_eq!(test_support::contents(cx, Scope::Trash), ["Keep me"]);
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("Keep me"));

        type_keys(cx, window, &["secondary-shift-backspace"]);
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Keep me"]);
    }

    #[gpui_kit::test]
    fn failed_edit_keeps_flagged_draft_selected_until_unflag_retry(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["Original"]);
        let (window, drafts) = open_drafts(cx);
        type_keys(cx, window, &["secondary-shift-l", "secondary-2"]);
        let db = rusqlite::Connection::open(dir.path().join("library.db")).expect("db");
        db.execute_batch("CREATE TRIGGER fail BEFORE UPDATE OF content ON drafts BEGIN SELECT RAISE(ABORT,'busy'); END;").expect("trigger");

        type_keys(cx, window, &["text: change", "secondary-shift-l"]);
        assert_eq!(test_support::contents(cx, Scope::Flagged), ["Original"]);
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("Original"));
        assert!(cx.update(|cx| drafts.read(cx).editor.read(cx).error().is_some()));

        db.execute_batch("DROP TRIGGER fail").expect("retry");
        type_keys(cx, window, &["secondary-shift-l"]);
        assert!(test_support::contents(cx, Scope::Flagged).is_empty());
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Original change"]
        );
        assert_eq!(open_content(cx, &drafts), None);
    }

    #[gpui_kit::test]
    fn unflagging_in_flagged_moves_on_to_the_next_draft(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Keep", "Unflag me"]);
        let (window, drafts) = open_drafts(cx);

        // Flag both, then view only flagged drafts.
        type_keys(cx, window, &["secondary-shift-l"]);
        type_keys(cx, window, &["escape"]);
        type_keys(cx, window, &["down"]);
        type_keys(cx, window, &["secondary-shift-l"]);
        type_keys(cx, window, &["secondary-2"]);
        assert_eq!(
            test_support::contents(cx, Scope::Flagged),
            ["Unflag me", "Keep"]
        );
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("Unflag me"));

        type_keys(cx, window, &["secondary-shift-l"]);

        assert_eq!(test_support::contents(cx, Scope::Flagged), ["Keep"]);
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("Keep"));
    }

    #[gpui_kit::test]
    fn a_blank_draft_moved_to_the_trash_is_kept(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Other"]);
        let (window, _) = open_drafts(cx);

        // One step at a time: each waits for focus changes and autosave.
        type_keys(cx, window, &["secondary-n"]);
        type_keys(cx, window, &["text:x"]);
        type_keys(cx, window, &["backspace"]);
        type_keys(cx, window, &["secondary-shift-backspace"]);

        assert_eq!(test_support::contents(cx, Scope::Trash), [""]);
    }

    #[gpui_kit::test]
    fn saved_filter_tracks_changes_and_the_inbox_command_clears_it(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["First", "Second"]);
        let (window, drafts) = open_drafts(cx);
        cx.update_window(window.into(), |_, window, cx| {
            drafts.update(cx, |this, cx| {
                let mut view = dashtext_core::Workspace::new("Work");
                view.set_filter("tag:work");
                this.library.read(cx).save_workspace(&view).expect("save");
                this.workspaces.push(view.clone());
                this.switch_workspace(view, window, cx);
                this.library
                    .update(cx, |lib, cx| {
                        lib.create_tagged("Third", false, "Work/Notes", cx)
                    })
                    .expect("create");
            });
        })
        .expect("window");
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| drafts.read(cx).list.read(cx).delegate().len()),
            1
        );
        cx.update_window(window.into(), |_, window, cx| {
            drafts.update(cx, |this, cx| this.show_scope(Scope::Inbox, window, cx));
        })
        .expect("window");
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| drafts.read(cx).list.read(cx).delegate().len()),
            3
        );
    }

    #[gpui_kit::test]
    fn new_workspace_preserves_the_search_and_parent_filter(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Buy oat milk", "Buy oat flour", "Milk"]);
        let (window, drafts) = open_drafts(cx);
        for key in [
            "secondary-f",
            "text:is:untagged",
            "secondary-alt-n",
            "text:Needs tags",
            "enter",
        ] {
            type_keys(cx, window, &[key]);
        }
        for key in [
            "secondary-f",
            "text:\"Buy oat\" -flour",
            "secondary-alt-n",
            "text:Shopping",
            "enter",
        ] {
            type_keys(cx, window, &[key]);
        }
        type_keys(cx, window, &["secondary-f", "text:missing"]);
        type_keys(cx, window, &["escape"]);
        cx.update(|cx| {
            let view = drafts.read(cx);
            assert_eq!(view.workspace.name(), "Shopping");
            assert_eq!(view.workspace.filter(), r#"is:untagged "Buy oat" -flour"#);
            assert_eq!(view.list.read(cx).delegate().len(), 1);
            assert!(view.list.read(cx).delegate().search_text.is_empty());
        });
    }

    #[gpui_kit::test]
    fn correcting_an_empty_search_selects_the_first_match_for_enter(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Saturday", "Sunday"]);
        let (window, drafts) = open_drafts(cx);
        type_keys(cx, window, &["secondary-f", "text:Saturdayx"]);
        cx.update(|cx| {
            let list = drafts.read(cx).list.read(cx);
            assert_eq!(list.delegate().len(), 0);
            assert!(list.selected_index().is_none());
        });
        type_keys(cx, window, &["backspace"]);
        cx.update(|cx| {
            let list = drafts.read(cx).list.read(cx);
            assert_eq!(list.delegate().len(), 1);
            assert_eq!(
                list.selected_index(),
                Some(gpui_kit::component::IndexPath::new(0))
            );
        });
        type_keys(cx, window, &["enter"]);
        assert_eq!(open_content(cx, &drafts).as_deref(), Some("Saturday"));
    }

    #[gpui_kit::test]
    fn escape_clears_search_then_returns_to_the_editor(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Saturday", "Sunday"]);
        let (window, drafts) = open_drafts(cx);
        cx.simulate_window_resize(
            window.into(),
            gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(480.)),
        );
        cx.run_until_parked();
        type_keys(cx, window, &["secondary-f", "text:Saturdayx"]);
        type_keys(cx, window, &["escape"]);
        assert!(cx.update(|cx| drafts.read(cx).library_focused));
        cx.update(|cx| {
            let list = drafts.read(cx).list.read(cx);
            assert!(!list.delegate().has_query());
        });
        type_keys(cx, window, &["escape"]);
        assert!(!cx.update(|cx| drafts.read(cx).library_focused));
        type_keys(cx, window, &["text: afternoon"]);
        assert_eq!(
            open_content(cx, &drafts).as_deref(),
            Some("Sunday afternoon")
        );
    }

    #[gpui_kit::test]
    fn search_filters_the_list(cx: &mut TestAppContext) {
        let _library =
            test_support::init(cx, &["Buy oat milk", "Call the dentist", "Milk the cow"]);
        let (window, drafts) = open_drafts(cx);

        type_keys(cx, window, &["secondary-f", "text:milk -cow"]);

        let matches = cx.update(|cx| {
            let list = drafts.read(cx).list.read(cx).delegate();
            (0..list.len())
                .filter_map(|row| list.draft_at(gpui_kit::component::IndexPath::new(row)))
                .map(|draft| draft.content().to_owned())
                .collect::<Vec<_>>()
        });
        assert_eq!(matches, ["Buy oat milk"]);
    }

    #[gpui_kit::test]
    #[ignore = "benchmark: cargo test -p dashtext bench_ -- --ignored --nocapture"]
    fn bench_typing_and_navigation(cx: &mut TestAppContext) {
        use std::time::Instant;

        let seed: Vec<String> = (0..300)
            .map(|ix| format!("Draft {ix}\n{}", "lorem ipsum dolor sit amet ".repeat(20)))
            .collect();
        let seed: Vec<&str> = seed.iter().map(String::as_str).collect();
        let _library = test_support::init(cx, &seed);
        let (window, _) = open_drafts(cx);

        let text = "The quick brown fox jumps over";
        let started = Instant::now();
        cx.update_window(window.into(), |_, window, cx| {
            for ch in text.chars() {
                window.input(&ch.to_string(), cx);
            }
        })
        .expect("drafts window is open");
        let typing = started.elapsed() / u32::try_from(text.len()).expect("short text");

        let started = Instant::now();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        let autosave = started.elapsed();

        cx.update_window(window.into(), |_, window, cx| window.press("escape", cx))
            .expect("drafts window is open");
        let started = Instant::now();
        cx.update_window(window.into(), |_, window, cx| {
            for _ in 0..25 {
                window.press("down", cx);
            }
        })
        .expect("drafts window is open");
        let navigation = started.elapsed() / 25;

        eprintln!("BENCH typing/key={typing:?} autosave={autosave:?} list-step={navigation:?}");
    }
}
