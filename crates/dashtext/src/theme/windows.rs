//! Honor the Windows accessibility palette before applying a personal accent.
use gpui_kit::App;
use gpui_kit::Hsla;
use gpui_kit::component::Theme;
use windows::UI::Color;
use windows::UI::ViewManagement::AccessibilitySettings;
use windows::UI::ViewManagement::UIColorType;
use windows::UI::ViewManagement::UIElementType;
use windows::UI::ViewManagement::UISettings;

pub(super) fn motion_disabled() -> bool {
    matches!(
        UISettings::new().and_then(|ui| ui.AnimationsEnabled()),
        Ok(false)
    )
}

fn color(value: Color) -> Hsla {
    gpui_kit::rgb(u32::from_be_bytes([0, value.R, value.G, value.B])).into()
}

pub(super) fn apply(cx: &mut App) {
    let Ok(ui) = UISettings::new() else { return };
    let contrast = AccessibilitySettings::new()
        .and_then(|s| s.HighContrast())
        .unwrap_or(false);
    Theme::update(cx, |theme| {
        theme.font_family = "Segoe UI".into();
        if !contrast {
            let role = if theme.is_dark() {
                UIColorType::AccentLight2
            } else {
                UIColorType::AccentDark1
            };
            if let Ok(accent) = ui.GetColorValue(role) {
                theme.primary = color(accent);
                theme.ring = theme.primary;
            }
            return;
        }
        // Respect custom contrast schemes, including light backgrounds.
        let get = |role| ui.UIElementColor(role).map(color);
        let (Ok(bg), Ok(fg), Ok(mark), Ok(text)) = (
            get(UIElementType::Window),
            get(UIElementType::WindowText),
            get(UIElementType::Highlight),
            get(UIElementType::HighlightText),
        ) else {
            return;
        };
        theme.background = bg;
        theme.foreground = fg;
        theme.sidebar = bg;
        theme.sidebar_foreground = fg;
        theme.title_bar = bg;
        theme.status_bar = bg;
        theme.popover = bg;
        theme.popover_foreground = fg;
        theme.muted = bg;
        theme.muted_foreground = fg;
        theme.list_even = bg;
        theme.list_active = bg;
        theme.list_active_border = mark;
        theme.input = fg;
        theme.border = fg;
        theme.caret = fg;
        theme.ring = mark;
        theme.primary = mark;
        theme.primary_foreground = text;
        theme.button_primary = mark;
        theme.button_primary_foreground = text;
        theme.sidebar_accent = mark;
        theme.sidebar_accent_foreground = text;
    });
}
