mod modes;
#[path = "outline.rs"]
pub(crate) mod outline;
mod proof;
#[cfg(test)]
mod stability;
#[path = "writing.rs"]
mod writing;

use std::time::Duration;

use dashtext_core::Draft;
use dashtext_core::DraftId;
use dashtext_core::Folder;
use dashtext_core::TextStats;
use gpui_kit::AnimationExt as _;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::EventEmitter;
use gpui_kit::FocusHandle;
use gpui_kit::Focusable;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement as _;
use gpui_kit::Render;
use gpui_kit::SharedString;
use gpui_kit::Styled as _;
use gpui_kit::Subscription;
use gpui_kit::Task;
use gpui_kit::Window;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::Editor;
use gpui_kit::component::input::EditorState;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::text::TextView;
use gpui_kit::div;
use gpui_kit::prelude::FluentBuilder as _;

use crate::file_editor::preview::LIVE_UPDATE_LIMIT;
use crate::file_editor::preview::MarkdownPreview;
use crate::file_editor::preview::preserve_position;
use crate::i18n::tr;
use crate::library::Library;

/// How long typing must pause before the draft is written to the library.
const SAVE_DELAY: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorRole {
    Main,
    Scratchpad,
}

/// Edits one draft at a time and keeps it saved.
///
/// The editor always holds a draft: either one from the library or a new,
/// unsaved one. A new draft is added to the library when its first
/// non-blank text is typed, and a draft left blank is discarded when the
/// editor moves on, so empty drafts never pile up.
pub struct DraftEditor {
    library: Entity<Library>,
    input: Entity<EditorState>,
    /// The library's copy of the open draft; `None` for a new, unsaved draft.
    draft: Option<Draft>,
    /// Last loaded or saved input. A command can run before the queued
    /// Change event, so a dirty flag alone would lose the final keystroke.
    saved_text: SharedString,
    /// Ignores the change event produced by loading text programmatically.
    loading: bool,
    role: EditorRole,
    focused_writing: bool,
    modes: modes::WritingModes,
    preview: Option<MarkdownPreview>,
    prepare_preview: Option<Task<()>>,
    proof: proof::Proof,
    save_task: Task<()>,
    // Continuous typing should never postpone autosave indefinitely.
    checkpoint: Option<Task<()>>,
    /// Counts for the status bar, refreshed alongside the preview.
    stats: TextStats,
    count_task: Option<Task<()>>,
    summary_pending: bool,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Debug)]
pub enum DraftEditorEvent {
    /// A new draft was added to the library.
    Created(DraftId),
    Conflict(DraftId),
}

impl EventEmitter<DraftEditorEvent> for DraftEditor {}

impl DraftEditor {
    pub fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .searchable(false)
                .auto_close(false)
                .folding(false)
                .line_number(false)
                .soft_wrap(true)
                .placeholder(tr("Start typing…"))
        });
        let subscriptions = vec![
            cx.observe_global_in::<crate::i18n::Language>(window, |this, w, c| {
                this.input.update(c, |input, c| {
                    input.set_placeholder(tr("Start typing…"), w, c);
                });
                c.notify();
            }),
            cx.observe_global_in::<crate::preferences::Preferences>(window, |this, w, c| {
                this.schedule_proof(w, c);
            }),
            cx.subscribe_in(&input, window, Self::on_input_event),
            cx.observe(&input, |this, input, c| {
                if let Some(preview) = this.preview.as_mut().filter(|p| p.visible) {
                    preview.follow(&input, false, c);
                }
            }),
            cx.on_app_quit(|this, cx| {
                this.finish(cx);
                async {}
            }),
        ];

        Self {
            library,
            input,
            draft: None,
            saved_text: SharedString::default(),
            loading: false,
            role: EditorRole::Main,
            focused_writing: false,
            modes: modes::WritingModes::default(),
            preview: None,
            prepare_preview: None,
            proof: proof::Proof::default(),
            save_task: Task::ready(()),
            checkpoint: None,
            stats: TextStats::default(),
            count_task: None,
            summary_pending: false,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    // Byte offsets match GPUI. An end-of-note caret follows appended text.
    // Store no draft text and write only after a save or when leaving the editor.
    fn remember_cursor(&self, cx: &gpui_kit::App) {
        let Some(draft) = self.draft() else { return };
        if draft.folder() == Folder::Trash || self.error.is_some() {
            return;
        }
        let library = self.library.read(cx);
        let key = format!("editor.cursor.{}", draft.id());
        let cursor = self.input.read(cx).cursor();
        let position = if cursor >= self.saved_text.len() {
            "end".to_owned()
        } else {
            cursor.to_string()
        };
        let previous = library.setting(&key);
        if previous.as_deref().unwrap_or("end") != position
            && let Err(error) = library.set_setting(&key, &position)
        {
            log::warn!("Cannot remember editor cursor: {error}");
        }
    }

    /// Include edits still waiting for the autosave timer.
    pub fn action_text(&self, cx: &gpui_kit::App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub(crate) fn section_input(&self) -> Entity<EditorState> {
        self.input.clone()
    }

    pub fn selection(&self, cx: &gpui_kit::App) -> std::ops::Range<usize> {
        self.input.read(cx).selected_range()
    }

    pub fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref()
    }

    pub fn draft_id(&self) -> Option<DraftId> {
        self.draft.as_ref().map(Draft::id)
    }

    pub(super) fn open_pad(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        self.role = EditorRole::Scratchpad;
        self.load(Some(draft), window, cx);
    }

    /// Refresh a second view of the same draft only when its input is clean.
    /// A simultaneous edit goes through the existing conflict-copy path.
    pub(super) fn sync_saved(
        &mut self,
        draft: &Draft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.draft_id() == Some(draft.id())
            && draft.content() != self.saved_text.as_ref()
            && self.input.read(cx).value() == self.saved_text
        {
            self.load(Some(draft.clone()), window, cx);
        } else {
            self.adopt(draft, cx);
        }
    }

    /// Opens `draft`, saving (or discarding) the one being edited.
    pub fn open(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft_id() == Some(draft.id()) {
            return;
        }
        if !self.finish(cx) {
            return;
        }
        if let Err(error) = self.library.read(cx).mark_accessed(draft.id()) {
            log::warn!("could not record access to {}: {error}", draft.id());
        }
        self.load(Some(draft), window, cx);
    }

    /// Starts a new, unsaved draft.
    pub fn new_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.finish(cx) {
            self.load(None, window, cx);
        }
    }

    /// Takes `draft` as the library's latest copy if it is the open draft.
    pub fn adopt(&mut self, draft: &Draft, cx: &mut Context<Self>) {
        if self.draft_id() == Some(draft.id()) {
            self.draft = Some(draft.clone());
            cx.notify();
        }
    }

    /// Adopts the library's latest copy of the open draft (after it was
    /// flagged or moved, for example) without touching the text being edited.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.draft_id() else {
            return;
        };
        match self.library.read(cx).draft(id) {
            Ok(Some(latest)) => {
                if latest.content() != self.saved_text.as_ref()
                    && self.input.read(cx).value() == self.saved_text
                {
                    self.load(Some(latest), window, cx);
                } else {
                    self.draft = Some(latest);
                }
            }
            // Deleted on purpose elsewhere (another window, a script). Honor
            // that: saving the text again would bring the draft back as new.
            Ok(None) => {
                self.checkpoint = None;
                self.save_task = Task::ready(());
                self.load(None, window, cx);
            }
            Err(error) => log::warn!("could not refresh draft {id}: {error}"),
        }
        cx.notify();
    }

    /// Writes pending changes to the library now.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.checkpoint = None;
        self.save_task = Task::ready(());
        let text = self.input.read(cx).value();
        let deferred = self.summary_pending;
        if deferred {
            self.refresh_summary(&text, cx);
        }
        if text == self.saved_text {
            if self.error.take().is_some() || deferred {
                cx.notify();
            }
            return;
        }
        let result = match self.draft_id() {
            Some(id) => self.library.update(cx, |library, cx| {
                library.update_content(id, &self.saved_text, &text, cx)
            }),
            None if text.trim().is_empty() => {
                self.saved_text = text;
                self.error = None;
                cx.notify();
                return;
            }
            None => {
                let created = self
                    .library
                    .update(cx, |library, cx| library.create(&text, false, cx));
                if let Ok(draft) = &created {
                    cx.emit(DraftEditorEvent::Created(draft.id()));
                }
                created
            }
        };

        match result {
            Ok(draft) => {
                if self.draft_id().is_some_and(|id| id != draft.id()) {
                    cx.emit(DraftEditorEvent::Conflict(draft.id()));
                }
                if self.draft_id() != Some(draft.id()) {
                    self.remember(Some(draft.id()), cx);
                }
                self.draft = Some(draft);
                self.saved_text = text;
                self.error = None;
                self.remember_cursor(cx);
            }
            Err(error) => {
                log::error!("could not save draft: {error:#}");
                self.error = Some(tr("Couldn’t save this draft. Your text is kept here.").into());
            }
        }
        cx.notify();
    }

    /// Saves the open draft, or discards it if it is blank. Call before the
    /// editor goes away.
    ///
    /// Blank drafts in the trash are kept: they are there on purpose, and
    /// the move to the trash may still be undone.
    pub fn finish(&mut self, cx: &mut Context<Self>) -> bool {
        let blank = self.input.read(cx).value().trim().is_empty();
        let trashed = self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.folder() == Folder::Trash);
        match self.draft_id() {
            Some(id) if blank && !trashed && self.role == EditorRole::Main => {
                self.checkpoint = None;
                self.save_task = Task::ready(());
                match self
                    .library
                    .update(cx, |library, cx| library.discard_blank(id, cx))
                {
                    Ok(draft) => {
                        if let Some(draft) = draft {
                            self.draft = Some(draft);
                        }
                        self.saved_text = self.input.read(cx).value();
                        self.error = None;
                    }
                    Err(error) => {
                        log::warn!("could not move erased draft {id} to Trash: {error:#}");
                        self.error =
                            Some(tr("Couldn’t move this draft to Trash. Try again.").into());
                    }
                }
                cx.notify();
            }
            _ => self.save(cx),
        }
        if self.error.is_none() {
            self.remember_cursor(cx);
            self.remember(None, cx);
        }
        self.error.is_none()
    }

    fn remember(&self, id: Option<DraftId>, cx: &gpui_kit::App) {
        if self.role == EditorRole::Scratchpad {
            return;
        }
        if let Err(error) = self.library.read(cx).remember_editor(id) {
            log::warn!("Cannot record editor session: {error}");
        }
    }

    fn load(&mut self, draft: Option<Draft>, window: &mut Window, cx: &mut Context<Self>) {
        let text = draft
            .as_ref()
            .map(|draft| draft.content().to_owned())
            .unwrap_or_default();
        let position = draft
            .as_ref()
            .and_then(|d| {
                self.library
                    .read(cx)
                    .setting(&format!("editor.cursor.{}", d.id()))
            })
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(text.len());
        let cursor = text.floor_char_boundary(position);
        self.loading = true;
        self.input.update(cx, |input, cx| {
            input.close_search(cx);
            input.set_value(text, window, cx);
            input.set_selected_range(cursor..cursor, cx);
        });
        self.loading = false;
        self.draft = draft;
        self.remember(self.draft_id(), cx);
        let loaded = self.input.read(cx).value();
        // A different draft must never display the previous draft while parsing.
        let was_previewing = self.split_preview();
        self.preview = None;
        if was_previewing {
            self.open_preview(loaded.clone(), cx);
        }
        self.refresh_summary(&loaded, cx);
        self.saved_text = loaded;
        self.schedule_proof(window, cx);
        self.error = None;
        cx.notify();
    }

    fn writing_layout_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        preserve_position(&self.input, Self::draft_id, self.draft_id(), window, cx);
    }

    fn refresh_summary(&mut self, text: &SharedString, cx: &mut Context<Self>) {
        self.summary_pending = false;
        // Counting the entire document on a middle edit must not delay
        // the write. A new summary cancels delivery of the previous count.
        self.count_task = None;
        if text.len() > LIVE_UPDATE_LIMIT {
            let text = text.clone();
            let count = cx.background_spawn(async move { TextStats::of(&text) });
            self.count_task = Some(cx.spawn(async move |view, cx| {
                let stats = count.await;
                _ = view.update(cx, |this, c| {
                    if this.stats != stats {
                        this.stats = stats;
                        c.notify();
                    }
                });
            }));
        } else {
            self.stats = TextStats::of(text);
        }
        self.prepare_preview = None;
        if self.split_preview() {
            self.open_preview(text.clone(), cx);
        } else if self.role == EditorRole::Main
            && self.preview.is_none()
            && text.len() > LIVE_UPDATE_LIMIT
            && text.len() <= 128 * 1024
        {
            // Parse once during idle time. Bound speculative work and keep
            // the existing on-demand path for very large or changing drafts.
            let source = text.clone();
            self.prepare_preview = Some(cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(750))
                    .await;
                _ = view.update(cx, |this, c| {
                    if this.preview.is_none() && this.input.read(c).text() == source.as_ref() {
                        this.preview = Some(MarkdownPreview::prepare(source, c));
                    }
                });
            }));
        }
    }

    fn open_preview(&mut self, source: SharedString, cx: &mut Context<Self>) {
        self.prepare_preview = None;
        MarkdownPreview::open(&mut self.preview, &self.input, source, cx);
    }

    fn on_input_event(
        &mut self,
        _: &Entity<EditorState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change if !self.loading => {
                self.prepare_preview = None;
                let input = self.input.read(cx);
                if input.text().len() > LIVE_UPDATE_LIMIT {
                    self.summary_pending = true;
                } else {
                    self.refresh_summary(&input.value(), cx);
                }
                if self.draft.is_none() {
                    // Create immediately so the draft shows up in the list as it is typed.
                    self.save(cx);
                } else {
                    self.schedule_save(window, cx);
                }
                self.schedule_proof(window, cx);
                cx.notify();
            }
            InputEvent::Blur => self.save(cx),
            InputEvent::Change | InputEvent::Focus | InputEvent::PressEnter { .. } => {}
        }
    }

    fn schedule_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checkpoint.is_none() {
            self.checkpoint = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                _ = this.update(cx, Self::save);
            }));
        }
        self.save_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            // The editor may have closed meanwhile; then there is nothing to save.
            if let Err(error) = this.update(cx, Self::save) {
                log::debug!("editor closed before saving: {error}");
            }
        });
    }

    pub fn restore(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        // set_value skips Change events. Refresh even when restoring a short note.
        self.summary_pending = true;
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.save(cx);
        self.schedule_proof(window, cx);
    }

    pub fn stats(&self) -> TextStats {
        self.stats
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

impl Focusable for DraftEditor {
    fn focus_handle(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for DraftEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Drafts in the trash are kept for reference; restore one to edit it.
        let readonly = self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.folder() == Folder::Trash);

        let prefs = crate::preferences::Preferences::current(cx);
        let font_family = match prefs.typeface {
            1 => crate::theme::sans(cx),
            2 => "serif".into(),
            _ => cx.theme().mono_font_family.clone(),
        };
        let size = self.modes.scale()
            * match prefs.font {
                1 => 0.875,
                2 => 1.125,
                3 => 1.25,
                _ => 1.0,
            };
        let line_width = if self.focus_mode() {
            columns(prefs.writing_width).map(|chars| {
                let text = cx.text_system();
                let font = text.resolve_font(&gpui_kit::font(font_family.clone()));
                let em = window.rem_size() * size;
                // The editor includes 1.5 rem of padding on either side.
                text.ch_advance(font, em).unwrap_or(em * 0.6) * chars + window.rem_size() * 3.
            })
        } else {
            None
        };
        let compact_split =
            self.split_preview() && window.viewport_size().width < window.rem_size() * 56.;
        let padding = if compact_split {
            gpui_kit::rems(0.5)
        } else {
            gpui_kit::rems(1.5)
        };
        let editor = self
            .proof_menu(Editor::new(&self.input), cx)
            .appearance(false)
            .readonly(readonly)
            .h_full()
            .px(padding)
            .py_4()
            .font_family(font_family)
            .line_height(gpui_kit::relative(match prefs.spacing {
                1 => 1.25,
                2 => 1.75,
                3 => 2.0,
                _ => 1.5,
            }))
            .text_size(gpui_kit::rems(size));
        let source = Self::writing_commands(cx)
            .h_full()
            .flex_1()
            .min_w_0()
            .when_some(line_width, gpui_kit::Styled::max_w)
            .relative()
            .child(editor)
            .when(self.modes.paragraph, |source| {
                source.child(modes::shade(self.input.clone()))
            });
        h_flex()
            .size_full()
            .justify_center()
            .child(source)
            .when_some(
                self.preview.as_ref().filter(|preview| preview.visible),
                |el, preview| {
                    el.child(
                        div()
                            .h_full()
                            .flex_1()
                            .min_w_0()
                            .border_l_1()
                            .border_color(cx.theme().border)
                            .px(padding)
                            .py_4()
                            .child(
                                TextView::new(&preview.state)
                                    .selectable(true)
                                    .scrollable(true),
                            ),
                    )
                },
            )
            .with_animation(
                self.draft_id().map_or_else(
                    || gpui_kit::ElementId::from("new-draft-editor"),
                    |id| gpui_kit::ElementId::Uuid(id.as_uuid()),
                ),
                super::switch_animation(),
                |editor, t| editor.opacity(0.85 + 0.15 * t),
            )
    }
}

fn columns(index: usize) -> Option<f32> {
    match index {
        1 => Some(60.),
        2 => Some(90.),
        3 => None,
        _ => Some(72.),
    }
}
