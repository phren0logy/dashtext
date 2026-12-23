//! Follow the system appearance unless Omarchy supplies a Dashtext palette.

use gpui_kit::App;
use gpui_kit::Window;
use gpui_kit::component::Theme;

#[cfg(windows)]
mod windows;

pub fn sans(cx: &App) -> gpui_kit::SharedString {
    #[cfg(target_os = "linux")]
    if let Some(defaults) = cx.try_global::<omarchy::SystemThemes>() {
        return defaults.ui.clone();
    }
    Theme::global(cx).font_family.clone()
}
pub fn sync_motion(cx: &mut App) {
    let reduced = crate::preferences::Preferences::current(cx).reduce_motion;
    #[cfg(target_os = "linux")]
    let reduced = reduced || omarchy::motion_disabled();
    #[cfg(windows)]
    let reduced = reduced || windows::motion_disabled();
    #[cfg(target_os = "macos")]
    let reduced = reduced || macos::motion_disabled();
    cx.set_reduce_motion(reduced);
}

pub fn init(cx: &mut App) {
    sync_motion(cx);
    apply_preference(None, cx);
    #[cfg(target_os = "macos")]
    macos::observe_activation(cx);
    #[cfg(target_os = "linux")]
    omarchy::init(cx);
}

pub fn sync_system_appearance(window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "linux")]
    if cx.has_global::<omarchy::SystemThemes>() {
        return;
    }
    #[cfg(target_os = "macos")]
    sync_motion(cx);
    apply_preference(Some(window), cx);
}

fn apply_preference(window: Option<&mut Window>, cx: &mut App) {
    use gpui_kit::component::ThemeMode;
    match crate::preferences::Preferences::current(cx).appearance {
        1 => Theme::change(ThemeMode::Light, window, cx),
        2 => Theme::change(ThemeMode::Dark, window, cx),
        _ => Theme::sync_system_appearance(window, cx),
    }
    #[cfg(target_os = "macos")]
    macos::apply_accent(cx);
    #[cfg(windows)]
    windows::apply(cx);
}

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
mod desktop;
#[cfg(target_os = "linux")]
mod palette;

#[cfg(target_os = "linux")]
mod omarchy {
    use std::fs;
    use std::io::ErrorKind;
    use std::path::Path;
    use std::process::Command;
    use std::rc::Rc;
    use std::time::Duration;

    use anyhow::Context as _;
    use anyhow::ensure;
    use directories::BaseDirs;
    use gpui_kit::App;
    use gpui_kit::AppContext as _;
    use gpui_kit::Global;
    use gpui_kit::SharedString;
    use gpui_kit::Task;
    use gpui_kit::component::Theme;
    use gpui_kit::component::ThemeConfig;
    use gpui_kit::component::highlighter::HighlightTheme;
    use gpui_kit::component::try_parse_color;
    use notify::Event;
    use notify::RecursiveMode;
    use notify::Watcher as _;

    use super::desktop;

    // Applying a palette registers it for its mode. Save both defaults so
    // removing the integration also restores subsequent light/dark switches.
    pub(super) struct SystemThemes {
        light: Rc<ThemeConfig>,
        dark: Rc<ThemeConfig>,
        pub(super) ui: SharedString,
        mono: SharedString,
        metrics: desktop::Metrics,
        font_lookup: Task<()>,
    }

    impl Global for SystemThemes {}

    pub(super) fn motion_disabled() -> bool {
        let Some(dirs) = BaseDirs::new() else {
            return false;
        };
        let toggles = dirs.home_dir().join(".local/state/omarchy/toggles");
        let software = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|signature| {
            dirs.runtime_dir().is_some_and(|root| {
                root.join("hypr")
                    .join(signature)
                    .join("omarchy-software-rendering")
                    .is_file()
            })
        });
        animations_off(&toggles, software)
    }

    fn animations_off(toggles: &Path, software: bool) -> bool {
        toggles.join("hypr/no-animations.lua").is_file()
            || (software && !toggles.join("animations-without-gpu").is_file())
    }

    pub(super) fn init(cx: &mut App) {
        let Some(dirs) = BaseDirs::new() else { return };
        // Omarchy uses this exact path even with a custom XDG_STATE_HOME.
        let current = dirs.home_dir().join(".local/state/omarchy/current");
        if !current.is_dir() {
            return;
        }
        let path = current.join("theme/dashtext.json");
        let shell = dirs.home_dir().join(".config/omarchy/shell.toml");
        if let Err(error) = watch(
            &current,
            &shell,
            &path,
            &dirs.home_dir().join(".config/fontconfig"),
            cx,
        ) {
            log::warn!("could not watch Omarchy theme: {error}");
        }
        reload(&path, &shell, cx);
    }

    fn watch(
        current: &Path,
        shell: &Path,
        path: &Path,
        fonts: &Path,
        cx: &mut App,
    ) -> notify::Result<()> {
        // Omarchy builds next-theme/ and moves it to theme/. A watch on
        // theme/ itself would disappear on the very first switch.
        let toggles = current.with_file_name("toggles");
        let targets = [
            toggles.clone(),
            toggles.join("hypr/no-animations.lua"),
            toggles.join("animations-without-gpu"),
            toggles.join("hypr"),
            current.join("theme"),
            current.join("theme.generation"),
            path.to_owned(),
            path.with_file_name("colors.toml"),
            path.with_file_name("shell.toml"),
            shell.to_owned(),
            fonts.join("fonts.conf"),
        ];
        let (sender, changes) = async_channel::bounded(1);
        let mut watcher = notify::RecommendedWatcher::new(
            move |event: notify::Result<Event>| {
                match event {
                    Ok(event)
                        if (event.kind.is_create()
                            || event.kind.is_modify()
                            || event.kind.is_remove())
                            && event.paths.iter().any(|p| targets.contains(p)) =>
                    {
                        // A pending notification already reads the latest palette.
                        _ = sender.try_send(());
                    }
                    Ok(_) => {}
                    Err(error) => log::warn!("Omarchy theme watcher: {error}"),
                }
            },
            notify::Config::default().with_follow_symlinks(false),
        )?;
        watcher.watch(current, RecursiveMode::Recursive)?;
        // A fresh install may only create toggles/ on the first switch.
        if let Some(root) = current.parent() {
            _ = watcher.watch(root, RecursiveMode::NonRecursive);
        }
        let mut watching_toggles =
            toggles.is_dir() && watcher.watch(&toggles, RecursiveMode::Recursive).is_ok();
        if fonts.is_dir()
            && let Err(error) = watcher.watch(fonts, RecursiveMode::NonRecursive)
        {
            log::warn!("could not watch Omarchy fonts: {error}");
        }
        if let Some(dir) = shell.parent()
            && dir.is_dir()
            && let Err(error) = watcher.watch(dir, RecursiveMode::NonRecursive)
        {
            log::warn!("could not watch Omarchy text size: {error}");
        }
        let shell = shell.to_owned();
        let path = path.to_owned();
        cx.spawn(async move |cx| {
            while changes.recv().await.is_ok() {
                // Collapse the remove, rename and generation marker into one refresh.
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                _ = changes.try_recv();
                if !toggles.is_dir() {
                    watching_toggles = false;
                } else if !watching_toggles {
                    watching_toggles = watcher.watch(&toggles, RecursiveMode::Recursive).is_ok();
                }
                cx.update(|cx| {
                    super::sync_motion(cx);
                    reload(&path, &shell, cx);
                });
            }
        })
        .detach();
        Ok(())
    }

    // Omarchy's font command resolves the first fontconfig monospace alias.
    // GPUI requires an installed family, even when fallbacks are configured.
    fn font_names() -> Option<String> {
        let output = Command::new("fc-match")
            .args(["monospace", "-f", "%{family}"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout).ok()
    }

    // Retain only the current task. Replacing or removing the palette cancels
    // any pending result, so an old lookup cannot undo a later desktop change.
    fn follow_font(cx: &mut App) {
        let names = cx.background_spawn(async { font_names() });
        let task = cx.spawn(async move |cx| {
            let Some(names) = names.await else { return };
            cx.update(|cx| {
                if let Some(font) = monospace(&names, cx)
                    && (Theme::global(cx).mono_font_family != font
                        || Theme::global(cx).font_family != font)
                {
                    Theme::update(cx, |theme| {
                        theme.font_family = font.clone();
                        theme.mono_font_family = font;
                    });
                }
            });
        });
        cx.global_mut::<SystemThemes>().font_lookup = task;
    }

    fn monospace(names: &str, cx: &App) -> Option<SharedString> {
        let installed = cx.text_system().all_font_names();
        names
            .split(',')
            .map(str::trim)
            .find(|name| installed.iter().any(|item| item == name))
            .map(SharedString::from)
    }

    fn load(path: &Path) -> anyhow::Result<Option<ThemeConfig>> {
        match fs::read(path) {
            Ok(bytes) => return parse(&bytes).map(Some),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let colors = path.with_file_name("colors.toml");
        match fs::read_to_string(&colors) {
            Ok(source) => super::palette::render(&source)
                .and_then(config)
                .map(Some)
                .with_context(|| format!("invalid {}", colors.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn reload(path: &Path, shell: &Path, cx: &mut App) {
        match load(path) {
            Ok(Some(mut config)) => {
                if !cx.has_global::<SystemThemes>() {
                    let theme = Theme::global(cx);
                    cx.set_global(SystemThemes {
                        light: Rc::clone(&theme.light_theme),
                        dark: Rc::clone(&theme.dark_theme),
                        ui: theme.font_family.clone(),
                        mono: theme.mono_font_family.clone(),
                        metrics: desktop::Metrics::capture(theme),
                        font_lookup: Task::ready(()),
                    });
                }
                config.mono_font_family = Some(Theme::global(cx).mono_font_family.clone());
                follow_font(cx);
                let scale = desktop::scale(shell, &path.with_file_name("shell.toml"));
                let metrics = cx.global::<SystemThemes>().metrics;
                let radius = desktop::Radius::current(cx);
                Theme::update(cx, |theme| {
                    theme.apply_config(&Rc::new(config));
                    metrics.apply(theme, scale, radius);
                });
            }
            Ok(None) => {
                if cx.has_global::<SystemThemes>() {
                    let defaults = cx.remove_global::<SystemThemes>();
                    let theme = Theme::global_mut(cx);
                    theme.light_theme = defaults.light;
                    theme.dark_theme = defaults.dark;
                    theme.font_family = defaults.ui;
                    theme.mono_font_family = defaults.mono;
                    defaults.metrics.restore(theme);
                    super::apply_preference(None, cx);
                }
            }
            Err(error) => log::warn!("could not load Omarchy theme: {error:#}"),
        }
    }

    fn parse(bytes: &[u8]) -> anyhow::Result<ThemeConfig> {
        config(serde_json::from_slice(bytes)?)
    }

    fn config(mut value: serde_json::Value) -> anyhow::Result<ThemeConfig> {
        let colors = value["colors"].as_object().context("missing colors")?;
        for key in ["background", "foreground", "primary.background"] {
            ensure!(colors.contains_key(key), "missing {key}");
        }
        // GPUI silently substitutes defaults for invalid colors. Reject the
        // whole palette instead, including any unexpanded template tokens.
        for (key, value) in colors {
            let hex = value
                .as_str()
                .and_then(|color| color.strip_prefix('#'))
                .with_context(|| format!("invalid {key}"))?;
            ensure!(
                hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid {key}"
            );
        }
        // GPUI keeps the previous syntax colors when highlight is absent.
        // Start with the matching mode and use Omarchy's accent for headings.
        let mode: gpui_kit::component::ThemeMode = serde_json::from_value(value["mode"].clone())?;
        let base = if mode.is_dark() {
            HighlightTheme::default_dark()
        } else {
            HighlightTheme::default_light()
        };
        let mut highlight = base.style.clone();
        let color = |key: &str| {
            colors
                .get(key)
                .and_then(|v| v.as_str())
                .and_then(|v| try_parse_color(v).ok())
        };
        highlight.editor_background = color("background");
        highlight.editor_foreground = color("foreground");
        highlight.editor_gutter_background = color("background");
        highlight.editor_active_line = color("muted.background");
        highlight.editor_line_number = color("muted.foreground");
        highlight.editor_active_line_number = color("primary.background");
        highlight.editor_invisible = color("input.border");
        let syntax = &mut highlight.syntax;
        macro_rules! tint {
            ($key:literal, $($field:ident),+) => {
                if let Some(value) = colors.get($key) {
                    $(syntax.$field = Some(serde_json::from_value(serde_json::json!({"color": value}))?);)+
                }
            };
        }
        tint!(
            "primary.background",
            link_text,
            punctuation_list_marker,
            function
        );
        tint!("base.cyan", link_uri, type_, constructor);
        tint!("base.green", text_code_span, text_literal, string);
        tint!("base.magenta", keyword, tag, boolean);
        tint!("base.yellow", number, constant, attribute);
        tint!(
            "muted.foreground",
            comment,
            comment_doc,
            punctuation,
            punctuation_bracket,
            punctuation_delimiter
        );
        tint!("foreground", variable, property, operator);
        syntax.title = Some(serde_json::from_value(serde_json::json!({
            "color": colors["primary.background"], "font_weight": 700
        }))?);
        let mut theme = ThemeConfig::default();
        theme.name = "Omarchy".into();
        theme.mode = mode;
        theme.highlight = Some(highlight);
        theme.colors = serde_json::from_value(value["colors"].take())?;
        Ok(theme)
    }

    #[cfg(test)]
    mod tests {
        use gpui_kit::TestAppContext;
        use gpui_kit::component::ThemeMode;

        use super::*;

        #[test]
        fn motion_follows_omarchy_and_software_rendering_override() {
            let dir = tempfile::tempdir().expect("temp dir");
            let toggles = dir.path();
            assert!(!animations_off(toggles, false));
            assert!(animations_off(toggles, true));
            std::fs::write(toggles.join("animations-without-gpu"), "").expect("allow animation");
            assert!(!animations_off(toggles, true));
            std::fs::create_dir(toggles.join("hypr")).expect("hypr toggles");
            std::fs::write(toggles.join("hypr/no-animations.lua"), "").expect("disable animation");
            assert!(animations_off(toggles, true));
            assert!(animations_off(toggles, false));
        }

        fn palette(mode: &str) -> String {
            let template = include_str!("../../../resources/omarchy/dashtext.json.tpl");
            let mut rendered = template.replace("{{ mode }}", mode);
            while let Some((_, rest)) = rendered.split_once("{{ ") {
                let (token, _) = rest.split_once(" }}").expect("complete color token");
                rendered = rendered.replace(&format!("{{{{ {token} }}}}"), "#123456");
            }
            rendered
        }

        #[test]
        fn native_colors_follow_the_template_and_yield_to_a_custom_palette() {
            let dir = tempfile::tempdir().expect("temp");
            let custom = dir.path().join("dashtext.json");
            let native = dir.path().join("colors.toml");
            let source = r##"
mode = "dark"
background = "#000000"
foreground = "#ffffff" # comment
accent = "#1144ff"
selection = "#002233"
red = "#aa0000"
green = "#00aa00"
blue = "#0000aa"
magenta = "#aa00aa"
cyan = "#00aaaa"
yellow = "#aaaa00"
"##;
            assert!(load(&custom).expect("no theme").is_none());
            fs::write(&native, source).expect("colors");
            let theme = load(&custom).expect("parse").expect("theme");
            assert_eq!(theme.mode, ThemeMode::Dark);
            assert_eq!(theme.colors.border.as_deref(), Some("#2e2e2e"));
            assert_eq!(theme.colors.primary.as_deref(), Some("#1144ff"));
            assert_eq!(theme.colors.list_active.as_deref(), Some("#002233"));
            fs::write(&custom, palette("light")).expect("override");
            assert_eq!(
                load(&custom).expect("override").expect("theme").mode,
                ThemeMode::Light
            );
            fs::remove_file(&custom).expect("remove override");
            assert_eq!(
                load(&custom).expect("fallback").expect("theme").mode,
                ThemeMode::Dark
            );
            for bad in [
                String::new(),
                source.replace("#1144ff", "bad"),
                source.replace("#00aa00", "invalid"),
            ] {
                fs::write(&native, bad).expect("malformed colors");
                assert!(load(&custom).is_err());
            }
        }

        #[test]
        fn rejects_incomplete_palettes() {
            assert!(parse(b"{}").is_err());
            assert!(parse(palette("unknown").as_bytes()).is_err());
            let invalid = palette("light").replacen("#123456", "{{ background }}", 1);
            assert!(parse(invalid.as_bytes()).is_err());
        }

        #[test]
        fn uses_the_palette_in_the_editor_and_window_chrome() {
            let rendered = include_str!("../../../resources/omarchy/dashtext.json.tpl")
                .replace("{{ selection }}", "#283950")
                .replace("{{ green }}", "#88ce88")
                .replace("{{ accent }}", "#5088ee")
                .replace("{{ mode }}", "dark");
            let mut json: serde_json::Value = serde_json::from_str(&rendered).expect("template");
            for color in json["colors"].as_object_mut().expect("colors").values_mut() {
                if color.as_str().is_some_and(|s| s.starts_with("{{")) {
                    *color = "#122333".into();
                }
            }
            let theme = parse(json.to_string().as_bytes()).expect("palette");
            let style = theme.highlight.expect("syntax");
            assert_eq!(style.editor_background, try_parse_color("#122333").ok());
            for (name, hex) in [("link_text", "#5088ee"), ("text.code.span", "#88ce88")] {
                assert_eq!(
                    style.syntax.style(name).and_then(|s| s.color),
                    try_parse_color(hex).ok()
                );
            }
            assert_eq!(theme.colors.selection.as_deref(), Some("#283950"));
            assert_eq!(theme.colors.sidebar_accent, theme.colors.selection);
            assert_eq!(theme.colors.list_active, theme.colors.selection);
            assert_eq!(theme.colors.title_bar, theme.colors.status_bar);
        }

        #[gpui_kit::test]
        fn switches_modes_and_restores_system_defaults(cx: &mut TestAppContext) {
            let dir = tempfile::tempdir().expect("temp dir");
            let path = dir.path().join("dashtext.json");
            let shell = dir.path().join("user.toml");
            cx.update(|cx| {
                gpui_kit::init(cx);
                cx.set_global(desktop::Radius::default());
                let original = Theme::global(cx);
                let initial_sizes = (
                    original.font_size,
                    original.mono_font_size,
                    original.radius,
                    original.radius_lg,
                );
                fs::write(&shell, "[font]\nbase-size = 18").expect("shell settings");
                let light = Rc::clone(&original.light_theme);
                let dark = Rc::clone(&original.dark_theme);
                for mode in ["dark", "light"] {
                    fs::write(&path, palette(mode)).expect("write theme");
                    reload(&path, &shell, cx);
                    let theme = Theme::global(cx);
                    assert_eq!(theme.is_dark(), mode == "dark");
                    assert_eq!(theme.font_size, initial_sizes.0 * 1.5);
                    assert_eq!(theme.mono_font_size, initial_sizes.1 * 1.5);
                    assert_eq!(theme.radius, gpui_kit::Pixels::default());
                    assert_eq!(theme.radius_lg, gpui_kit::Pixels::default());
                    assert_eq!(theme.highlight_theme.appearance, theme.mode);
                    assert_eq!(
                        theme
                            .highlight_theme
                            .style
                            .syntax
                            .style("title")
                            .and_then(|style| style.color),
                        Some(theme.primary)
                    );
                    assert_eq!(
                        theme.background,
                        gpui_kit::Hsla::from(gpui_kit::rgb(0x0012_3456))
                    );
                }
                fs::write(&path, b"{}").expect("write invalid theme");
                reload(&path, &shell, cx);
                assert_eq!(Theme::global(cx).mode, ThemeMode::Light);
                assert!(cx.has_global::<SystemThemes>());
                fs::remove_file(&path).expect("remove theme");
                reload(&path, &shell, cx);
                let theme = Theme::global(cx);
                assert_eq!(
                    (
                        theme.font_size,
                        theme.mono_font_size,
                        theme.radius,
                        theme.radius_lg
                    ),
                    initial_sizes
                );
                assert!(Rc::ptr_eq(&theme.light_theme, &light));
                assert!(Rc::ptr_eq(&theme.dark_theme, &dark));
            });
        }
    }
}
