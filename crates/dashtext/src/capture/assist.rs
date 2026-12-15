//! An AI edit can change only the capture it was requested for. Keep the
//! original buffer, tags and flag until Replace is explicitly confirmed.
use std::ops::Range;

use anyhow::Context as _;
use anyhow::ensure;
use gpui_kit::App;
use gpui_kit::EntityInputHandler as _;
use gpui_kit::WeakEntity;

use super::*;

#[derive(Clone)]
pub(crate) struct CaptureSource {
    owner: WeakEntity<CaptureWindow>,
    pub text: String,
    pub selection: Range<usize>,
    pub(super) return_after_copy: bool,
}

impl CaptureSource {
    pub(crate) fn new(this: &CaptureWindow, cx: &Context<CaptureWindow>) -> Self {
        Self {
            owner: cx.weak_entity(),
            text: this.text(cx),
            selection: this.input.read(cx).selected_range(),
            return_after_copy: false,
        }
    }

    pub(crate) fn check(&self, cx: &App) -> anyhow::Result<()> {
        let changed = tr("Capture changed. Try again.");
        let capture = self.owner.upgrade().context(changed)?;
        let input = capture.read(cx).input.read(cx);
        let selection = input.selected_range();
        ensure!(
            input.value().as_ref() == self.text
                && (selection == self.selection
                    || (selection.is_empty() && self.selection.is_empty())),
            "{changed}"
        );
        Ok(())
    }

    pub(crate) fn should_return(&self, text: &str, cx: &App) -> bool {
        self.return_after_copy && !text.is_empty() && self.check(cx).is_ok()
    }

    pub(crate) fn copy_back(&self, text: &str, window: &mut Window, cx: &mut App) {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.to_owned()));
        let source = self.clone();
        // On Linux the clipboard can disappear when the last window closes.
        // Keep the panel open if ownership cannot pass to a Wayland helper.
        #[cfg(target_os = "linux")]
        if !cfg!(test)
            && cx.windows().len() == 1
            && !crate::preferences::Preferences::current(cx).resident
        {
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                let text = text.to_owned();
                window
                    .spawn(cx, async move |cx| {
                        let persisted = cx
                            .background_spawn(
                                async move { crate::automation::persist_clipboard(&text) },
                            )
                            .await
                            .is_ok();
                        _ = cx.update(|w, c| {
                            if !persisted {
                                Self::paste_hint(w, c);
                            } else if w.is_window_active() {
                                source.dismiss_if_unchanged(w, c);
                            }
                        });
                    })
                    .detach();
            } else {
                Self::paste_hint(window, cx);
            }
            return;
        }
        window.defer(cx, move |w, c| source.dismiss_if_unchanged(w, c));
    }

    #[cfg(target_os = "linux")]
    fn paste_hint(window: &mut Window, cx: &mut App) {
        window.push_notification(
            Notification::info(tr("Copied. Paste before closing Quick Capture.")).id::<Self>(),
            cx,
        );
    }

    // A newer selection or a move into Tags while wl-copy was starting means
    // the user resumed editing. Do not take their window away.
    fn dismiss_if_unchanged(&self, window: &mut Window, cx: &mut App) {
        if !window.has_active_dialog(cx) && self.check(cx).is_ok() {
            _ = self.owner.update(cx, |this, cx| {
                if !this.tags.focus_handle(cx).is_focused(window) {
                    this.dismiss(window, cx);
                }
            });
        }
    }

    pub(crate) fn replace(
        &self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        self.check(cx)?;
        self.owner.update(cx, |this, cx| {
            // Use the same path as typing, including undo and delayed recovery.
            this.input.update(cx, |input, cx| {
                input.set_selected_range(range, cx);
                input.replace_text_in_range(None, text, window, cx);
            });
        })
    }
}

impl CaptureWindow {
    pub(super) fn assist(&self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) || self.tags.focus_handle(cx).is_focused(window) {
            return;
        }
        let source = CaptureSource::new(self, cx);
        if source.text.trim().is_empty() {
            window.push_notification(Notification::info(tr("Empty draft")), cx);
            return;
        }
        crate::drafts::assist_capture(source, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn external_copy_dismisses_after_review_and_keeps_recovery(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, view) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        cx.update_window(window.into(), |_, w, c| {
            w.input("input", c);
            let mut source = view.update(c, |this, c| CaptureSource::new(this, c));
            source.return_after_copy = true;
            assert!(source.should_return("answer", c));
            source.copy_back("answer", w, c);
        })
        .expect("copy");
        cx.run_until_parked();
        cx.update(|c| {
            assert!(c.windows().is_empty());
            assert_eq!(
                Library::global(c).read(c).capture_buffer().expect("buffer"),
                "input"
            );
        });
    }

    #[gpui_kit::test]
    fn delayed_copy_keeps_a_newer_selection_and_tags_focus(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, view) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        cx.update_window(window.into(), |_, w, c| {
            view.update(c, |this, c| {
                this.append_text("café β", true, w, c);
                let mut source = CaptureSource::new(this, c);
                source.return_after_copy = true;
                assert!(!source.should_return("", c));
                source.copy_back("  Résumé β  ", w, c);
                this.input
                    .update(c, |input, c| input.set_selected_range(0..5, c));
            });
        })
        .expect("change selection during handoff");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert_eq!(view.read(c).input.read(c).selected_range(), 0..5);
            assert_eq!(
                c.read_from_clipboard().and_then(|i| i.text()).as_deref(),
                Some("  Résumé β  ")
            );
            view.update(c, |this, c| {
                let mut source = CaptureSource::new(this, c);
                source.return_after_copy = true;
                source.copy_back("second", w, c);
                this.tags.focus_handle(c).focus(w, c);
            });
        })
        .expect("focus tags during handoff");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, c| {
            assert!(view.read(c).tags.focus_handle(c).is_focused(w));
            assert_eq!(view.read(c).text(c), "café β");
        })
        .expect("still editing");
    }

    #[cfg(target_os = "linux")]
    #[gpui_kit::test]
    fn clipboard_hint_does_not_stack(cx: &mut TestAppContext) {
        let _dir = test_support::init(cx, &[]);
        let (window, _view) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        cx.update_window(window.into(), |_, w, c| {
            CaptureSource::paste_hint(w, c);
            CaptureSource::paste_hint(w, c);
            assert_eq!(w.notifications(c).len(), 1);
        })
        .expect("clipboard hint");
    }

    #[gpui_kit::test]
    fn capture_shortcut_cancels_without_sending_and_detects_stale_selection(
        cx: &mut TestAppContext,
    ) {
        let _dir = test_support::init(cx, &[]);
        let (window, view) = test_support::open(cx, |w, c| c.new(|c| CaptureWindow::new(w, c)));
        let selection = cx
            .update_window(window.into(), |_, w, c| {
                w.input("β café!", c);
                view.update(c, |this, c| {
                    this.input
                        .update(c, |input, c| input.set_selected_range(3..8, c));
                    CaptureSource::new(this, c)
                })
            })
            .expect("select");
        assert_eq!(&selection.text[selection.selection.clone()], "café");
        for key in ["secondary-j", "escape"] {
            cx.update_window(window.into(), |_, w, c| w.press(key, c))
                .expect("key");
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                assert_eq!(w.has_active_dialog(c), key == "secondary-j");
                selection.check(c).expect("selection");
            })
            .expect("check");
        }
        for key in ["secondary-shift-t", "secondary-j"] {
            cx.update_window(window.into(), |_, w, c| w.press(key, c))
                .expect("key");
            cx.run_until_parked();
        }
        cx.update_window(window.into(), |_, w, c| {
            assert!(!w.has_active_dialog(c));
            assert!(view.read(c).tags.focus_handle(c).is_focused(w));
        })
        .expect("tags");
        cx.update(|c| {
            view.read(c)
                .input
                .clone()
                .update(c, |input, c| input.set_selected_range(0..2, c));
            assert!(selection.check(c).is_err());
            assert!(
                Library::global(c)
                    .read(c)
                    .setting("assist.server")
                    .is_none()
            );
        });
    }
}
