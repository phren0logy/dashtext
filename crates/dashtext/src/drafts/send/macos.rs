//! Present the system text share sheet from the window that requested it.
use anyhow::Context as _;
use objc2::AnyThread as _;
use objc2::MainThreadMarker;
use objc2::Message as _;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSSharingServicePicker;
use objc2_app_kit::NSView;
use objc2_foundation::NSArray;
use objc2_foundation::NSRect;
use objc2_foundation::NSRectEdge;
use objc2_foundation::NSSize;
use objc2_foundation::NSString;
use raw_window_handle::HasWindowHandle;
use raw_window_handle::RawWindowHandle;

use crate::i18n::tr;

pub(super) fn share(
    text: &str,
    w: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> anyhow::Result<()> {
    let _main = MainThreadMarker::new().context("Sharing requires the main thread")?;
    let handle = HasWindowHandle::window_handle(w)?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        anyhow::bail!("Missing AppKit window");
    };
    // SAFETY: GPUI's borrowed AppKit handle supplies a live NSView. We are
    // on the main thread and retain the view before the borrow ends.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() }.retain();
    let value = NSString::from_str(text);
    let items = NSArray::<AnyObject>::from_slice(&[&value]);
    // SAFETY: The sole item is an NSString, which implements NSPasteboardWriting.
    let picker =
        unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items) };

    // Let GPUI finish dismissing Send To before AppKit starts tracking input.
    // A floating Capture panel may be key while the library is still main.
    w.spawn(cx, async move |cx| {
        if view.window().is_some_and(|window| window.isKeyWindow()) {
            let anchor = NSRect::new(view.bounds().mid(), NSSize::new(1., 1.));
            picker.showRelativeToRect_ofView_preferredEdge(anchor, &view, NSRectEdge::MinY);
        } else {
            _ = cx.update(|w, cx| {
                super::sharing_failed(tr("Dashtext isn’t the active window."), w, cx);
            });
        }
    })
    .detach();
    Ok(())
}
