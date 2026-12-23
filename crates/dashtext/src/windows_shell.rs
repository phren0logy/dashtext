//! Windows sends shortcut and notification-area messages to a hidden top-level
//! window on GPUI's existing message loop, even after the last draft closes.
use std::cell::Cell;
use std::cell::OnceCell;
use std::ptr::null;
use std::ptr::null_mut;

use gpui_kit::App;
use gpui_kit::Global;
use gpui_kit::component::Root;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

use crate::app;
use crate::commands;
use crate::i18n::tr;
use crate::instance::Request;
use crate::preferences::Preferences;

const TRAY: u32 = WM_APP + 1;
const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;
const BINDINGS: [(&str, u32, u16); 2] = [
    ("Ctrl+Alt+D", MOD_CONTROL | MOD_ALT, VK_D),
    ("Ctrl+Shift+F10", MOD_CONTROL | MOD_SHIFT, VK_F10),
];

#[cfg(all(feature = "windows-gui", not(test)))]
pub fn report_launch_error(error: &anyhow::Error) {
    let message: Vec<u16> = format!("{error:#}").encode_utf16().chain([0]).collect();
    // SAFETY: both strings are NUL-terminated and valid until the dialog closes.
    unsafe {
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            w!("Dashtext"),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub fn choices() -> Vec<&'static str> {
    let mut labels = vec![tr("Off")];
    labels.extend(BINDINGS.map(|(label, _, _)| label));
    labels
}

enum Event {
    Capture,
    Open,
    Quit,
    Restart,
}

// Never update GPUI reentrantly from a Win32 window procedure.
thread_local! {
    static SHORTCUT: Cell<Option<&'static str>> = const { Cell::new(None) };
    static EVENTS: OnceCell<async_channel::Sender<Event>> = const { OnceCell::new() };
}

struct Shell {
    hwnd: HWND,
    hotkey: i32,
    tray: bool,
}
impl Global for Shell {}

pub fn init(cx: &mut App) {
    let prefs = Preferences::current(cx);
    if let Err(message) = configure(prefs, cx) {
        // A shortcut claimed while we were closed must not hide the tray.
        if prefs.resident && prefs.capture_shortcut != 0 {
            _ = configure(
                Preferences {
                    capture_shortcut: 0,
                    ..prefs
                },
                cx,
            );
        }
        if prefs.resident && !cx.try_global::<Shell>().is_some_and(|s| s.tray) {
            // Do not strand a hidden app. Retry the persisted setting next launch.
            cx.global_mut::<Preferences>().resident = false;
        }
        notify(message, cx);
    }
}

fn notify(message: &'static str, cx: &mut App) {
    log::warn!("{message}");
    if let Some(window) = cx.windows().first() {
        _ = window.update(cx, |_, window, cx| {
            window.push_notification(Notification::error(message), cx);
        });
        return;
    }
    // Windows open after launch returns, so tell the first one that appears.
    let pending = Cell::new(Some(message));
    cx.observe_new::<Root>(move |_, window, cx| {
        if let Some(window) = window
            && let Some(message) = pending.take()
        {
            window.defer(cx, move |window, cx| {
                window.push_notification(Notification::error(message), cx);
            });
        }
    })
    .detach();
}

pub fn configure(prefs: Preferences, cx: &mut App) -> Result<(), &'static str> {
    if !cx.has_global::<Shell>() {
        if !prefs.resident && prefs.capture_shortcut == 0 {
            return Ok(());
        }
        let shell = Shell::new().ok_or_else(|| tr("Couldn’t save preferences."))?;
        cx.set_global(shell);
        cx.on_app_quit(|cx| {
            drop(cx.remove_global::<Shell>());
            async {}
        })
        .detach();
        let (tx, rx) = async_channel::bounded(8);
        EVENTS.with(|events| _ = events.set(tx));
        cx.spawn(async move |cx| {
            while let Ok(event) = rx.recv().await {
                cx.update(|cx| match event {
                    Event::Capture => app::handle(Request::Capture, cx),
                    Event::Open => app::handle(Request::Inbox, cx),
                    Event::Quit => cx.dispatch_action(&commands::Quit),
                    Event::Restart => {
                        let shell = cx.global_mut::<Shell>();
                        if shell.tray {
                            shell.tray = shell.add_icon();
                            if !shell.tray {
                                cx.global_mut::<Preferences>().resident = false;
                                notify(tr("Couldn’t add the Dashtext tray icon."), cx);
                                if cx.windows().is_empty() {
                                    cx.quit();
                                }
                            }
                        }
                    }
                });
            }
        })
        .detach();
    }
    cx.global_mut::<Shell>().apply(prefs)
}

impl Shell {
    fn new() -> Option<Self> {
        // SAFETY: STATIC is a built-in class. No parent, menu or application data.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Dashtext"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if hwnd.is_null() {
            return None;
        }
        let shell = Self {
            hwnd,
            hotkey: 0,
            tray: false,
        };
        // SAFETY: process-lifetime UTF-16 string and callback, on the owner thread.
        let restart = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        // SAFETY: the subclass stores only a message number, no Rust references.
        (unsafe { SetWindowSubclass(hwnd, Some(callback), 1, restart as usize) } != 0)
            .then_some(shell)
    }

    fn apply(&mut self, prefs: Preferences) -> Result<(), &'static str> {
        let binding = prefs
            .capture_shortcut
            .checked_sub(1)
            .and_then(|i| BINDINGS.get(i));
        let id = binding.map_or(0, |(_, _, key)| i32::from(*key));
        // Acquire the replacement before releasing a working shortcut.
        if id != self.hotkey
            && let Some((_, modifiers, key)) = binding
        {
            // SAFETY: this window is owned by the calling thread. Each key has a unique ID.
            if unsafe { RegisterHotKey(self.hwnd, id, modifiers | MOD_NOREPEAT, u32::from(*key)) }
                == 0
            {
                return Err(tr("Shortcut unavailable. Choose another shortcut."));
            }
        }
        if prefs.resident && !self.tray && !self.add_icon() {
            if id != self.hotkey {
                self.unregister(id);
            }
            return Err(tr("Couldn’t add the Dashtext tray icon."));
        }
        if self.tray && !prefs.resident {
            self.remove_icon();
        }
        if self.hotkey != id {
            self.unregister(self.hotkey);
        }
        self.hotkey = id;
        SHORTCUT.set(binding.map(|(label, _, _)| *label));
        self.tray = prefs.resident;
        Ok(())
    }

    fn unregister(&self, id: i32) {
        if id != 0 {
            // SAFETY: release only the binding registered to our own window.
            unsafe { UnregisterHotKey(self.hwnd, id) };
        }
    }

    fn add_icon(&self) -> bool {
        #[repr(align(4))]
        struct Aligned<const N: usize>([u8; N]);
        let icon_bytes = &Aligned(*include_bytes!("../../../resources/browser/icon-32.png")).0;
        // SAFETY: aligned embedded PNG, exactly the specified length.
        let icon = unsafe {
            CreateIconFromResourceEx(
                icon_bytes.as_ptr(),
                u32::try_from(icon_bytes.len()).unwrap_or_default(),
                1,
                0x0003_0000,
                0,
                0,
                LR_DEFAULTCOLOR,
            )
        };
        if icon.is_null() {
            return false;
        }
        let mut data = icon_data(self.hwnd);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = TRAY;
        data.hIcon = icon;
        for (dest, ch) in data.szTip.iter_mut().zip("Dashtext".encode_utf16()) {
            *dest = ch;
        }
        // SAFETY: the shell copies the icon and tooltip before returning.
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) };
        // SAFETY: CreateIconFromResourceEx returned a private icon.
        unsafe { DestroyIcon(icon) };
        if added == 0 {
            return false;
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // SAFETY: the icon is identified by window and ID.
        if unsafe { Shell_NotifyIconW(NIM_SETVERSION, &raw const data) } == 0 {
            self.remove_icon();
            return false;
        }
        true
    }

    fn remove_icon(&self) {
        // SAFETY: this window and ID identify only our icon.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(self.hwnd)) };
    }
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: u32::try_from(size_of::<NOTIFYICONDATAW>()).unwrap_or_default(),
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.unregister(self.hotkey);
        SHORTCUT.set(None);
        if self.tray {
            self.remove_icon();
        }
        // SAFETY: GPUI drops the global on its creating thread.
        unsafe { DestroyWindow(self.hwnd) };
    }
}

unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    _: usize,
    restart: usize,
) -> isize {
    let event = match msg {
        WM_HOTKEY => Some(Event::Capture),
        TRAY => match u32::try_from(lp & 0xffff).unwrap_or_default() {
            NIN_SELECT | KEY_SELECT => Some(Event::Capture),
            WM_CONTEXTMENU => menu(hwnd, wp),
            _ => None,
        },
        WM_CLOSE => None,
        _ if restart != 0 && msg as usize == restart => Some(Event::Restart),
        // SAFETY: pass unhandled messages to the next subclass unchanged.
        _ => return unsafe { DefSubclassProc(hwnd, msg, wp, lp) },
    };
    if let Some(event) = event {
        EVENTS.with(|events| {
            if let Some(tx) = events.get() {
                _ = tx.try_send(event);
            }
        });
    }
    0
}

fn capture_label() -> String {
    let mut label = tr("Quick Capture…").to_owned();
    if let Some(active) = SHORTCUT.get() {
        label.push('\t');
        label.push_str(active);
    }
    label
}

fn menu(hwnd: HWND, location: usize) -> Option<Event> {
    // SAFETY: caller owns this menu until DestroyMenu below.
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return None;
    }
    let capture = capture_label();
    for (id, label) in [(1, capture.as_str()), (2, tr("Inbox")), (3, tr("Quit"))] {
        let wide: Vec<u16> = label.encode_utf16().chain([0]).collect();
        // SAFETY: the menu copies the nul-terminated label.
        unsafe { AppendMenuW(menu, MF_STRING, id, wide.as_ptr()) };
    }
    // SAFETY: this callback runs on the owner thread. The anchor coordinates
    // are virtual screen coordinates, which may be negative across monitors.
    unsafe { SetForegroundWindow(hwnd) };
    let [a, b, c, d, ..] = location.to_le_bytes();
    // SAFETY: live menu and window, no exclusion rectangle.
    let selected = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            i32::from(i16::from_le_bytes([a, b])),
            i32::from(i16::from_le_bytes([c, d])),
            0,
            hwnd,
            null(),
        )
    };
    // SAFETY: TrackPopupMenu has returned and no longer uses the menu.
    unsafe { DestroyMenu(menu) };
    // SAFETY: the no-op message lets the shell finish dismissing the popup.
    unsafe { PostMessageW(hwnd, WM_NULL, 0, 0) };
    match selected {
        1 => Some(Event::Capture),
        2 => Some(Event::Open),
        3 => Some(Event::Quit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_unknown_settings_reserve_no_shortcut() {
        let mut shell = Shell::new().expect("hidden event window");
        for capture_shortcut in [0, usize::MAX] {
            shell
                .apply(Preferences {
                    capture_shortcut,
                    ..Preferences::default()
                })
                .expect("no registrations");
            assert_eq!(shell.hotkey, 0);
            assert!(!shell.tray);
        }
        assert_eq!(choices(), [tr("Off"), "Ctrl+Alt+D", "Ctrl+Shift+F10"]);
        assert_eq!(capture_label(), tr("Quick Capture…"));
    }

    #[test]
    fn hidden_window_routes_shortcut_and_mouse_or_keyboard_activation() {
        let shell = Shell::new().expect("hidden event window");
        let (tx, rx) = async_channel::bounded(1);
        EVENTS.with(|events| assert!(events.set(tx).is_ok()));
        for (msg, event) in [(WM_HOTKEY, 0), (TRAY, NIN_SELECT), (TRAY, KEY_SELECT)] {
            let param = isize::try_from(event | (1 << 16)).expect("packed notification");
            // SAFETY: synchronous messages to this test's own hidden window.
            unsafe { SendMessageW(shell.hwnd, msg, 0, param) };
            assert!(matches!(rx.try_recv(), Ok(Event::Capture)));
        }
    }

    #[test]
    #[ignore = "briefly registers real Windows shortcuts"]
    fn conflicting_shortcut_keeps_previous_binding_and_quit_releases_it() {
        let mut first = Shell::new().expect("first window");
        let mut second = Shell::new().expect("second window");
        let prefs = Preferences {
            capture_shortcut: 1,
            ..Preferences::default()
        };
        first.apply(prefs).expect("register Ctrl+Alt+D");
        second
            .apply(Preferences {
                capture_shortcut: 2,
                ..prefs
            })
            .expect("register Ctrl+Shift+F10");
        assert!(second.apply(prefs).is_err());
        assert_eq!(second.hotkey, i32::from(VK_F10));
        assert!(capture_label().ends_with("\tCtrl+Shift+F10"));
        drop(first);
        second.apply(prefs).expect("released binding");
        second.apply(Preferences::default()).expect("switch off");
        assert_eq!(second.hotkey, 0);
        assert_eq!(capture_label(), tr("Quick Capture…"));
    }
}
