//! Single-key commands are scoped to a dedicated focus target. Clicking
//! back into the editor or search field immediately restores normal typing.
use gpui_kit::KeyDownEvent;

use super::*;
use crate::i18n::tr;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct LastMove {
    id: DraftId,
    from: Folder,
    to: Folder,
}

impl DraftsWindow {
    pub(super) fn offer_undo(
        &mut self,
        moved: &Draft,
        from: Folder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = match moved.folder() {
            Folder::Inbox => tr("Moved to Inbox"),
            Folder::Archive => tr("Archived"),
            Folder::Trash => tr("Moved to Trash"),
        };
        let movement = LastMove {
            id: moved.id(),
            from,
            to: moved.folder(),
        };
        self.last_move = Some(movement);
        let owner = cx.weak_entity();
        window.push_notification(
            Notification::new()
                .id::<LastMove>()
                .message(message)
                .action(move |_, _, _| {
                    let owner = owner.clone();
                    Button::new("undo-move")
                        .label(tr("Undo"))
                        .small()
                        .tooltip_with_action(
                            tr("Undo last move"),
                            &commands::UndoMove,
                            Some(DRAFTS_CONTEXT),
                        )
                        .on_click(move |_, window, cx| {
                            _ = owner.update(cx, |this, cx| {
                                if this.last_move == Some(movement) {
                                    this.undo_move(window, cx);
                                }
                            });
                        })
                })
                .autohide(true),
            cx,
        );
    }

    pub(super) fn undo_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(last) = self.last_move else { return };
        if !self.save_pending(cx) {
            return;
        }
        let result = self.library.update(cx, |library, cx| {
            library.undo_move(last.id, last.to, last.from, cx)
        });
        match result {
            Err(error) => {
                report(window, cx, tr("Couldn’t undo the move."), &error);
                return;
            }
            Ok(None) => window.push_notification(
                Notification::warning(tr("This draft was moved again or deleted.")),
                cx,
            ),
            Ok(Some(draft)) => {
                // The Saved event is delivered only after this update.
                self.apply_saved(&draft, window, cx);
                if self.list.read(cx).delegate().position_of(last.id).is_some() {
                    self.open(draft, window, cx);
                } else if self.editor.read(cx).draft_id() == Some(last.id) {
                    self.open_first(window, cx);
                }
            }
        }
        self.last_move = None;
        window.remove_notification::<LastMove>(cx);
    }

    pub(super) fn process_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.processing.is_focused(window) {
            self.focus_editor(window, cx);
            return;
        }
        if !self.save_pending(cx) {
            return;
        }
        self.show_scope(Scope::Inbox, window, cx);
        let selected = self.editor.read(cx).draft_id();
        if selected
            .and_then(|id| self.list.read(cx).delegate().position_of(id))
            .is_none()
        {
            self.open_first(window, cx);
        }
        self.library_focused = false;
        self.processing.focus(window, cx);
        cx.notify();
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.list.read(cx).delegate();
        let index = self
            .editor
            .read(cx)
            .draft_id()
            .and_then(|id| list.position_of(id));
        let row = match index {
            None => 0,
            Some(ix) if forward => ix.row + 1,
            Some(ix) => ix.row.saturating_sub(1),
        };
        if let Some(draft) = list.draft_at(IndexPath::new(row)).cloned() {
            self.open(draft, window, cx);
        }
    }

    fn process_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if !self.processing.is_focused(window)
            || key.modifiers != gpui_kit::Modifiers::default()
            || self.scope() != Scope::Inbox
        {
            return;
        }
        match key.key.as_str() {
            "enter" | "escape" => self.focus_editor(window, cx),
            "j" | "down" => self.step(true, window, cx),
            "k" | "up" => self.step(false, window, cx),
            "a" if !event.is_held => self.move_current(Folder::Archive, window, cx),
            "t" if !event.is_held => self.move_current(Folder::Trash, window, cx),
            "f" if !event.is_held => self.toggle_flag(window, cx),
            "z" if !event.is_held => self.undo_move(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn processing_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.list.read(cx).delegate().len();
        h_flex()
            .track_focus(&self.processing)
            .on_key_down(cx.listener(Self::process_key))
            .flex_none()
            .flex_wrap()
            .gap_x_3()
            .px_3()
            .py_2()
            .text_xs()
            .bg(cx.theme().accent)
            .text_color(cx.theme().accent_foreground)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Process Inbox · {count}")),
            )
            .when(count > 0, |row| {
                row.children([
                    tr("J/K Navigate"),
                    tr("A Archive"),
                    tr("T Trash"),
                    tr("F Flag"),
                    tr("Enter Edit"),
                ])
            })
            .when(self.last_move.is_some(), |row| row.child(tr("Z Undo")))
            .child(tr("Esc Exit"))
    }
}
