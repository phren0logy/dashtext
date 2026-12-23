use std::cell::OnceCell;
use std::time::Duration;

use dashtext_core::Draft;
use dashtext_core::DraftId;
use dashtext_core::Folder;
use dashtext_core::Scope;
use dashtext_core::ScopeCounts;
use dashtext_core::Sort;
use dashtext_core::Store;
use dashtext_core::Timestamp;
use dashtext_core::Workspace;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::EventEmitter;
use gpui_kit::Global;

/// Drafts in the trash longer than this are deleted for good.
const TRASH_RETENTION: Duration = Duration::from_hours(30 * 24);

/// How often a running app looks for drafts past the trash retention.
const TRASH_PURGE_INTERVAL: Duration = Duration::from_hours(1);

/// The draft library as seen by the UI.
///
/// Owns the [`Store`] and is the single place drafts are changed, so every
/// window observes the same state. Each mutation emits a [`LibraryEvent`]
/// naming what changed, so views can patch what they show instead of
/// re-reading the library.
pub struct Library {
    store: Store,
    counts: OnceCell<ScopeCounts>,
}

#[derive(Clone, Debug)]
pub enum LibraryEvent {
    /// One draft was created or changed; this is its new state.
    Saved(Draft),
    /// One draft was permanently deleted.
    Deleted(DraftId),
    /// Anything may have changed (many drafts at once, or another process).
    Reloaded,
}

impl EventEmitter<LibraryEvent> for Library {}

struct GlobalLibrary(Entity<Library>);

impl Global for GlobalLibrary {}

impl Library {
    pub fn init(store: Store, cx: &mut App) {
        let library = cx.new(|cx| {
            let mut library = Self {
                store,
                counts: OnceCell::new(),
            };
            library.purge_old_trash(cx);
            // The app may run for weeks; keep emptying the trash while it does.
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(TRASH_PURGE_INTERVAL).await;
                    if this.update(cx, Self::purge_old_trash).is_err() {
                        break;
                    }
                }
            })
            .detach();
            library
        });
        cx.set_global(GlobalLibrary(library));
    }

    /// Deletes drafts that have been in the trash past the retention period.
    fn purge_old_trash(&mut self, cx: &mut Context<Self>) {
        let retention = i64::try_from(TRASH_RETENTION.as_millis()).unwrap_or(i64::MAX);
        match self
            .store
            .purge_trash(Timestamp::now().minus_millis(retention))
        {
            Ok(0) => {}
            Ok(purged) => {
                log::info!("deleted {purged} drafts that were in the trash for 30 days");
                self.changed(LibraryEvent::Reloaded, cx);
            }
            Err(error) => log::warn!("could not purge old drafts from the trash: {error}"),
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn release_caches(&self) {
        if let Err(error) = self.store.release_caches() {
            log::debug!("Could not release idle library caches: {error}");
        }
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalLibrary>().0.clone()
    }

    pub fn counts(&self) -> ScopeCounts {
        // A capture-only process never needs sidebar totals.
        *self.counts.get_or_init(|| {
            self.store.counts().unwrap_or_else(|error| {
                log::error!("could not count drafts: {error}");
                ScopeCounts::default()
            })
        })
    }

    pub fn drafts(&self, scope: Scope, sort: Sort) -> anyhow::Result<Vec<Draft>> {
        Ok(self.store.drafts(scope, sort)?)
    }

    pub fn draft(&self, id: DraftId) -> anyhow::Result<Option<Draft>> {
        Ok(self.store.draft(id)?)
    }

    pub fn default_workspace(&self) -> anyhow::Result<Workspace> {
        Ok(self.store.default_workspace()?)
    }

    pub fn add_examples(&mut self, texts: &[&str], cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.store.populate_empty_inbox(texts)?;
        self.reload(cx);
        Ok(())
    }

    pub fn save_workspace(&self, workspace: &Workspace) -> anyhow::Result<()> {
        Ok(self.store.save_workspace(workspace)?)
    }

    pub fn preview_import(
        &self,
        drafts: &[dashtext_core::ImportDraft],
    ) -> anyhow::Result<dashtext_core::ImportPreview> {
        Ok(self.store.preview_import(drafts)?)
    }

    pub fn import(
        &mut self,
        drafts: &[dashtext_core::ImportDraft],
        policy: dashtext_core::ConflictPolicy,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<usize> {
        let count = self.store.import_with_policy(drafts, policy)?;
        if count > 0 {
            self.reload(cx);
        }
        Ok(count)
    }

    pub fn workspaces(&self) -> anyhow::Result<Vec<Workspace>> {
        Ok(self.store.workspaces()?)
    }
    pub fn delete_workspace(&self, workspace: &Workspace) -> anyhow::Result<()> {
        Ok(self.store.delete_workspace(workspace.id())?)
    }
    pub fn tags(&self) -> anyhow::Result<Vec<String>> {
        Ok(self.store.tags()?)
    }
    pub fn history(&self, id: DraftId) -> anyhow::Result<Vec<(i64, Timestamp, String)>> {
        Ok(self.store.history(id)?)
    }
    pub fn record_action(
        &self,
        id: DraftId,
        filename: &str,
        succeeded: bool,
    ) -> anyhow::Result<()> {
        Ok(self.store.record_action(id, filename, succeeded)?)
    }

    pub fn action_runs(&self, id: DraftId) -> anyhow::Result<Vec<dashtext_core::ActionRun>> {
        Ok(self.store.action_runs(id)?)
    }

    pub fn clear_action_runs(&self, id: DraftId) -> anyhow::Result<()> {
        Ok(self.store.clear_action_runs(id)?)
    }

    pub fn capture_clients(&self) -> anyhow::Result<Vec<dashtext_core::CaptureClient>> {
        Ok(self.store.capture_clients()?)
    }
    pub fn create_token(&self, label: &str) -> anyhow::Result<String> {
        crate::api::create_token(&self.store, label)
    }
    pub fn revoke_client(&self, id: i64) -> anyhow::Result<()> {
        self.store.revoke_client(id)?;
        Ok(())
    }
    /// Only an interrupted editor leaves this marker behind. Keep text in
    /// the draft and its normal revision history, never in a second cache.
    pub fn remember_editor(&self, id: Option<DraftId>) -> anyhow::Result<()> {
        match id {
            Some(id) => self.store.set_setting("editor.active", &id.to_string())?,
            None => self.store.remove_setting("editor.active")?,
        }
        Ok(())
    }

    pub fn interrupted_editor(&self) -> Option<DraftId> {
        let id = self.setting("editor.active")?.parse().ok()?;
        self.store
            .draft(id)
            .ok()
            .flatten()
            .filter(|draft| draft.folder() != Folder::Trash)
            .map(|draft| draft.id())
    }

    pub fn recent_titles<T>(
        &self,
        map: impl FnMut(DraftId, &str, &str) -> T,
    ) -> anyhow::Result<Vec<T>> {
        Ok(self.store.recent_titles(map)?)
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.store.setting(key).unwrap_or_else(|e| {
            log::warn!("Unable to read {key}: {e}");
            None
        })
    }
    pub fn set_setting(&self, key: &str, value: &str) -> anyhow::Result<()> {
        Ok(self.store.set_setting(key, value)?)
    }
    pub fn set_tags(
        &mut self,
        id: DraftId,
        tags: &str,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Draft> {
        let draft = self.store.set_tags(id, tags)?;
        Self::content_changed(&draft, cx);
        Ok(draft)
    }

    pub fn create(
        &mut self,
        content: &str,
        flagged: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Draft> {
        self.create_tagged(content, flagged, "", cx)
    }

    pub fn reviewed(
        &self,
        pair: &dashtext_core::Comparison,
    ) -> Option<dashtext_core::ReviewChoice> {
        self.store.reviewed(pair).ok().flatten()
    }

    pub fn decide(
        &mut self,
        pair: &dashtext_core::Comparison,
        choice: dashtext_core::ReviewChoice,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<Draft>> {
        let copy = self.store.decide(pair, choice)?;
        if let Some(draft) = &copy {
            self.changed(LibraryEvent::Saved(draft.clone()), cx);
        }
        Ok(copy)
    }

    pub fn create_tagged(
        &mut self,
        content: &str,
        flagged: bool,
        tags: &str,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Draft> {
        let draft = self
            .store
            .create_tagged(content, Folder::Inbox, flagged, tags)?;
        self.changed(LibraryEvent::Saved(draft.clone()), cx);
        Ok(draft)
    }

    pub fn update_content(
        &mut self,
        id: DraftId,
        base: &str,
        content: &str,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Draft> {
        let draft = self.store.save_edit(id, base, content)?;
        if draft.id() != id {
            self.changed(LibraryEvent::Reloaded, cx);
        }
        Self::content_changed(&draft, cx);
        Ok(draft)
    }

    // Editing text or tags does not move or flag a draft. Avoid counting every
    // row on each autosave. Conflict copies trigger a separate reload above.
    fn content_changed(draft: &Draft, cx: &mut Context<Self>) {
        cx.emit(LibraryEvent::Saved(draft.clone()));
        cx.notify();
    }

    pub fn set_flagged(
        &mut self,
        id: DraftId,
        flagged: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Draft> {
        let draft = self.store.set_flagged(id, flagged)?;
        self.changed(LibraryEvent::Saved(draft.clone()), cx);
        Ok(draft)
    }

    pub fn move_many(
        &mut self,
        ids: &[DraftId],
        folder: Folder,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Vec<(DraftId, Folder)>> {
        let moved = self.store.move_many(ids, folder)?;
        self.reload(cx);
        Ok(moved)
    }

    pub fn undo_moves(
        &mut self,
        moves: &[(DraftId, Folder)],
        expected: Folder,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Vec<Draft>> {
        let restored = self.store.undo_moves(moves, expected)?;
        self.reload(cx);
        Ok(restored)
    }

    pub fn flag_many(
        &mut self,
        ids: &[DraftId],
        flagged: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.store.flag_many(ids, flagged)?;
        self.reload(cx);
        Ok(())
    }

    pub fn move_to(
        &mut self,
        id: DraftId,
        folder: Folder,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Draft> {
        let draft = self.store.move_to(id, folder)?;
        self.changed(LibraryEvent::Saved(draft.clone()), cx);
        Ok(draft)
    }

    /// Records that a draft was opened. Access time only affects sorting by
    /// "accessed", so this does not announce a change.
    pub fn mark_accessed(&self, id: DraftId) -> anyhow::Result<()> {
        Ok(self.store.mark_accessed(id)?)
    }

    pub fn delete(&mut self, id: DraftId, cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.store.delete(id)?;
        self.changed(LibraryEvent::Deleted(id), cx);
        Ok(())
    }

    pub fn empty_trash(&mut self, cx: &mut Context<Self>) -> anyhow::Result<usize> {
        let removed = self.store.empty_trash()?;
        self.changed(LibraryEvent::Reloaded, cx);
        Ok(removed)
    }

    /// Unsaved quick capture text, kept so closing the capture window (or
    /// quitting) never loses what was typed.
    pub fn capture_state(&self) -> anyhow::Result<(String, String, bool)> {
        Ok(self.store.capture_state()?)
    }

    #[cfg(test)]
    pub fn capture_buffer(&self) -> anyhow::Result<String> {
        Ok(self.capture_state()?.0)
    }

    pub fn stash_capture(&self, text: &str, tags: &str, flagged: bool) -> anyhow::Result<()> {
        self.store.stash_capture(text, tags, flagged)?;
        crate::widget::emit(None, Some(!text.trim().is_empty()));
        Ok(())
    }

    pub fn pins(&self) -> anyhow::Result<std::collections::HashSet<DraftId>> {
        Ok(self.store.pins()?)
    }
    pub fn toggle_pin(&self, id: DraftId) -> anyhow::Result<bool> {
        Ok(self.store.toggle_pin(id)?)
    }
    pub fn scratchpad(&mut self, cx: &mut Context<Self>) -> anyhow::Result<Draft> {
        let pad = self.store.scratchpad()?;
        self.changed(LibraryEvent::Reloaded, cx);
        Ok(pad)
    }

    pub fn promote_scratchpad(
        &mut self,
        id: DraftId,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.store.promote_scratchpad(Some(id))?;
        self.changed(LibraryEvent::Reloaded, cx);
        Ok(())
    }

    pub fn daily(&mut self, cx: &mut Context<Self>) -> anyhow::Result<Draft> {
        let draft = self
            .store
            .daily(&chrono::Local::now().format("%Y-%m-%d").to_string())?;
        self.changed(LibraryEvent::Saved(draft.clone()), cx);
        Ok(draft)
    }
    pub fn batch(
        &mut self,
        ids: &[DraftId],
        action: dashtext_core::Batch<'_>,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<Draft>> {
        let result = self.store.batch(ids, action)?;
        self.reload(cx);
        Ok(result)
    }
    pub fn append_daily_capture(
        &mut self,
        text: &str,
        tags: &str,
        flagged: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let date = chrono::Local::now().format("%Y-%m-%d").to_string();
        self.store
            .append_daily_capture(&date, text, tags, flagged)?;
        self.reload(cx);
        Ok(())
    }

    pub fn commit_capture(
        &mut self,
        text: &str,
        tags: &str,
        flagged: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<DraftId> {
        let draft = self.store.commit_capture(text, tags, flagged)?;
        let id = draft.id();
        self.changed(LibraryEvent::Saved(draft), cx);
        Ok(id)
    }

    pub fn extend_draft(
        &mut self,
        id: DraftId,
        text: &str,
        prepend: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let draft = self.store.extend_draft(id, text, prepend)?;
        self.changed(LibraryEvent::Saved(draft), cx);
        Ok(())
    }

    pub fn extend_capture(
        &mut self,
        target: (DraftId, bool),
        text: &str,
        tags: &str,
        flagged: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.store
            .extend_capture(target.0, text, target.1, tags, flagged)?;
        self.reload(cx);
        Ok(())
    }

    pub fn discard_blank(
        &mut self,
        id: DraftId,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<Draft>> {
        let draft = self.store.discard_blank(id)?;
        if let Some(draft) = &draft {
            self.changed(LibraryEvent::Saved(draft.clone()), cx);
        }
        Ok(draft)
    }

    /// Re-reads the library after another process changed it.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.changed(LibraryEvent::Reloaded, cx);
    }

    // The CLI or API has already sent the widget its destination. A second
    // event here could overwrite the receipt before Quickshell sees it.
    pub fn external_reload(&mut self, cx: &mut Context<Self>) {
        self.counts.take();
        cx.emit(LibraryEvent::Reloaded);
        cx.notify();
    }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub(crate) fn apply_sync(
        &mut self,
        edit: &crate::sync::Edit,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        edit.apply(&mut self.store)?;
        if edit.visible() {
            self.reload(cx);
        }
        Ok(())
    }
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub(crate) fn sync_delete(
        &mut self,
        id: DraftId,
        digest: [u8; 32],
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if self.store.sync_delete(id, digest)? {
            self.reload(cx);
        }
        Ok(())
    }
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub(crate) fn sync_reader(&self) -> &Store {
        &self.store
    }

    fn changed(&mut self, event: LibraryEvent, cx: &mut Context<Self>) {
        let before = self.counts.take();
        if before.is_none_or(|totals| totals.get(Scope::Inbox) != self.counts().get(Scope::Inbox)) {
            crate::widget::emit(Some("refresh"), None);
        }
        cx.emit(event);
        cx.notify();
    }
}
