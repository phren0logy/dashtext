//! An AI edit can change only the capture it was requested for. Keep the
//! original buffer, tags and flag until Replace is explicitly confirmed.
use std::ops::Range;

use anyhow::Context as _;
use anyhow::ensure;
use gpui_kit::App;
use gpui_kit::EntityInputHandler as _;
use gpui_kit::WeakEntity;

use super::*;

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

    pub(crate) fn copied(&self, text: &str, window: &mut Window, cx: &mut App) {
        if !self.return_after_copy || text.is_empty() {
            return;
        }
        let owner = self.owner.clone();
        // On Linux the clipboard can disappear when the last window closes.
        // Keep the panel open if ownership cannot pass to a Wayland helper.
        #[cfg(target_os = "linux")]
        if !cfg!(test)
            && cx.windows().len() == 1
            && !crate::preferences::Preferences::current(cx).resident
        {
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                let text = text.to_owned();
                let original = self.text.clone();
                window
                    .spawn(cx, async move |cx| {
                        if cx
                            .background_spawn(
                                async move { crate::automation::persist_clipboard(&text) },
                            )
                            .await
                            .is_ok()
                        {
                            _ = cx.update(|w, c| {
                                _ = owner.update(c, |this, c| {
                                    if w.is_window_active()
                                        && !w.has_active_dialog(c)
                                        && this.text(c) == original
                                    {
                                        this.dismiss(w, c);
                                    }
                                });
                            });
                        }
                    })
                    .detach();
            }
            return;
        }
        window.defer(cx, move |w, c| {
            if !w.has_active_dialog(c) {
                _ = owner.update(c, |this, c| this.dismiss(w, c));
            }
        });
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
            source.copied("answer", w, c);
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
