//! Application-level window management and request handling.

use dashtext_core::Scope;
use gpui_kit::AnyWindowHandle;
use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Bounds;
use gpui_kit::Entity;
use gpui_kit::Focusable as _;
use gpui_kit::Global;
use gpui_kit::Pixels;
use gpui_kit::Size;
use gpui_kit::Task;
use gpui_kit::TitlebarOptions;
use gpui_kit::WeakEntity;
use gpui_kit::Window;
use gpui_kit::WindowBackgroundAppearance;
use gpui_kit::WindowBounds;
use gpui_kit::WindowDecorations;
use gpui_kit::WindowHandle;
use gpui_kit::WindowKind;
use gpui_kit::WindowOptions;
use gpui_kit::base::Root;
use gpui_kit::component::TitleBar;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::size;

use crate::capture::CaptureWindow;
use crate::commands;
use crate::drafts::DraftsWindow;
use crate::drafts::scratchpad::Scratchpad;
use crate::instance::Request;
use crate::library::Library;

/// Application identifier: the Wayland app ID and the desktop entry name.
pub const APP_ID: &str = match option_env!("DASHTEXT_APP_ID") {
    Some(id) => id,
    None => "app.dashtext.Dashtext",
};

/// The library and capture windows are singletons. Files have independent editors.
#[derive(Default)]
struct Windows {
    files: Vec<(
        WindowHandle<Root>,
        WeakEntity<crate::file_editor::FileEditor>,
    )>,
    drafts: Option<(WindowHandle<Root>, WeakEntity<DraftsWindow>)>,
    scratchpad: Option<(WindowHandle<Root>, WeakEntity<Scratchpad>)>,
    capture: Option<(WindowHandle<Root>, WeakEntity<CaptureWindow>)>,
    opening_files: usize,
    opening_drafts: Option<Vec<Then<DraftsWindow>>>,
    opening_scratchpad: Option<Vec<Then<Scratchpad>>>,
    opening_capture: Option<Vec<Then<CaptureWindow>>>,
}

/// Work for a window that may still be opening.
type Then<V> = Box<dyn FnOnce(Entity<V>, &mut Window, &mut App)>;
type Opened<V> = Task<anyhow::Result<(AnyWindowHandle, Entity<V>)>>;

impl Global for Windows {}

impl Windows {
    /// Closing the last visible window must not quit while another is on its way.
    #[cfg(not(target_os = "macos"))]
    fn opening(&self) -> bool {
        self.opening_files > 0
            || self.opening_drafts.is_some()
            || self.opening_scratchpad.is_some()
            || self.opening_capture.is_some()
    }
}

/// Record a singleton window, then run the requests that arrived while it opened.
fn finish_opening<V: 'static>(
    task: Opened<V>,
    record: impl FnOnce(
        &mut Windows,
        Option<(WindowHandle<Root>, WeakEntity<V>)>,
    ) -> Option<Vec<Then<V>>>
    + 'static,
    failed: impl FnOnce(&anyhow::Error, &mut App) + 'static,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let opened = result.and_then(|(handle, view)| {
                let handle = handle
                    .downcast::<Root>()
                    .ok_or_else(|| anyhow::anyhow!("missing window root"))?;
                Ok((handle, view))
            });
            let slot = opened.as_ref().ok().map(|(h, v)| (*h, v.downgrade()));
            let waiting = record(cx.global_mut::<Windows>(), slot).unwrap_or_default();
            match opened {
                Ok((handle, view)) => {
                    for then in waiting {
                        let view = view.clone();
                        if let Err(error) =
                            cx.update_window(handle.into(), |_, window, cx| then(view, window, cx))
                        {
                            log::debug!("window closed immediately: {error}");
                        }
                    }
                }
                Err(error) => failed(&error, cx),
            }
        });
    })
    .detach();
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub fn flush_for_sync(id: dashtext_core::DraftId, cx: &mut App) -> bool {
    cx.global::<Windows>()
        .drafts
        .as_ref()
        .and_then(|(_, view)| view.upgrade())
        .is_none_or(|view| view.update(cx, |w, c| w.flush_for_sync(id, c)))
}

pub fn init(cx: &mut App) {
    cx.set_global(Windows::default());

    cx.on_action(|_: &commands::Quit, cx| {
        cx.defer(|cx| {
            for (handle, view) in cx.global::<Windows>().files.clone() {
                if view.upgrade().is_some()
                    && !cx
                        .update_window(handle.into(), |_, window, cx| {
                            view.update(cx, |editor, cx| editor.can_close(window, cx))
                                .unwrap_or(false)
                        })
                        .unwrap_or(false)
                {
                    return;
                }
            }
            let windows = cx.global::<Windows>();
            let drafts = windows.drafts.clone();
            let capture = windows.capture.clone();
            if let Some((_, view)) = windows.scratchpad.clone()
                && !view.update(cx, |pad, cx| pad.save(cx)).unwrap_or(true)
            {
                return;
            }
            if let Some((handle, view)) = capture
                // Updating the typed handle borrows Root, which the error
                // notification also needs when stashing fails.
                && !cx
                    .update_window(handle.into(), |_, window, cx| {
                        view.update(cx, |this, cx| this.can_close(window, cx))
                            .unwrap_or(true)
                    })
                    .unwrap_or(true)
            {
                return;
            }
            if let Some((_, view)) = drafts
                && !view
                    .update(cx, |this, cx| this.can_close(cx))
                    .unwrap_or(true)
            {
                return;
            }
            cx.quit();
        });
    });
    // Native menu commands can target the window currently dispatching them.
    cx.on_action(|_: &commands::QuickCapture, cx| cx.defer(open_capture));
    cx.on_action(|_: &commands::CaptureClipboard, cx| {
        cx.defer(|cx| {
            open_capture_panel(cx, false, |view, window, cx| {
                if !window.has_active_dialog(cx) {
                    view.update(cx, |capture, cx| capture.append_clipboard(window, cx));
                }
            });
        });
    });
    #[cfg(target_os = "macos")]
    init_mac(cx);

    // Decide on each close so changing the preference takes effect immediately.
    // Explicit Quit still flushes both windows via the handler above.
    #[cfg(not(target_os = "macos"))]
    {
        cx.set_quit_mode(gpui_kit::QuitMode::Explicit);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() && !cx.global::<Windows>().opening() {
                if crate::preferences::Preferences::current(cx).resident {
                    Library::global(cx).read(cx).release_caches();
                } else {
                    cx.quit();
                }
            }
        })
        .detach();
    }
}

#[cfg(any(target_os = "macos", test))]
fn init_mac(cx: &mut App) {
    // A focused drafts window handles Search itself. The Dock and View
    // menus also need a handler while that window is closed.
    cx.on_action(|_: &commands::FocusSearch, cx| {
        cx.defer(|cx| {
            handle(Request::Open, cx);
            open_drafts_then(None, cx, |view, window, cx| {
                // Run after the new window's initial editor focus.
                window.defer(cx, move |window, cx| {
                    if !window.has_active_dialog(cx) {
                        view.update(cx, |drafts, cx| drafts.focus_library(window, cx));
                    }
                });
            });
        });
    });
    crate::menus::install_mac(cx);
}

/// `AppKit` requests a reopen when no window is visible. A minimized
/// drafts window still exists, so bring it back through the usual route.
#[cfg(any(target_os = "macos", test))]
pub fn reopen(cx: &mut App) {
    handle(Request::Open, cx);
}

pub fn handle(request: Request, cx: &mut App) {
    match request {
        Request::Open => {
            let closed = cx
                .global::<Windows>()
                .drafts
                .as_ref()
                .is_none_or(|(_, view)| view.upgrade().is_none());
            let interrupted = Library::global(cx).read(cx).interrupted_editor();
            if closed && let Some(id) = interrupted {
                handle(Request::Draft(id), cx);
            } else {
                open_drafts(None, cx);
            }
        }
        Request::Markdown(path) => {
            cx.spawn(async move |cx| {
                let file = cx
                    .background_spawn(async move {
                        dashtext_core::markdown_file::MarkdownFile::open(std::path::Path::new(
                            &path,
                        ))
                    })
                    .await;
                let opened = match file {
                    Ok(file) => cx.update(|cx| open_markdown(file, cx)).await,
                    Err(err) => Err(err),
                };
                if let Err(err) = opened {
                    cx.update(|cx| {
                        open_drafts_then(None, cx, move |_, w, c| {
                            w.push_notification(
                                Notification::error(format!(
                                    "{} {err}",
                                    crate::i18n::tr("Couldn’t open Markdown.")
                                )),
                                c,
                            );
                        });
                    });
                }
            })
            .detach();
        }
        Request::Draft(id) => {
            open_drafts_then(None, cx, move |view, window, cx| {
                view.update(cx, |this, cx| this.open_id(id, window, cx));
            });
        }
        Request::Inbox => open_drafts(Some(Scope::Inbox), cx),
        Request::Capture => open_capture(cx),
        Request::Clipboard { ai } => {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                && let Ok(request) = Request::read_review(text.as_bytes(), ai)
            {
                handle(request, cx);
            } else {
                open_capture_panel(cx, false, |_, w, c| {
                    w.push_notification(
                        Notification::info(crate::i18n::tr("No text on the clipboard.")),
                        c,
                    );
                });
            }
        }
        Request::Review { text, ai } => {
            open_capture_panel(cx, ai, move |view, w, c| {
                view.update(c, |capture, c| capture.review(text, ai, w, c));
            });
        }
        Request::Scratchpad => open_scratchpad(cx),
        Request::Reload => Library::global(cx).update(cx, Library::external_reload),
    }
}

fn open_drafts(scope: Option<Scope>, cx: &mut App) {
    open_drafts_then(scope, cx, |_, _, _| {});
}

fn open_drafts_then(
    scope: Option<Scope>,
    cx: &mut App,
    then: impl FnOnce(Entity<DraftsWindow>, &mut Window, &mut App) + 'static,
) {
    // Forwarding an Inbox request to a nonactivating capture panel must
    // activate the application as well as raising the drafts window.
    #[cfg(target_os = "macos")]
    cx.activate(true);
    let live = cx.global::<Windows>().drafts.clone();
    let live = live.and_then(|(handle, view)| Some((handle, view.upgrade()?)));
    if let Some((handle, view)) = live
        && handle
            .update(cx, |_, window, cx| {
                window.activate_window();
                if let Some(scope) = scope {
                    view.update(cx, |drafts, cx| drafts.show_scope(scope, window, cx));
                }
            })
            .is_ok()
    {
        _ = cx.update_window(handle.into(), |_, window, cx| then(view, window, cx));
        return;
    }
    if let Some(waiting) = &mut cx.global_mut::<Windows>().opening_drafts {
        if let Some(scope) = scope {
            waiting.push(Box::new(move |view, window, cx| {
                view.update(cx, |drafts, cx| drafts.show_scope(scope, window, cx));
            }));
        }
        waiting.push(Box::new(then));
        return;
    }

    let bounds = Bounds::centered(None, fit_to_display(size(px(1100.), px(720.)), cx), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(640.), px(400.))),
        // On macOS the traffic lights sit at the top of the sidebar, centered
        // in the 48px band of the pane headers.
        titlebar: Some(TitlebarOptions {
            traffic_light_position: Some(point(px(18.), px(16.))),
            ..TitleBar::title_bar_options()
        }),
        ..window_options()
    };
    cx.global_mut::<Windows>().opening_drafts = Some(vec![
        Box::new(|_, window, cx| warn_if_software_rendering(window, cx)),
        Box::new(then),
    ]);
    let task = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title("Dashtext");
        cx.new(|cx| DraftsWindow::new(scope, window, cx))
    });
    finish_opening(
        task,
        |windows, opened| {
            windows.drafts = opened;
            windows.opening_drafts.take()
        },
        |error, _| log::error!("could not open the drafts window: {error:#}"),
        cx,
    );
}

/// Received after the source drop window has finished handling the event.
pub fn append_to_capture(text: String, cx: &mut App) {
    open_capture_panel(cx, false, move |view, window, cx| {
        view.update(cx, |capture, cx| capture.append(&text, window, cx));
    });
}

/// Open a file in its own window. Dropping the result does not cancel it.
pub(crate) fn open_markdown(
    file: dashtext_core::markdown_file::MarkdownFile,
    cx: &mut App,
) -> Task<anyhow::Result<()>> {
    let recovery = match crate::paths::Paths::resolve() {
        Ok(paths) => paths.markdown_recovery(),
        Err(error) => return Task::ready(Err(error)),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            fit_to_display(size(px(800.), px(600.)), cx),
            cx,
        ))),
        window_min_size: Some(size(px(460.), px(240.))),
        // GPUI Component's custom close handler is Linux-only. Use native
        // decorations elsewhere so close always reaches on_window_should_close.
        ..if cfg!(target_os = "linux") {
            window_options()
        } else {
            WindowOptions::default()
        }
    };
    cx.global_mut::<Windows>().opening_files += 1;
    let task = gpui_kit::open_window(options, cx, |w, c| {
        c.new(|cx| crate::file_editor::FileEditor::new(file, recovery, w, cx))
    });
    let (tx, rx) = async_channel::bounded(1);
    cx.spawn(async move |cx| {
        let result = task.await;
        let result = cx.update(|cx| {
            let windows = cx.global_mut::<Windows>();
            windows.opening_files -= 1;
            let (handle, view) = result?;
            let handle = handle
                .downcast::<Root>()
                .ok_or_else(|| anyhow::anyhow!("missing file window"))?;
            windows.files.retain(|(_, view)| view.upgrade().is_some());
            windows.files.push((handle, view.downgrade()));
            Ok(())
        });
        // The window that asked may have closed since.
        _ = tx.try_send(result);
    })
    .detach();
    cx.spawn(async move |_| rx.recv().await?)
}

fn open_scratchpad(cx: &mut App) {
    if let Some((handle, view)) = cx.global::<Windows>().scratchpad.clone()
        && view.upgrade().is_some()
        && cx
            .update_window(handle.into(), |_, w, _| w.activate_window())
            .is_ok()
    {
        return;
    }
    if cx.global::<Windows>().opening_scratchpad.is_some() {
        return;
    }

    let pad = match Library::global(cx).update(cx, Library::scratchpad) {
        Ok(pad) => pad,
        Err(error) => {
            log::error!("could not open scratchpad: {error:#}");
            open_drafts(None, cx);
            return;
        }
    };
    let bounds = Bounds::centered(None, fit_to_display(size(px(680.), px(420.)), cx), cx);
    let options = WindowOptions {
        #[cfg(target_os = "linux")]
        app_id: Some(format!("{APP_ID}.scratchpad")),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(360.), px(200.))),
        kind: capture_window_kind(),
        is_minimizable: false,
        titlebar: None,
        app_owns_titlebar_drag: false,
        ..window_options()
    };
    cx.global_mut::<Windows>().opening_scratchpad = Some(Vec::new());
    let task = gpui_kit::open_window(options, cx, |w, c| c.new(|cx| Scratchpad::new(pad, w, cx)));
    finish_opening(
        task,
        |windows, opened| {
            windows.scratchpad = opened;
            windows.opening_scratchpad.take()
        },
        |error, cx| {
            log::error!("could not open scratchpad window: {error:#}");
            open_drafts(None, cx);
        },
        cx,
    );
}

pub fn open_capture(cx: &mut App) {
    open_capture_panel(cx, false, |_, _, _| {});
}

fn open_capture_panel(
    cx: &mut App,
    reviewing: bool,
    then: impl FnOnce(Entity<CaptureWindow>, &mut Window, &mut App) + 'static,
) {
    let live = cx.global::<Windows>().capture.clone();
    let live = live.and_then(|(handle, view)| Some((handle, view.upgrade()?)));
    if let Some((handle, view)) = live
        && cx
            .update_window(handle.into(), |_, window, cx| {
                window.activate_window();
                // A second launch may interrupt tag entry or a destination picker.
                // Keep its selection. Restore body focus only when focus was lost.
                if window.focused(cx).is_none() && !window.has_active_dialog(cx) {
                    view.update(cx, |view, cx| view.focus_input(window, cx));
                }
            })
            .is_ok()
    {
        _ = cx.update_window(handle.into(), |_, window, cx| then(view, window, cx));
        return;
    }
    if let Some(waiting) = &mut cx.global_mut::<Windows>().opening_capture {
        waiting.push(Box::new(then));
        return;
    }

    // Give an external edit room for the provider and side-by-side review.
    // Reusing an existing panel above preserves the user's window size.
    let initial = if reviewing {
        size(px(720.), px(560.))
    } else {
        size(px(560.), px(320.))
    };
    let bounds = Bounds::centered(None, initial, cx);
    let options = WindowOptions {
        // Let compositors float and center capture without affecting the inbox.
        #[cfg(target_os = "linux")]
        app_id: Some(format!("{APP_ID}.capture")),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(360.), px(200.))),
        kind: capture_window_kind(),
        is_minimizable: false,
        // A bare panel: no title bar, closed with Esc or its Close button.
        titlebar: None,
        app_owns_titlebar_drag: false,
        ..window_options()
    };
    cx.global_mut::<Windows>().opening_capture = Some(vec![Box::new(then)]);
    let task = gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title("Quick Capture");
        let view = cx.new(|cx| CaptureWindow::new(window, cx));
        let focus = view.focus_handle(cx);
        window.defer(cx, move |window, cx| {
            if window.focused(cx).is_none() {
                focus.focus(window, cx);
            }
        });
        view
    });
    finish_opening(
        task,
        |windows, opened| {
            windows.capture = opened;
            windows.opening_capture.take()
        },
        |error, _| log::error!("could not open the capture window: {error:#}"),
        cx,
    );
}

/// On macOS a pop-up is a floating panel that takes key focus without
/// activating the app, which suits quick capture. On X11 a pop-up is an
/// override-redirect window that window managers do not focus or move, so
/// Linux (and Windows) use an ordinary window.
fn capture_window_kind() -> WindowKind {
    if cfg!(target_os = "macos") {
        WindowKind::PopUp
    } else {
        WindowKind::Normal
    }
}

/// Explains the sluggishness when rendering falls back to a CPU "GPU" such as
/// llvmpipe (no GPU driver, or a VM), as Zed does. Every frame is then drawn
/// on the CPU, which no amount of app-side work can hide.
fn warn_if_software_rendering(window: &mut Window, cx: &mut App) {
    let Some(specs) = window.gpu_specs() else {
        return;
    };
    if !specs.is_software_emulated || std::env::var_os("DASHTEXT_ALLOW_EMULATED_GPU").is_some() {
        return;
    }
    log::warn!("rendering on a software GPU: {}", specs.device_name);
    window.push_notification(
        Notification::warning(format!(
            "Dashtext is drawing on the CPU ({}), so it will feel slow. Install a GPU driver \
             with Vulkan support for smooth rendering. Set DASHTEXT_ALLOW_EMULATED_GPU=1 to \
             hide this message.",
            specs.device_name
        ))
        .title("No GPU acceleration")
        .autohide(false),
        cx,
    );
}

/// Shrinks a preferred window size to leave a margin on small displays.
fn fit_to_display(preferred: Size<Pixels>, cx: &App) -> Size<Pixels> {
    let Some(display) = cx.primary_display() else {
        return preferred;
    };
    let available = display.bounds().size;
    size(
        preferred.width.min(available.width * 0.9),
        preferred.height.min(available.height * 0.9),
    )
}

fn window_options() -> WindowOptions {
    WindowOptions {
        app_id: Some(APP_ID.to_owned()),
        window_background: WindowBackgroundAppearance::Opaque,
        // Draw the title bar ourselves on Linux so it matches the app on
        // every compositor, including those without server-side decorations.
        window_decorations: cfg!(target_os = "linux").then_some(WindowDecorations::Client),
        ..TitleBar::window_options()
    }
}

#[cfg(test)]
mod tests {
    use dashtext_core::Scope;
    use gpui_kit::AppContext as _;
    use gpui_kit::Focusable as _;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::Windows;
    use super::open_capture;
    use crate::instance::Request;
    use crate::library::Library;
    use crate::test_support;

    #[gpui_kit::test]
    fn quit_protects_an_unsaved_file_even_after_another_file_closed(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &[]);
        let path = dir.path().join("note.md");
        std::fs::write(&path, "original").expect("note");
        cx.update(|cx| {
            super::init(cx);
            for _ in 0..2 {
                let file = dashtext_core::markdown_file::MarkdownFile::open(&path).expect("open");
                super::open_markdown(file, cx).detach();
            }
        });
        cx.run_until_parked();
        let files = cx.update(|cx| cx.global::<Windows>().files.clone());
        cx.update_window(files[0].0.into(), |_, window, cx| {
            window.press("secondary-w", cx);
        })
        .expect("close clean window");
        cx.run_until_parked();
        cx.update_window(files[1].0.into(), |_, window, cx| {
            window.input("changed", cx);
            window.press("secondary-q", cx);
        })
        .expect("attempt quit");
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
        assert!(cx.update(|cx| {
            files[1]
                .1
                .upgrade()
                .expect("file still open")
                .read(cx)
                .awaiting_discard()
        }));
        assert_eq!(std::fs::read_to_string(path).expect("original"), "original");
    }

    #[gpui_kit::test]
    fn clipboard_capture_preserves_unfinished_text_until_save(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        cx.update(|cx| {
            super::init(cx);
            cx.dispatch_action(&crate::commands::QuickCapture);
        });
        cx.run_until_parked();
        let capture = cx.update(|cx| cx.global::<Windows>().capture.as_ref().expect("capture").0);
        cx.update_window(capture.into(), |_, window, cx| {
            window.input("Unfinished", cx);
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("Addition".into()));
            window.dispatch_action(Box::new(crate::commands::CaptureClipboard), cx);
        })
        .expect("clipboard command");
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
        cx.update_window(capture.into(), |_, window, cx| {
            window.press("secondary-enter", cx);
        })
        .expect("save");
        cx.run_until_parked();
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Unfinished\n\nAddition"]
        );
    }

    #[gpui_kit::test]
    fn clipboard_review_selects_only_the_addition_after_activation(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        cx.update(|cx| {
            super::init(cx);
            cx.dispatch_action(&crate::commands::QuickCapture);
        });
        cx.run_until_parked();
        let capture = cx.update(|cx| cx.global::<Windows>().capture.as_ref().expect("capture").0);
        cx.update_window(capture.into(), |_, window, cx| {
            window.input("Déjà commencé 📝  ", cx);
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                "  βeta\n東京 🌏  \n".into(),
            ));
            window.dispatch_action(Box::new(crate::commands::CaptureClipboard), cx);
        })
        .expect("clipboard command");
        cx.run_until_parked();
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
        cx.update_window(capture.into(), |_, window, cx| {
            // Replacing the selection must leave the original and separator untouched.
            window.input("Revised", cx);
            window.press("secondary-enter", cx);
        })
        .expect("replace selected text and save");
        cx.run_until_parked();
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Déjà commencé 📝  \n\nRevised"]
        );
    }

    #[gpui_kit::test]
    fn mac_search_with_no_windows_focuses_library_and_reopen_reuses_it(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Original"]);
        cx.update(|cx| {
            cx.set_global(Windows::default());
            super::init_mac(cx);
            cx.dispatch_action(&crate::commands::FocusSearch);
        });
        cx.run_until_parked();
        let drafts = cx.update(|cx| cx.global::<Windows>().drafts.as_ref().expect("drafts").0);
        cx.update_window(drafts.into(), |_, window, cx| {
            window.input("needle", cx);
            window.press("secondary-w", cx);
        })
        .expect("search then close");
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.windows().is_empty()));
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["Original"]);
        cx.update(super::reopen);
        cx.run_until_parked();
        cx.update(super::reopen);
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    }

    #[gpui_kit::test]
    fn inbox_overrides_saved_scope_and_reuses_the_drafts_window(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Inbox item"]);
        cx.update(|cx| {
            cx.set_global(Windows::default());
            let library = Library::global(cx);
            let mut workspace = library.read(cx).default_workspace().expect("workspace");
            workspace.set_scope(Scope::Archive);
            library
                .read(cx)
                .save_workspace(&workspace)
                .expect("save workspace");
            super::handle(Request::Inbox, cx);
        });
        cx.run_until_parked();
        let scope = |cx: &mut gpui_kit::App| {
            Library::global(cx)
                .read(cx)
                .default_workspace()
                .expect("workspace")
                .scope()
        };
        assert_eq!(cx.update(scope), Scope::Inbox);
        cx.update(|cx| super::open_drafts(Some(Scope::Trash), cx));
        cx.run_until_parked();
        cx.update(|cx| super::handle(Request::Open, cx));
        assert_eq!(cx.update(scope), Scope::Trash);
        cx.update(|cx| super::handle(Request::Inbox, cx));
        cx.run_until_parked();
        assert_eq!(cx.update(scope), Scope::Inbox);
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    }

    #[gpui_kit::test]
    fn quit_with_a_failed_capture_stash_allows_retry(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &[]);
        cx.update(|cx| {
            super::init(cx);
            open_capture(cx);
        });
        cx.run_until_parked();
        let window = cx.update(|cx| cx.global::<Windows>().capture.as_ref().expect("capture").0);
        let db = rusqlite::Connection::open(dir.path().join("library.db")).expect("db");
        db.execute_batch(
            "CREATE TRIGGER fail BEFORE INSERT ON settings BEGIN SELECT RAISE(ABORT,'busy'); END;",
        )
        .expect("trigger");
        cx.update_window(window.into(), |_, window, cx| {
            window.input("pending", cx);
            window.press("secondary-q", cx);
        })
        .expect("capture");
        cx.run_until_parked();
        db.execute_batch("DROP TRIGGER fail").expect("retry");
        cx.update_window(window.into(), |_, window, cx| {
            window.press("secondary-enter", cx);
        })
        .expect("still open");
        cx.run_until_parked();
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["pending"]);
    }

    #[gpui_kit::test]
    fn external_ai_review_confirms_unfinished_capture_and_selects_only_new_text(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::component::WindowExt as _;
        let _library = test_support::init(cx, &[]);
        cx.update(|cx| {
            cx.set_global(Windows::default());
            super::handle(
                Request::Review {
                    text: "Private note".into(),
                    ai: false,
                },
                cx,
            );
        });
        cx.run_until_parked();
        let handle = cx.update(|cx| cx.global::<Windows>().capture.as_ref().expect("capture").0);
        for key in ["escape", "enter"] {
            cx.update(|cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("  Café 📝  ".into()));
                super::handle(Request::Clipboard { ai: true }, cx);
            });
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, w, c| {
                assert!(w.has_active_dialog(c));
                w.press(key, c);
            })
            .expect("confirmation");
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, w, c| {
                assert_eq!(w.has_active_dialog(c), key == "enter");
                if key == "enter" {
                    w.press("escape", c);
                }
            })
            .expect("instruction");
            cx.run_until_parked();
        }
        cx.update_window(handle.into(), |_, w, c| {
            assert!(!w.has_active_dialog(c));
            assert!(
                Library::global(c)
                    .read(c)
                    .setting("assist.server")
                    .is_none()
            );
            w.input("Edited", c);
            w.press("secondary-enter", c);
        })
        .expect("save");
        cx.run_until_parked();
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["Private note\n\nEdited"]
        );
    }

    #[gpui_kit::test]
    fn reviewed_text_requires_confirmation_before_appending(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;
        let _library = test_support::init(cx, &[]);
        cx.update(|cx| {
            cx.set_global(Windows::default());
            super::handle(
                Request::Review {
                    text: "  First  ".into(),
                    ai: false,
                },
                cx,
            );
        });
        cx.run_until_parked();
        let handle = cx.update(|cx| cx.global::<Windows>().capture.as_ref().expect("capture").0);
        for (text, key) in [("Discard", "escape"), ("café  \nnext  \n", "enter")] {
            cx.update(|cx| {
                super::handle(
                    Request::Review {
                        text: text.into(),
                        ai: false,
                    },
                    cx,
                );
            });
            cx.run_until_parked();
            assert_eq!(cx.update(|cx| cx.windows().len()), 1);
            cx.update_window(handle.into(), |_, w, c| {
                assert!(w.has_active_dialog(c));
                w.press(key, c);
            })
            .expect("review");
            cx.run_until_parked();
            assert!(test_support::contents(cx, Scope::Inbox).is_empty());
        }
        cx.update_window(handle.into(), |_, w, c| {
            assert!(!w.has_active_dialog(c));
            w.press("secondary-enter", c);
        })
        .expect("save");
        cx.run_until_parked();
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["  First  \n\ncafé  \nnext  \n"]
        );
    }

    #[gpui_kit::test]
    fn file_drop_appends_to_unfinished_capture_and_waits_for_review(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("note.md");
        std::fs::write(&path, "# café  ").expect("markdown");
        cx.update(|cx| {
            cx.set_global(Windows::default());
            open_capture(cx);
        });
        cx.run_until_parked();
        let window = cx.update(|cx| cx.global::<Windows>().capture.as_ref().expect("capture").0);
        cx.update_window(window.into(), |_, window, cx| {
            window.input("First", cx);
            let paths = gpui_kit::ExternalPaths([path].into_iter().collect());
            crate::capture::drop_files::receive(&paths, window, cx);
        })
        .expect("drop");
        cx.run_until_parked();
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
        cx.update_window(window.into(), |_, window, cx| {
            window.press("secondary-enter", cx);
        })
        .expect("save");
        cx.run_until_parked();
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["First\n\n# café  "]
        );
    }

    #[gpui_kit::test]
    fn requests_that_arrive_while_a_window_opens_share_it(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Item"]);
        cx.update(|cx| {
            super::init(cx);
            for _ in 0..2 {
                super::handle(Request::Capture, cx);
                super::handle(Request::Open, cx);
            }
            super::handle(
                Request::Review {
                    text: "Kept".into(),
                    ai: false,
                },
                cx,
            );
            super::open_drafts(Some(Scope::Archive), cx);
        });
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 2);
        let (capture, scope) = cx.update(|cx| {
            let workspace = Library::global(cx).read(cx).default_workspace();
            let capture = cx.global::<Windows>().capture.as_ref().expect("capture").0;
            (capture, workspace.expect("workspace").scope())
        });
        assert_eq!(scope, Scope::Archive);
        cx.update_window(capture.into(), |_, w, c| w.press("secondary-enter", c))
            .expect("save");
        cx.run_until_parked();
        assert!(test_support::contents(cx, Scope::Inbox).contains(&"Kept".to_string()));
    }

    #[cfg(not(target_os = "macos"))]
    #[gpui_kit::test]
    fn closing_the_last_window_waits_for_one_that_is_opening(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        cx.update(|cx| {
            super::init(cx);
            open_capture(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let capture = cx.global::<Windows>().capture.as_ref().expect("capture").0;
            super::open_drafts(None, cx);
            cx.update_window(capture.into(), |_, w, _| w.remove_window())
                .expect("close");
            assert!(cx.global::<Windows>().opening());
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(!cx.global::<Windows>().opening());
            assert_eq!(cx.windows().len(), 1);
        });
    }

    // Reopen via the same request path used by an external desktop shortcut.
    fn capture_keys(cx: &mut TestAppContext, keys: &[&str]) {
        cx.update(|cx| {
            cx.set_global(Windows::default());
            open_capture(cx);
        });
        cx.run_until_parked();
        let window = cx.update(|cx| cx.global::<Windows>().capture.as_ref().expect("capture").0);
        for &key in keys {
            if key == "reopen" {
                cx.update(|cx| super::handle(Request::Capture, cx));
            } else {
                cx.update_window(window.into(), |_, window, cx| {
                    if let Some(text) = key.strip_prefix("text:") {
                        window.input(text, cx);
                    } else {
                        window.press(key, cx);
                    }
                })
                .expect("capture");
            }
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn repeated_capture_preserves_tag_input_and_selection(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        capture_keys(
            cx,
            &[
                "text:note",
                "secondary-shift-t",
                "text:travel",
                "secondary-a",
                "reopen",
                "text:work",
                "secondary-enter",
            ],
        );
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["note"]);
        assert_eq!(
            cx.update(|cx| Library::global(cx).read(cx).tags().expect("tags")),
            ["work"]
        );
    }

    #[gpui_kit::test]
    fn repeated_capture_keeps_the_destination_picker_focused(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &["Original", "Other"]);
        capture_keys(
            cx,
            &[
                "text:Intro",
                "secondary-shift-p",
                "reopen",
                "text:Orig",
                "enter",
            ],
        );
        assert!(test_support::contents(cx, Scope::Inbox).contains(&"Intro\nOriginal".to_string()));
    }

    #[gpui_kit::test]
    fn repeated_capture_refocuses_the_same_text(cx: &mut TestAppContext) {
        let _library = test_support::init(cx, &[]);
        cx.update(|cx| {
            cx.set_global(Windows::default());
            super::handle(Request::Capture, cx);
        });
        cx.run_until_parked();
        let (window, body) = cx.update(|cx| {
            let (window, view) = cx.global::<Windows>().capture.as_ref().expect("capture");
            (
                *window,
                view.upgrade().expect("live panel").focus_handle(cx),
            )
        });
        cx.update_window(window.into(), |_, window, _| {
            assert!(body.is_focused(window));
        })
        .expect("initial body focus");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.input("First", cx);
            window.blur(cx);
        })
        .expect("capture window is open");
        cx.run_until_parked();

        // A shortcut can be followed immediately by typing, before idle tasks run.
        cx.update(|cx| super::handle(Request::Capture, cx));
        cx.update_window(window.into(), |_, window, _| {
            assert!(body.is_focused(window));
        })
        .expect("restored body focus");
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
        cx.update_window(window.into(), |_, window, cx| {
            window.input(" and second", cx);
            window.press("secondary-enter", cx);
        })
        .expect("original capture window is still open");
        cx.run_until_parked();
        assert_eq!(
            test_support::contents(cx, Scope::Inbox),
            ["First and second"]
        );
    }
}
