//! A compact second view of the real scratchpad. Reuse autosave, history and
//! conflict protection without taking ownership of the main editor session.
use super::*;

pub(crate) struct Scratchpad {
    id: DraftId,
    editor: Entity<DraftEditor>,
    _subscriptions: Vec<Subscription>,
}

impl Scratchpad {
    pub fn new(draft: Draft, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = Library::global(cx);
        let id = draft.id();
        let editor = cx.new(|cx| DraftEditor::new(library.clone(), window, cx));
        editor.update(cx, |editor, cx| editor.open_pad(draft, window, cx));
        let focus = editor.focus_handle(cx);
        window.defer(cx, move |w, c| focus.focus(w, c));
        window.set_window_title(tr("Scratchpad"));
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            view.update(cx, |this, cx| this.save(cx)).unwrap_or(true)
        });
        let subscriptions = vec![
            cx.observe_global_in::<crate::i18n::Language>(window, |_, w, c| {
                w.set_window_title(tr("Scratchpad"));
                c.notify();
            }),
            cx.observe_window_appearance(window, |_, w, c| crate::theme::sync_system_appearance(w, c)),
            cx.subscribe_in(&library, window, Self::library_changed),
            cx.subscribe_in(&editor, window, |_, _, event, w, c| {
                if matches!(event, DraftEditorEvent::Conflict(_)) {
                    w.push_notification(Notification::warning(tr("Another edit arrived. Saved your text as a new Inbox draft tagged conflict.")), c);
                }
            }),
        ];
        Self {
            id,
            editor,
            _subscriptions: subscriptions,
        }
    }

    fn library_changed(
        &mut self,
        library: &Entity<Library>,
        event: &LibraryEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            LibraryEvent::Saved(draft) if draft.id() == self.id => {
                if draft.folder() == Folder::Trash {
                    self.close(window, cx);
                } else {
                    self.editor
                        .update(cx, |editor, c| editor.sync_saved(draft, window, c));
                }
            }
            LibraryEvent::Deleted(id) if *id == self.id => self.close(window, cx),
            LibraryEvent::Reloaded => {
                let db = library.read(cx);
                if db.setting("scratchpad.id").and_then(|id| id.parse().ok()) != Some(self.id)
                    || matches!(db.draft(self.id), Ok(Some(draft)) if draft.folder() == Folder::Trash)
                {
                    self.close(window, cx);
                } else {
                    self.editor
                        .update(cx, |editor, c| editor.refresh(window, c));
                }
            }
            LibraryEvent::Deleted(_) | LibraryEvent::Saved(_) => {}
        }
    }

    pub fn save(&self, cx: &mut Context<Self>) -> bool {
        self.editor.update(cx, DraftEditor::finish)
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.save(cx) {
            window.remove_window();
        }
    }

    fn promote(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save(cx) {
            return;
        }
        let editor = self.editor.read(cx);
        if editor.draft_id() != Some(self.id) {
            return;
        }
        let text = editor.action_text(cx);
        if text.trim().is_empty() || text.trim() == "# Scratchpad" {
            window.push_notification(
                Notification::warning(tr("Write something before sending to Inbox.")),
                cx,
            );
            return;
        }
        match Library::global(cx).update(cx, |lib, c| lib.promote_scratchpad(self.id, c)) {
            Ok(()) => window.remove_window(),
            Err(error) => report(
                window,
                cx,
                tr("Couldn’t send the scratchpad to Inbox. Your text is kept here."),
                &error,
            ),
        }
    }
}

impl Render for Scratchpad {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let error = editor.error().map(ToOwned::to_owned);
        v_flex()
            .key_context("Scratchpad")
            .on_action(crate::guide::open)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &commands::CloseWindow, w, c| this.close(w, c)))
            .on_action(cx.listener(|this, _: &commands::FocusList, w, c| this.close(w, c)))
            .on_action(cx.listener(|this, _: &commands::SaveDraft, _, c| {
                this.save(c);
            }))
            .on_action(cx.listener(|this, _: &commands::SaveCapture, w, c| this.promote(w, c)))
            .child(div().flex_1().min_h_0().child(self.editor.clone()))
            .child(
                h_flex()
                    .px_4()
                    .pb_2()
                    .gap_2()
                    .text_sm()
                    .child(
                        LiveRegion::new(
                            "scratchpad-status",
                            error.clone().unwrap_or_else(|| tr("Scratchpad").to_owned()),
                        )
                        .flex_1()
                        .text_color(if error.is_some() {
                            cx.theme().danger
                        } else {
                            cx.theme().muted_foreground
                        }),
                    )
                    .when(editor.draft_id() == Some(self.id), |bar| {
                        bar.children(
                            crate::guide::binding(&commands::SaveCapture, "Scratchpad", window)
                                .map(|k| crate::guide::cap(k, cx)),
                        )
                        .child(
                            Button::new("promote-pad")
                                .small()
                                .ghost()
                                .label(tr("Send to Inbox"))
                                .accessibility_label(crate::guide::label(
                                    tr("Send to Inbox"),
                                    &commands::SaveCapture,
                                    "Scratchpad",
                                    window,
                                ))
                                .tooltip(if cfg!(target_os = "macos") {
                                    tr("⌘↵ to save")
                                } else {
                                    tr("Ctrl+Enter to save")
                                })
                                .on_click(|_, w, c| {
                                    w.dispatch_action(commands::SaveCapture.boxed_clone(), c);
                                }),
                        )
                    })
                    .children(
                        crate::guide::binding(&commands::CloseWindow, "Scratchpad", window)
                            .map(|k| crate::guide::cap(k, cx)),
                    )
                    .child(
                        Button::new("close-pad")
                            .accessibility_label(crate::guide::label(
                                tr("Close Window"),
                                &commands::CloseWindow,
                                "Scratchpad",
                                window,
                            ))
                            .ghost()
                            .small()
                            .icon(ComponentIconName::Close)
                            .tooltip(tr("Close and keep the text for later"))
                            .on_click(|_, w, c| {
                                w.dispatch_action(commands::CloseWindow.boxed_clone(), c);
                            }),
                    ),
            )
    }
}
