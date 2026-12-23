//! The quick capture window: type, save to the inbox, get back to work.

pub(crate) mod assist;
pub(crate) mod drop_files;
mod smart;

use std::borrow::Cow;
use std::time::Duration;

use gpui_kit::Action as _;
use gpui_kit::AppContext as _;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::FocusHandle;
use gpui_kit::Focusable;
use gpui_kit::FontWeight;
use gpui_kit::InteractiveElement as _;
use gpui_kit::IntoElement;
use gpui_kit::ParentElement as _;
use gpui_kit::Render;
use gpui_kit::ScrollHandle;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::Styled as _;
use gpui_kit::Subscription;
use gpui_kit::Task;
use gpui_kit::Window;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::Enter;
use gpui_kit::component::input::IndentInline;
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::input::InputState;
use gpui_kit::component::input::MoveDown;
use gpui_kit::component::input::MoveUp;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::input::TextareaState;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::v_flex;
use gpui_kit::div;
use gpui_kit::prelude::FluentBuilder as _;

use crate::commands;
use crate::commands::CAPTURE_CONTEXT;
use crate::dialogs::Dialogs as _;
use crate::i18n::tr;
use crate::library::Library;

/// How long typing must pause before unsaved text is stashed.
const STASH_DELAY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy)]
enum CaptureTarget {
    Inbox,
    SystemTags,
    Today,
    Draft(dashtext_core::DraftId, bool),
}

/// A small window for getting text into the inbox quickly.
///
/// Unsaved text survives closing the window and restarting the app, so a
/// capture is only ever lost by clearing it deliberately.
pub struct CaptureWindow {
    library: Entity<Library>,
    input: Entity<TextareaState>,
    tags: Entity<InputState>,
    lookup: Task<()>,
    system_tags: Option<crate::heddly::Choices>,
    recent_tags: Option<Vec<String>>,
    selected_tag: usize,
    tag_scroll: ScrollHandle,
    flagged: bool,
    stash_task: Task<()>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl CaptureWindow {
    fn tag_hint(window: &Window) -> String {
        let label = tr("Tags");
        crate::guide::binding(&commands::EditTags, CAPTURE_CONTEXT, window)
            .map_or_else(|| label.to_owned(), |key| format!("{label} · {key}"))
    }

    fn language_changed(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.input.update(c, |input, c| {
            input.set_placeholder(tr("Capture a thought…"), w, c);
        });
        self.tags
            .update(c, |input, c| input.set_placeholder(Self::tag_hint(w), w, c));
        c.notify();
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = Library::global(cx);
        let (stashed, saved_tags, flagged) =
            library.read(cx).capture_state().unwrap_or_else(|error| {
                log::warn!("could not restore unsaved capture text: {error:#}");
                Default::default()
            });
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx)
                .soft_wrap(true)
                .placeholder(tr("Capture a thought…"));
            if !stashed.is_empty() {
                let end = stashed.len();
                input.set_value(stashed, window, cx);
                input.set_selected_range(end..end, cx);
            }
            input
        });
        let tags = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(saved_tags)
                .placeholder(Self::tag_hint(window))
        });
        let subscriptions = vec![
            cx.observe_global_in::<crate::i18n::Language>(window, Self::language_changed),
            cx.subscribe_in(&tags, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::Focus | InputEvent::Change => {
                        this.prepare_tags(cx);
                        if crate::preferences::Preferences::current(cx).tag_source == 1 {
                            this.load_heddly(cx);
                        }
                        if matches!(event, InputEvent::Change) {
                            this.selected_tag = 0;
                            this.tag_scroll.scroll_to_item(0);
                            this.schedule_stash(window, cx);
                        }
                    }
                    InputEvent::Blur => {
                        // Wayland can briefly blur between arrow and confirmation keys.
                        // Keep the selection until the tag text actually changes.
                        this.lookup = Task::ready(());
                        this.recent_tags = None;
                        this.system_tags = None;
                    }
                    InputEvent::PressEnter {
                        secondary: false,
                        shift: false,
                    } => {
                        let (suggestions, selected) = this.tag_suggestions(cx);
                        if let Some(tag) = suggestions.get(selected) {
                            crate::tag_completion::complete(&this.tags, tag, window, cx);
                        }
                    }
                    InputEvent::PressEnter { .. } => return,
                }
                cx.notify();
            }),
            cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule_stash(window, cx);
                    cx.notify();
                }
            }),
            #[cfg(target_os = "macos")]
            cx.observe_window_activation(window, |this, w, c| {
                crate::menus::panel::activation(w, this.flagged, c);
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                crate::theme::sync_system_appearance(window, cx);
            }),
            cx.on_app_quit(|this, cx| {
                this.stash(cx);
                async {}
            }),
        ];
        #[cfg(target_os = "macos")]
        crate::menus::panel::activation(window, flagged, cx);
        input.update(cx, |input, cx| input.focus(window, cx));

        // Closing from the compositor (rather than Esc or the title bar)
        // must keep the text too.
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |this, cx| this.can_close(window, cx))
                .unwrap_or(true)
        });

        Self {
            library,
            input,
            tags,
            lookup: Task::ready(()),
            system_tags: None,
            recent_tags: None,
            selected_tag: 0,
            tag_scroll: ScrollHandle::new(),
            flagged,
            stash_task: Task::ready(()),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Focuses the text, for when the window is shown again.
    pub fn focus_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// An external command must not silently change a capture in progress.
    pub(crate) fn review(
        &self,
        text: String,
        ai: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.input.read(cx).value().is_empty()
            && self.tags.read(cx).value().is_empty()
            && !self.flagged
            && !window.has_active_dialog(cx)
        {
            self.receive_text(&text, ai, window, cx);
            return;
        }

        let owner = cx.weak_entity();
        let preview = text
            .trim()
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(60)
            .collect::<String>();
        let text = std::rc::Rc::new(text);
        window.show_alert(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let text = std::rc::Rc::clone(&text);
            dialog
                .title(tr("Append to unfinished capture?"))
                .description(preview.clone())
                .ok_text(format!("{}  ↵", tr("Append")))
                .cancel_text(format!("{}  Esc", tr("Cancel")))
                .show_cancel(true)
                .on_ok(move |_, w, c| {
                    // Let the confirmation close before restoring focus. Another
                    // modal, such as AI review, may still be underneath.
                    let owner = owner.clone();
                    let text = std::rc::Rc::clone(&text);
                    w.defer(c, move |w, c| {
                        _ = owner.update(c, |this, c| this.receive_text(&text, ai, w, c));
                    });
                    true
                })
        });
    }

    fn receive_text(&self, text: &str, ai: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.append_text(text, ai, window, cx);
        if ai && !window.has_active_dialog(cx) {
            let mut source = assist::CaptureSource::new(self, cx);
            // Input components can normalize pasted text. Never expand an
            // empty or mismatched selection to the entire unfinished capture.
            if source.text.get(source.selection.clone()) == Some(text) {
                source.return_after_copy = true;
                crate::drafts::assist_capture(source, window, cx);
            } else {
                window.push_notification(Notification::info(tr("Capture changed. Try again.")), cx);
            }
        }
    }

    fn prepare_tags(&mut self, cx: &gpui_kit::App) {
        if self.recent_tags.is_none() {
            self.recent_tags = Some(self.library.read(cx).tags().unwrap_or_default());
        }
    }

    fn load_heddly(&mut self, cx: &mut Context<Self>) {
        if self.system_tags.as_ref().is_some_and(|s| s.legacy) {
            return;
        }
        let query = crate::tag_completion::query(&self.tags, cx);
        let query = query.trim_start_matches('#').to_owned();
        self.system_tags = None;
        self.lookup = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::heddly::DELAY).await;
            let Ok(choices) = cx
                .background_spawn(async move { crate::tag_completion::local_choices(&query) })
                .await
            else {
                return;
            };
            _ = this.update(cx, |this, cx| {
                this.system_tags = Some(choices);
                cx.notify();
            });
        });
    }

    fn tag_suggestions(&self, cx: &gpui_kit::App) -> (Vec<&String>, usize) {
        let Some(recent) = self.recent_tags.as_deref() else {
            return (vec![], 0);
        };
        let suggestions =
            crate::tag_completion::suggestions(&self.tags, recent, self.system_tags.as_ref(), cx);
        // Moving the caret to a different token can shorten the list without a change event.
        let selected = if self.selected_tag < suggestions.len() {
            self.selected_tag
        } else {
            0
        };
        (suggestions, selected)
    }

    fn move_tag_selection(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (suggestions, current) = self.tag_suggestions(cx);
        let count = suggestions.len();
        if count == 0 {
            return;
        }
        cx.stop_propagation();
        let next = (current + if forward { 1 } else { count - 1 }) % count;
        if self.selected_tag != next {
            self.selected_tag = next;
            self.tag_scroll.scroll_to_item(next);
            cx.notify();
        }
    }

    fn text(&self, cx: &gpui_kit::App) -> String {
        self.input.read(cx).text().to_string()
    }

    fn choose_target(&self, prepend: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.text(cx).trim().is_empty() {
            return;
        }
        let Ok((notes, pins)) = crate::picker::recent(self.library.read(cx)) else {
            window.push_notification(Notification::error(tr("Couldn’t load drafts.")), cx);
            return;
        };
        let entries = notes
            .iter()
            .map(|d| crate::picker::Entry::new(d, if pins.contains(&d.id()) { "★  " } else { "" }))
            .collect();
        let owner = cx.weak_entity();
        crate::picker::choose(
            if prepend {
                tr("Prepend to…")
            } else {
                tr("Append to…")
            },
            entries,
            window,
            cx,
            move |id, w, c| {
                _ = owner.update(c, |this, c| {
                    this.save(CaptureTarget::Draft(id, prepend), w, c);
                });
            },
        );
    }

    fn save(&mut self, target: CaptureTarget, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx);
        if text.trim().is_empty() {
            return;
        }
        let flagged = self.flagged;
        let tags = self.tags.read(cx).value();
        let result = self.library.update(cx, |library, cx| match target {
            CaptureTarget::Draft(id, prepend) => library
                .extend_capture((id, prepend), &text, &tags, flagged, cx)
                .map(|()| None),
            CaptureTarget::Today => library
                .append_daily_capture(&text, &tags, flagged, cx)
                .map(|()| None),
            CaptureTarget::Inbox | CaptureTarget::SystemTags => {
                library.commit_capture(&text, &tags, flagged, cx).map(Some)
            }
        });
        match result {
            Ok(saved) => {
                crate::widget::saved(match target {
                    CaptureTarget::Today => "daily",
                    CaptureTarget::Inbox | CaptureTarget::SystemTags => "inbox",
                    CaptureTarget::Draft(..) => "draft",
                });
                self.flagged = false;
                self.tags
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.stash_task = Task::ready(());
                if let (CaptureTarget::SystemTags, Some(id)) = (target, saved) {
                    crate::drafts::system_tags::after_capture(id, tags.to_string(), window, cx);
                } else {
                    window.remove_window();
                }
            }
            Err(error) => {
                log::error!("could not save capture: {error:#}");
                window.push_notification(
                    Notification::error(tr("Couldn’t save capture. Your text is kept here.")),
                    cx,
                );
            }
        }
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_close(window, cx) {
            window.remove_window();
        }
    }

    pub fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.stash(cx) {
            return true;
        }
        window.push_notification(
            Notification::error(tr(
                "Couldn’t keep this capture. Copy the text or try again.",
            )),
            cx,
        );
        false
    }

    fn tag_hints(&self, matches: usize, window: &Window, cx: &gpui_kit::App) -> impl IntoElement {
        let key = |action: &dyn gpui_kit::Action| crate::guide::binding(action, "Input", window);
        let mut row = h_flex().flex_none().flex_wrap().px_3().py_1().gap_2();
        if matches > 1
            && let (Some(up), Some(down)) = (key(&MoveUp), key(&MoveDown))
        {
            row = row.child(crate::guide::hint(tr("Choose"), format!("{up} {down}"), cx));
        }
        if matches > 0 {
            let enter = key(&Enter {
                secondary: false,
                shift: false,
            });
            let tab = (!crate::tag_completion::query(&self.tags, cx).is_empty())
                .then(|| key(&IndentInline))
                .flatten();
            let keys = enter.into_iter().chain(tab).collect::<Vec<_>>().join(" / ");
            if !keys.is_empty() {
                row = row.child(crate::guide::hint(tr("Add tag"), keys, cx));
            }
        }
        row.children(crate::guide::action(
            tr("Back to text"),
            &commands::EditTags,
            CAPTURE_CONTEXT,
            window,
            cx,
        ))
    }

    fn save_hints(window: &Window, cx: &gpui_kit::App) -> impl IntoElement {
        h_flex()
            .flex_none()
            .flex_wrap()
            .px_3()
            .py_1()
            .gap_2()
            .children(crate::guide::action(
                tr("Append"),
                &commands::AppendCapture,
                CAPTURE_CONTEXT,
                window,
                cx,
            ))
            .children(crate::guide::action(
                tr("Prepend"),
                &commands::PrependCapture,
                CAPTURE_CONTEXT,
                window,
                cx,
            ))
            .children(crate::guide::action(
                tr("Today’s Note"),
                &commands::CaptureToday,
                CAPTURE_CONTEXT,
                window,
                cx,
            ))
            .when(
                crate::preferences::Preferences::current(cx).tag_source == 1,
                |row| {
                    row.children(crate::guide::action(
                        "Heddly",
                        &commands::CaptureWithTags,
                        CAPTURE_CONTEXT,
                        window,
                        cx,
                    ))
                },
            )
    }

    fn shortcut_button(compact: bool, window: &Window, cx: &gpui_kit::App) -> Button {
        let name = tr("Keyboard shortcuts");
        let action = &commands::KeyboardShortcuts;
        let button = Button::new("capture-shortcuts")
            .ghost()
            .small()
            .px_1()
            .accessibility_label(crate::guide::label(name, action, CAPTURE_CONTEXT, window))
            .tooltip_with_action(name, action, Some(CAPTURE_CONTEXT))
            .on_click(|_, w, c| w.dispatch_action(commands::KeyboardShortcuts.boxed_clone(), c));
        match crate::guide::binding(action, CAPTURE_CONTEXT, window) {
            Some(key) if compact => button.child(crate::guide::cap(key, cx)),
            Some(key) => button.child(crate::guide::hint(name, key, cx)),
            None => button.label(name),
        }
    }

    fn send_button(window: &Window) -> Button {
        Button::new("capture-send")
            .ghost()
            .small()
            .icon(IconName::Share)
            .accessibility_label(crate::guide::label(
                tr("Send To…"),
                &commands::SendTo,
                CAPTURE_CONTEXT,
                window,
            ))
            .tooltip_with_action(tr("Send To…"), &commands::SendTo, Some(CAPTURE_CONTEXT))
            .on_click(|_, w, c| w.dispatch_action(commands::SendTo.boxed_clone(), c))
    }

    fn send_to(&mut self, _: &commands::SendTo, w: &mut Window, c: &mut Context<Self>) {
        crate::drafts::send::source(
            &self.text(c),
            self.input.read(c).selected_range(),
            None,
            tr("Quick Capture"),
            w,
            c,
        );
    }

    fn header(&self, text: &str, window: &Window, cx: &gpui_kit::App) -> impl IntoElement {
        let theme = cx.theme();
        let width = window.viewport_size().width;
        let narrow = width < window.rem_size() * 29.;
        let suggestion = self.suggestion_button(text, narrow, cx);
        let show_ai = !text.is_empty() && !self.tags.focus_handle(cx).is_focused(window);
        let full_width = if suggestion.is_some() && show_ai {
            42.
        } else {
            32.
        };
        let compact = width < window.rem_size() * full_width;
        h_flex()
            .h_10()
            .flex_none()
            .px_3()
            .gap_2()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.border)
            .child(Icon::new(IconName::Zap).small().text_color(theme.primary))
            .child(
                h_flex()
                    .id("capture-drag-area")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .window_control_area(gpui_kit::WindowControlArea::Drag)
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
                        window.start_window_move();
                    })
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("Quick Capture")),
                    ),
            )
            .child(Self::send_button(window))
            .children(suggestion)
            .when(show_ai, |header| {
                header.child(
                    Button::new("capture-assist")
                        .accessibility_label(crate::guide::label(
                            tr("Edit with AI…"),
                            &commands::AssistText,
                            CAPTURE_CONTEXT,
                            window,
                        ))
                        .ghost()
                        .small()
                        .label(if narrow {
                            tr("AI").to_owned()
                        } else {
                            crate::guide::label(
                                tr("AI"),
                                &commands::AssistText,
                                CAPTURE_CONTEXT,
                                window,
                            )
                        })
                        .tooltip_with_action(
                            tr("Edit with AI…"),
                            &commands::AssistText,
                            Some(CAPTURE_CONTEXT),
                        )
                        .on_click(|_, w, c| {
                            w.dispatch_action(commands::AssistText.boxed_clone(), c);
                        }),
                )
            })
            .child(Self::shortcut_button(compact, window, cx))
            .children(
                crate::guide::binding(&commands::DismissCapture, CAPTURE_CONTEXT, window)
                    .filter(|_| !narrow)
                    .map(|k| crate::guide::cap(k, cx)),
            )
            .child(
                Button::new("capture-cancel")
                    .accessibility_label(crate::guide::label(
                        tr("Close and keep the text for later"),
                        &commands::DismissCapture,
                        CAPTURE_CONTEXT,
                        window,
                    ))
                    .ghost()
                    .small()
                    .icon(gpui_kit::component::IconName::Close)
                    .tooltip_with_action(
                        tr("Close and keep the text for later"),
                        &commands::DismissCapture,
                        Some(CAPTURE_CONTEXT),
                    )
                    .on_click(|_, w, c| {
                        w.dispatch_action(commands::DismissCapture.boxed_clone(), c);
                    }),
            )
    }

    fn target_buttons(empty: bool, window: &Window, cx: &gpui_kit::App) -> impl IntoElement {
        h_flex()
            .gap_1()
            .child(
                Button::new("capture-daily")
                    .accessibility_label(crate::guide::label(
                        tr("Append to Today’s Note"),
                        &commands::CaptureToday,
                        CAPTURE_CONTEXT,
                        window,
                    ))
                    .ghost()
                    .small()
                    .icon(IconName::CalendarDays)
                    .disabled(empty)
                    .tooltip_with_action(
                        tr("Append to Today’s Note"),
                        &commands::CaptureToday,
                        Some(CAPTURE_CONTEXT),
                    )
                    .on_click(|_, w, c| w.dispatch_action(commands::CaptureToday.boxed_clone(), c)),
            )
            .child(
                Button::new("capture-append")
                    .accessibility_label(crate::guide::label(
                        tr("Append to draft"),
                        &commands::AppendCapture,
                        CAPTURE_CONTEXT,
                        window,
                    ))
                    .ghost()
                    .small()
                    .icon(IconName::ArrowDownToLine)
                    .disabled(empty)
                    .tooltip_with_action(
                        tr("Append to draft"),
                        &commands::AppendCapture,
                        Some(CAPTURE_CONTEXT),
                    )
                    .on_click(|_, w, c| {
                        w.dispatch_action(commands::AppendCapture.boxed_clone(), c);
                    }),
            )
            .child(
                Button::new("capture-prepend")
                    .accessibility_label(crate::guide::label(
                        tr("Prepend to draft"),
                        &commands::PrependCapture,
                        CAPTURE_CONTEXT,
                        window,
                    ))
                    .ghost()
                    .small()
                    .icon(IconName::ArrowUpToLine)
                    .disabled(empty)
                    .tooltip_with_action(
                        tr("Prepend to draft"),
                        &commands::PrependCapture,
                        Some(CAPTURE_CONTEXT),
                    )
                    .on_click(|_, w, c| {
                        w.dispatch_action(commands::PrependCapture.boxed_clone(), c);
                    }),
            )
            .when(
                crate::preferences::Preferences::current(cx).tag_source == 1,
                |row| {
                    row.child(
                        Button::new("capture-heddly")
                            .accessibility_label(crate::guide::label(
                                tr("Save to Inbox and edit Heddly"),
                                &commands::CaptureWithTags,
                                CAPTURE_CONTEXT,
                                window,
                            ))
                            .ghost()
                            .small()
                            .icon(IconName::Tags)
                            .disabled(empty)
                            .tooltip_with_action(
                                tr("Save to Inbox and edit Heddly"),
                                &commands::CaptureWithTags,
                                Some(CAPTURE_CONTEXT),
                            )
                            .on_click(|_, w, c| {
                                w.dispatch_action(commands::CaptureWithTags.boxed_clone(), c);
                            }),
                    )
                },
            )
    }

    fn save_button(empty: bool, window: &Window) -> Button {
        let label = if window.viewport_size().width < window.rem_size() * 32. {
            tr("Save")
        } else {
            tr("Save to Inbox")
        };
        Button::new("capture-save")
            .primary()
            .small()
            .label(if empty {
                label.to_owned()
            } else {
                crate::guide::label(label, &commands::SaveCapture, CAPTURE_CONTEXT, window)
            })
            .disabled(empty)
            .tooltip_with_action(
                tr("Save to Inbox"),
                &commands::SaveCapture,
                Some(CAPTURE_CONTEXT),
            )
            .on_click(|_, window, cx| {
                window.dispatch_action(commands::SaveCapture.boxed_clone(), cx);
            })
    }

    fn footer(&self, empty: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let flagged = self.flagged;
        let flag_label = if flagged { tr("Unflag") } else { tr("Flag") };
        h_flex()
            .flex_none()
            .flex_wrap()
            .px_3()
            .py_2()
            .gap_2()
            .bg(cx.theme().status_bar)
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("capture-flag")
                    .accessibility_label(crate::guide::label(
                        flag_label,
                        &commands::ToggleFlag,
                        CAPTURE_CONTEXT,
                        window,
                    ))
                    .ghost()
                    .small()
                    .icon(IconName::Flag)
                    .selected(flagged)
                    .toggled(flagged)
                    .tooltip_with_action(flag_label, &commands::ToggleFlag, Some(CAPTURE_CONTEXT))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_flag(window, cx);
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(gpui_kit::rems(7.))
                    .capture_action(cx.listener(|this, _: &IndentInline, w, c| {
                        let (names, index) = this.tag_suggestions(c);
                        if let Some(name) = names.get(index)
                            && !crate::tag_completion::query(&this.tags, c).is_empty()
                        {
                            c.stop_propagation();
                            crate::tag_completion::complete(&this.tags, name, w, c);
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                        this.move_tag_selection(false, cx);
                    }))
                    .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                        this.move_tag_selection(true, cx);
                    }))
                    .child(
                        Input::new(&self.tags)
                            .small()
                            .aria_label(Self::tag_hint(window)),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .when(
                        window.viewport_size().width < window.rem_size() * 29.,
                        |bar| bar.w_full().justify_between(),
                    )
                    .child(Self::target_buttons(empty, window, cx))
                    .child(Self::save_button(empty, window)),
            )
    }

    fn toggle_flag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flagged = !self.flagged;
        #[cfg(target_os = "macos")]
        crate::menus::panel::activation(window, self.flagged, cx);
        self.schedule_stash(window, cx);
        cx.notify();
    }

    fn schedule_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stash_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(STASH_DELAY).await;
            if let Err(error) = this.update(cx, Self::stash) {
                log::debug!("capture window closed before stashing: {error}");
            }
        });
    }

    fn stash(&mut self, cx: &mut Context<Self>) -> bool {
        self.stash_task = Task::ready(());
        let text = self.text(cx);
        let tags = self.tags.read(cx).value();
        if let Err(error) = self
            .library
            .read(cx)
            .stash_capture(&text, &tags, self.flagged)
        {
            log::warn!("could not stash capture: {error:#}");
            return false;
        }
        true
    }
}

impl Focusable for CaptureWindow {
    fn focus_handle(&self, cx: &gpui_kit::App) -> FocusHandle {
        // Restoring focus to the panel alone would swallow the first keystrokes.
        self.input.focus_handle(cx)
    }
}

impl Render for CaptureWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Borrow short captures directly and flatten a multi-chunk buffer only once.
        let text: Cow<'_, str> = self.input.read(cx).text().into();
        let text = text.trim();
        let empty = text.is_empty();
        let header = self.header(text, window, cx);
        let (suggestions, selected) = self.tag_suggestions(cx);
        let matches = suggestions.len();
        let tags =
            crate::tag_completion::suggestion_buttons(&self.tags, suggestions, Some(selected));

        v_flex()
            .key_context(CAPTURE_CONTEXT)
            .on_action(crate::guide::open)
            .on_action(cx.listener(Self::send_to))
            .on_action(cx.listener(|this, _: &commands::AssistText, w, c| {
                this.assist(w, c);
            }))
            .on_drop(drop_files::receive)
            .on_action(
                cx.listener(|this, _: &commands::CaptureSuggestion, window, cx| {
                    this.apply_suggestion(window, cx);
                }),
            )
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &commands::CaptureWithTags, w, c| {
                this.save(CaptureTarget::SystemTags, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::CaptureToday, w, c| {
                this.save(CaptureTarget::Today, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::AppendCapture, w, c| {
                this.choose_target(false, w, c);
            }))
            .on_action(cx.listener(|this, _: &commands::PrependCapture, w, c| {
                this.choose_target(true, w, c);
            }))
            .size_full()
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &commands::SaveCapture, window, cx| {
                this.save(CaptureTarget::Inbox, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &commands::DismissCapture, window, cx| {
                    this.dismiss(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &commands::CloseWindow, window, cx| {
                this.dismiss(window, cx);
            }))
            .on_action(cx.listener(|this, _: &commands::EditTags, window, cx| {
                if this.tags.focus_handle(cx).is_focused(window) {
                    this.focus_input(window, cx);
                } else {
                    // Arrow keys can arrive before the field emits its first focus event.
                    this.prepare_tags(cx);
                    this.tags.update(cx, |input, cx| input.focus(window, cx));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &commands::ToggleFlag, window, cx| {
                this.toggle_flag(window, cx);
            }))
            .child(header)
            .child(
                div().flex_1().min_h_0().child(
                    Textarea::new(&self.input)
                        .aria_label(tr("Quick Capture"))
                        .font_family(cx.theme().mono_font_family.clone())
                        .appearance(false)
                        .h_full()
                        .px_4()
                        .py_3()
                        .text_base(),
                ),
            )
            .when(!tags.is_empty(), |pane| {
                pane.child(
                    h_flex()
                        .id("capture-tag-suggestions")
                        .flex_none()
                        .px_3()
                        .gap_1()
                        .overflow_x_scroll()
                        .track_scroll(&self.tag_scroll)
                        .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
                            window.prevent_default();
                        })
                        .children(tags.into_iter().map(gpui_kit::Styled::flex_none)),
                )
            })
            // Wrapped hints can displace the entire editor in a short tile.
            // The same bindings remain available via F1 and button tooltips.
            .when(
                window.viewport_size().height >= window.rem_size() * 18.,
                |pane| {
                    if self.tags.focus_handle(cx).is_focused(window) {
                        pane.child(self.tag_hints(matches, window, cx))
                    } else {
                        pane.when(!empty, |pane| pane.child(Self::save_hints(window, cx)))
                    }
                },
            )
            .child(self.footer(empty, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use dashtext_core::Scope;
    use gpui_kit::AppContext as _;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::CaptureWindow;
    use crate::test_support;

    fn open_capture(
        cx: &mut TestAppContext,
    ) -> (
        gpui_kit::WindowHandle<gpui_kit::base::Root>,
        gpui_kit::Entity<CaptureWindow>,
    ) {
        test_support::open(cx, |window, cx| cx.new(|cx| CaptureWindow::new(window, cx)))
    }

    #[gpui_kit::test]
    fn send_to_copies_only_the_capture_selection_without_filing(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        let (window, view) = open_capture(cx);
        for key in [
            "",
            "shift-left",
            "secondary-shift-d",
            "escape",
            "secondary-shift-d",
            "1",
        ] {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                if key.is_empty() {
                    w.input("private β", c);
                } else {
                    w.press(key, c);
                }
            })
            .expect("send");
        }
        cx.run_until_parked();
        assert_eq!(
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
                .as_deref(),
            Some("β")
        );
        assert_eq!(cx.update(|c| view.read(c).text(c)), "private β");
        assert!(test_support::contents(cx, dashtext_core::Scope::Inbox).is_empty());
    }

    #[gpui_kit::test]
    fn paste_and_tag_require_separate_explicit_actions(cx: &mut TestAppContext) {
        use gpui_kit::Action as _;

        let _library = test_support::init(cx, &[]);
        let url = "https://example.org/note";
        cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(url.into())));
        let (window, view) = open_capture(cx);
        for (expected_text, expected_tag) in [("", ""), (url, ""), (url, "link")] {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| {
                assert_eq!(view.read(cx).input.read(cx).value().as_ref(), expected_text);
                assert_eq!(view.read(cx).tags.read(cx).value().as_ref(), expected_tag);
                if expected_tag.is_empty() {
                    window.dispatch_action(crate::commands::CaptureSuggestion.boxed_clone(), cx);
                }
            })
            .expect("apply suggestion");
        }
    }

    #[gpui_kit::test]
    fn narrow_capture_reveals_the_selected_tag_and_restores_typing(cx: &mut TestAppContext) {
        use gpui_kit::px;
        use gpui_kit::size;

        let _library = test_support::init(cx, &[]);
        let names =
            "work/appointments, work/bookkeeping, work/catalogue, work/delivery, work/expenses";
        cx.update(|cx| {
            crate::library::Library::global(cx).update(cx, |library, cx| {
                library
                    .create_tagged("Tags", false, names, cx)
                    .expect("tags");
            });
        });
        let (window, view) = open_capture(cx);
        cx.simulate_window_resize(window.into(), size(px(360.), px(320.)));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            w.input("Start", c);
            w.press("secondary-shift-t", c);
        })
        .expect("focus tags");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| w.press("up", c))
            .expect("wrap to last");
        cx.run_until_parked();
        cx.update(|c| {
            let capture = view.read(c);
            assert_eq!(capture.selected_tag, 4);
            let scroll = &capture.tag_scroll;
            let item = scroll.bounds_for_item(4).expect("last tag");
            assert!(scroll.offset().x < px(0.));
            assert!(item.right() + scroll.offset().x <= scroll.bounds().right());
        });
        // Refocusing the same prefix must not silently select the first tag.
        for _ in 0..2 {
            cx.update_window(window.into(), |_, w, c| w.press("secondary-shift-t", c))
                .expect("toggle tag focus");
            cx.run_until_parked();
        }
        cx.update_window(window.into(), |_, w, c| w.press("enter", c))
            .expect("complete");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert_eq!(
                view.read(c).tags.read(c).value().as_ref(),
                "work/expenses, "
            );
            w.press("secondary-shift-t", c);
        })
        .expect("return to text");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            w.input("!", c);
            assert_eq!(view.read(c).text(c), "Start!");
        })
        .expect("type after completion");
    }

    #[gpui_kit::test]
    fn tags_shortcut_toggles_focus_and_arrows_cycle_matches(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        cx.update(|cx| {
            crate::library::Library::global(cx).update(cx, |library, cx| {
                library
                    .create_tagged("First", false, "work/calls, work/next, work/today", cx)
                    .expect("tagged");
            });
        });
        let (window, view) = open_capture(cx);
        cx.update_window(window.into(), |_, window, cx| {
            window.input("Remember", cx);
            window.press("secondary-shift-t", cx);
        })
        .expect("focus tags");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.input("café, #WO", cx);
        })
        .expect("type prefix");
        cx.run_until_parked();
        for (key, expected) in [
            ("up", 2),
            ("down", 0),
            ("down", 1),
            ("enter", 0),
            ("secondary-shift-t", 0),
        ] {
            cx.update_window(window.into(), |_, window, cx| window.press(key, cx))
                .expect("navigate tags");
            cx.run_until_parked();
            assert_eq!(cx.update(|cx| view.read(cx).selected_tag), expected);
        }
        cx.update_window(window.into(), |_, window, cx| {
            window.input(" this", cx);
            assert_eq!(
                view.read(cx).tags.read(cx).value().as_ref(),
                "café, work/next, "
            );
            assert_eq!(
                view.read(cx).input.read(cx).value().as_ref(),
                "Remember this"
            );
            window.press("secondary-shift-t", cx);
        })
        .expect("back to text");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.input("work/t", cx);
            window.press("tab", cx);
        })
        .expect("complete another tag");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            assert_eq!(
                view.read(cx).tags.read(cx).value().as_ref(),
                "café, work/next, work/today, "
            );
            window.press("secondary-enter", cx);
        })
        .expect("save from tags");
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.windows().is_empty()));
        assert!(test_support::contents(cx, Scope::Inbox).contains(&"Remember this".to_owned()));
    }

    #[gpui_kit::test]
    fn tag_enter_completes_recent_prefix_and_persists_across_escape(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        cx.update(|cx| {
            crate::library::Library::global(cx).update(cx, |library, cx| {
                library
                    .create_tagged("First", false, "work/calls", cx)
                    .expect("tagged");
            });
        });
        let (window, view) = open_capture(cx);
        cx.update_window(window.into(), |_, window, cx| {
            let tags = view.read(cx).tags.clone();
            tags.update(cx, |input, cx| input.focus(window, cx));
        })
        .expect("focus");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.input("café, #WO", cx);
            window.press("enter", cx);
        })
        .expect("type");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| window.press("escape", cx))
            .expect("dismiss");
        cx.run_until_parked();
        let (_, reopened) = open_capture(cx);
        assert_eq!(
            cx.update(|cx| reopened.read(cx).tags.read(cx).value().to_string()),
            "café, work/calls, "
        );
    }

    #[gpui_kit::test]
    fn shortcut_search_preserves_multiline_input(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;
        let _library = test_support::init(cx, &[]);
        let (window, _) = open_capture(cx);
        for key in ["start", "f1", "search", "escape", "finish"] {
            cx.update_window(window.into(), |_, w, c| match key {
                "start" => w.input("First", c),
                "search" => {
                    assert!(w.has_active_dialog(c));
                    w.input("append", c);
                }
                "finish" => {
                    assert!(!w.has_active_dialog(c));
                    w.input(" line", c);
                    w.press("secondary-enter", c);
                }
                _ => w.press(key, c),
            })
            .expect("keyboard guide");
            cx.run_until_parked();
        }
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["First line"]);
    }

    #[gpui_kit::test]
    fn daily_shortcut_appends_to_the_same_note(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        for line in ["Start", "Finish"] {
            let (window, _) = open_capture(cx);
            cx.update_window(window.into(), |_, window, cx| {
                window.input(line, cx);
                window.press("secondary-alt-d", cx);
            })
            .expect("capture");
            cx.run_until_parked();
        }
        let contents = test_support::contents(cx, Scope::Inbox);
        assert_eq!(contents.len(), 1);
        assert!(
            contents
                .first()
                .is_some_and(|s| s.ends_with("\n\nStart\nFinish"))
        );
    }

    #[gpui_kit::test]
    fn save_shortcut_adds_the_text_to_the_inbox_and_closes(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        let (window, _) = open_capture(cx);

        cx.update_window(window.into(), |_, window, cx| {
            window.input("Buy oat milk", cx);
            window.press("secondary-enter", cx);
        })
        .expect("capture window is open");
        cx.run_until_parked();

        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Buy oat milk"]);
        assert!(
            cx.update(|cx| cx.windows().is_empty()),
            "the window closes after saving"
        );
    }

    #[gpui_kit::test]
    fn failed_stash_keeps_capture_open_and_retry_preserves_whitespace(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &[]);
        let (window, _) = open_capture(cx);
        let db = rusqlite::Connection::open(dir.path().join("library.db")).expect("db");
        db.execute_batch(
            "CREATE TRIGGER fail BEFORE INSERT ON settings BEGIN SELECT RAISE(ABORT,'busy'); END;",
        )
        .expect("trigger");
        cx.update_window(window.into(), |_, window, cx| {
            window.input("Markdown  ", cx);
            window.press("enter", cx);
            window.press("escape", cx);
        })
        .expect("open");
        cx.run_until_parked();
        db.execute_batch("DROP TRIGGER fail").expect("retry");
        cx.update_window(window.into(), |_, window, cx| {
            window.press("secondary-enter", cx);
        })
        .expect("still open");
        cx.run_until_parked();
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Markdown  \n"]);
    }

    #[gpui_kit::test]
    fn escape_keeps_the_text_for_next_time(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        let (window, _) = open_capture(cx);

        cx.update_window(window.into(), |_, window, cx| {
            window.input("Half a thought", cx);
            window.press("escape", cx);
        })
        .expect("capture window is open");
        cx.run_until_parked();

        assert!(
            test_support::contents(cx, Scope::All).is_empty(),
            "nothing is saved"
        );
        let (_, reopened) = open_capture(cx);
        assert_eq!(
            cx.update(|cx| reopened.read(cx).text(cx)),
            "Half a thought",
            "the text is restored"
        );
    }

    #[gpui_kit::test]
    fn tags_and_flag_survive_dismissal_and_clear_on_save(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        let (window, view) = open_capture(cx);
        cx.update_window(window.into(), |_, window, cx| {
            window.input("Idea", cx);
            window.press("secondary-shift-l", cx);
            view.read(cx)
                .tags
                .clone()
                .update(cx, |input, cx| input.set_value("Work/Calls", window, cx));
            window.press("escape", cx);
        })
        .expect("capture");
        cx.run_until_parked();
        let (window, view) = open_capture(cx);
        cx.update_window(window.into(), |_, window, cx| {
            assert!(view.read(cx).flagged);
            assert_eq!(view.read(cx).tags.read(cx).value().as_ref(), "Work/Calls");
            window.press("secondary-enter", cx);
        })
        .expect("reopen");
        cx.run_until_parked();
        cx.update(|cx| {
            let drafts = crate::library::Library::global(cx)
                .read(cx)
                .drafts(Scope::Flagged, dashtext_core::Sort::default())
                .expect("drafts");
            assert_eq!(drafts.first().expect("saved").tags(), ["work/calls"]);
        });
        let (_, view) = open_capture(cx);
        cx.update(|cx| {
            assert!(!view.read(cx).flagged);
            assert!(view.read(cx).tags.read(cx).value().is_empty());
        });
    }

    #[gpui_kit::test]
    fn prepend_chooses_the_matching_draft_and_clears_the_stash(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &["Original", "Other"]);
        let (handle, _) = open_capture(cx);
        for input in ["text:Intro", "secondary-shift-p", "text:Orig", "enter"] {
            cx.update_window(handle.into(), |_, w, c| {
                if let Some(text) = input.strip_prefix("text:") {
                    w.input(text, c);
                } else {
                    w.press(input, c);
                }
            })
            .expect("capture");
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
        assert!(test_support::contents(cx, Scope::Inbox).contains(&"Intro\nOriginal".to_string()));
        let (_, capture) = open_capture(cx);
        assert!(cx.update(|c| capture.read(c).text(c)).is_empty());
    }

    #[gpui_kit::test]
    fn blank_text_is_not_saved(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        let (window, _) = open_capture(cx);

        cx.update_window(window.into(), |_, window, cx| {
            window.input("   ", cx);
            window.press("secondary-enter", cx);
        })
        .expect("capture window is open");
        cx.run_until_parked();

        assert!(test_support::contents(cx, Scope::All).is_empty());
        assert_eq!(
            cx.update(|cx| cx.windows().len()),
            1,
            "the window stays open"
        );
    }
}
