//! In-app messages that screen readers also announce.
//!
//! GPUI Component draws a notification's message as plain text, which stays
//! out of the accessibility tree. Drawing it as a live region instead means
//! it is spoken when it appears.
use std::cell::Cell;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use gpui_kit::InteractiveElement as _;
use gpui_kit::IntoElement as _;
use gpui_kit::ParentElement as _;
use gpui_kit::Role;
use gpui_kit::SharedString;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::Styled as _;
use gpui_kit::component::live_region::LiveRegion;
pub(crate) use gpui_kit::component::notification::Notification as Toast;
use gpui_kit::component::notification::NotificationType;
use gpui_kit::div;

/// How long a new message counts as news.
const SPEAK_FOR: Duration = Duration::from_secs(1);

pub(crate) struct Notification;

impl Notification {
    pub(crate) fn plain(message: impl Into<SharedString>) -> Toast {
        toast(message.into(), false)
    }

    pub(crate) fn info(message: impl Into<SharedString>) -> Toast {
        Self::plain(message).with_type(NotificationType::Info)
    }

    pub(crate) fn success(message: impl Into<SharedString>) -> Toast {
        Self::plain(message).with_type(NotificationType::Success)
    }

    pub(crate) fn warning(message: impl Into<SharedString>) -> Toast {
        Self::plain(message).with_type(NotificationType::Warning)
    }

    pub(crate) fn error(message: impl Into<SharedString>) -> Toast {
        toast(message.into(), true).with_type(NotificationType::Error)
    }
}

fn toast(message: SharedString, urgent: bool) -> Toast {
    // Repeating a message must be a new region, or it stays silent.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let shown = Cell::new(None);
    Toast::new().content(move |_, _, _| {
        let since = shown.get().unwrap_or_else(Instant::now);
        shown.set(Some(since));
        // Closing rebuilds the toast, which would speak it a second time.
        // Keep the text readable, but quiet.
        if since.elapsed() > SPEAK_FOR {
            return div()
                .id(("read-notice", id))
                .role(Role::Label)
                .aria_label(message.clone())
                .text_sm()
                .child(message.clone())
                .into_any_element();
        }
        let region = LiveRegion::new(("notice", id), message.clone());
        let region = if urgent { region.assertive() } else { region };
        region.text_sm().into_any_element()
    })
}
