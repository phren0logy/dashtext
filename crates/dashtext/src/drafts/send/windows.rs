//! Give Windows one text snapshot, only in response to an explicit Share command.
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use gpui_kit::App;
use gpui_kit::Global;
use gpui_kit::Window;
use raw_window_handle::HasWindowHandle;
use raw_window_handle::RawWindowHandle;
use windows::ApplicationModel::DataTransfer::DataRequestedEventArgs;
use windows::ApplicationModel::DataTransfer::DataTransferManager;
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::IDataTransferManagerInterop;
use windows::core::HSTRING;
use windows::core::factory;

/// Keep the `WinRT` registration on GPUI's OLE-initialized foreground thread.
/// A cancelled Share UI may never ask for data, so bound its lifetime too.
struct Pending {
    manager: DataTransferManager,
    token: i64,
    payload: Arc<Mutex<Option<String>>>,
}

impl Global for Pending {}

impl Drop for Pending {
    fn drop(&mut self) {
        _ = self.manager.RemoveDataRequested(self.token);
    }
}

pub(super) fn share(text: &str, w: &mut Window, cx: &mut App) -> anyhow::Result<()> {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(w)?.as_raw() else {
        anyhow::bail!("Expected a Win32 window");
    };
    let hwnd = HWND(handle.hwnd.get() as *mut _);
    let interop = factory::<DataTransferManager, IDataTransferManagerInterop>()?;
    // SAFETY: The live GPUI window owns this HWND throughout the call.
    let manager: DataTransferManager = unsafe { interop.GetForWindow(hwnd)? };
    if cx.has_global::<Pending>() {
        drop(cx.remove_global::<Pending>());
    }
    let payload = Arc::new(Mutex::new(Some(text.to_owned())));
    let request = Arc::downgrade(&payload);
    let handler =
        TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(move |_, args| {
            // Never reuse a prior selection, even if event removal failed.
            let Some(text) = request.upgrade().and_then(|slot| slot.lock().ok()?.take()) else {
                return Ok(());
            };
            let data = args.ok()?.Request()?.Data()?;
            data.Properties()?.SetTitle(&HSTRING::from("Dashtext"))?;
            data.SetText(&HSTRING::from(text))
        });
    let token = manager.DataRequested(&handler)?;
    let expiry = Arc::downgrade(&payload);
    let pending = Pending {
        manager,
        token,
        payload,
    };
    // SAFETY: Same live HWND as above, on the owning UI thread. If Windows
    // refuses the request, dropping pending immediately removes the handler.
    unsafe { interop.ShowShareUIForWindow(hwnd)? };
    cx.set_global(pending);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_mins(1)).await;
        cx.update(|cx| {
            if cx
                .try_global::<Pending>()
                .is_some_and(|current| expiry.ptr_eq(&Arc::downgrade(&current.payload)))
            {
                drop(cx.remove_global::<Pending>());
            }
        });
    })
    .detach();
    Ok(())
}
