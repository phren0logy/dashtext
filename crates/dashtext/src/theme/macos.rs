//! Keep GPUI's native `.SystemUIFont` and the user's editor font choice.
//! Read `AppKit` colors only on the GUI thread, outside render.
use gpui_kit::App;
use gpui_kit::Hsla;
use gpui_kit::Rgba;
use gpui_kit::base::Root;
use gpui_kit::component::Theme;
use objc2_app_kit::NSColor;
use objc2_app_kit::NSColorSpace;
use objc2_app_kit::NSWorkspace;

pub(super) fn motion_disabled() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

pub(super) fn observe_activation(cx: &App) {
    // Changing accessibility settings need not change light/dark appearance.
    // Recheck when returning from System Settings without polling.
    cx.observe_new::<Root>(|_, window, cx| {
        if let Some(window) = window {
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    super::sync_motion(cx);
                    apply_accent(cx);
                }
            })
            .detach();
        }
    })
    .detach();
}

#[allow(clippy::cast_possible_truncation)] // AppKit returns CGFloat, GPUI stores f32.
pub(super) fn apply_accent(cx: &mut App) {
    let Some(color) =
        NSColor::controlAccentColor().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
    else {
        return;
    };
    let accent = Hsla::from(Rgba {
        r: color.redComponent() as f32,
        g: color.greenComponent() as f32,
        b: color.blueComponent() as f32,
        a: 1.,
    });
    // Keep button and text contrast pairs intact, even for yellow accents.
    let selection = accent.opacity(0.25);
    let theme = Theme::global(cx);
    if theme.ring != accent || theme.selection != selection {
        Theme::update(cx, |theme| {
            theme.ring = accent;
            theme.selection = selection;
        });
    }
}
