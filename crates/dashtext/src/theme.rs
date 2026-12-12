//! Follow the system appearance unless Omarchy supplies a Dashtext palette.

use gpui_kit::App;
use gpui_kit::Window;
use gpui_kit::component::Theme;

pub fn init(cx: &mut App) {
    apply_preference(None, cx);
    #[cfg(target_os = "linux")]
    omarchy::init(cx);
}

pub fn sync_system_appearance(window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "linux")]
    if cx.has_global::<omarchy::SystemThemes>() {
        return;
    }
    apply_preference(Some(window), cx);
}

fn apply_preference(window: Option<&mut Window>, cx: &mut App) {
    use gpui_kit::component::ThemeMode;
    match crate::preferences::Preferences::current(cx).appearance {
        1 => Theme::change(ThemeMode::Light, window, cx),
        2 => Theme::change(ThemeMode::Dark, window, cx),
        _ => Theme::sync_system_appearance(window, cx),
    }
}

#[cfg(target_os = "linux")]
mod omarchy {
    use std::fs;
    use std::io::ErrorKind;
    use std::path::Path;
    use std::rc::Rc;

    use anyhow::Context as _;
    use anyhow::ensure;
    use directories::BaseDirs;
    use gpui_kit::App;
    use gpui_kit::Global;
    use gpui_kit::component::Theme;
    use gpui_kit::component::ThemeConfig;
    use gpui_kit::component::highlighter::HighlightTheme;
    use notify::Event;
    use notify::RecursiveMode;
    use notify::Watcher as _;

    // Applying a palette registers it for its mode. Save both defaults so
    // removing the integration also restores subsequent light/dark switches.
    pub(super) struct SystemThemes {
        light: Rc<ThemeConfig>,
        dark: Rc<ThemeConfig>,
    }

    impl Global for SystemThemes {}

    pub(super) fn init(cx: &mut App) {
        let Some(dirs) = BaseDirs::new() else { return };
        // Omarchy uses this exact path even with a custom XDG_STATE_HOME.
        let current = dirs.home_dir().join(".local/state/omarchy/current");
        if !current.is_dir() {
            return;
        }
        let path = current.join("theme/dashtext.json");
        if let Err(error) = watch(&current, &path, cx) {
            log::warn!("could not watch Omarchy theme: {error}");
        }
        reload(&path, cx);
    }

    fn watch(current: &Path, path: &Path, cx: &mut App) -> notify::Result<()> {
        // Omarchy builds next-theme/ and moves it to theme/. A watch on
        // theme/ itself would disappear on the very first switch.
        let theme = current.join("theme");
        let (sender, changes) = async_channel::bounded(1);
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            match event {
                Ok(event)
                    if (event.kind.is_create() || event.kind.is_modify())
                        && event.paths.first() == Some(&theme) =>
                {
                    // A pending notification already reads the latest palette.
                    _ = sender.try_send(());
                }
                Ok(_) => {}
                Err(error) => log::warn!("Omarchy theme watcher: {error}"),
            }
        })?;
        watcher.watch(current, RecursiveMode::NonRecursive)?;
        let path = path.to_owned();
        cx.spawn(async move |cx| {
            let _watcher = watcher;
            while changes.recv().await.is_ok() {
                cx.update(|cx| reload(&path, cx));
            }
        })
        .detach();
        Ok(())
    }

    fn reload(path: &Path, cx: &mut App) {
        match fs::read(path) {
            Ok(bytes) => match parse(&bytes) {
                Ok(config) => {
                    if !cx.has_global::<SystemThemes>() {
                        let theme = Theme::global(cx);
                        cx.set_global(SystemThemes {
                            light: Rc::clone(&theme.light_theme),
                            dark: Rc::clone(&theme.dark_theme),
                        });
                    }
                    Theme::update(cx, |theme| theme.apply_config(&Rc::new(config)));
                }
                Err(error) => log::warn!("invalid {}: {error}", path.display()),
            },
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if cx.has_global::<SystemThemes>() {
                    let defaults = cx.remove_global::<SystemThemes>();
                    let theme = Theme::global_mut(cx);
                    theme.light_theme = defaults.light;
                    theme.dark_theme = defaults.dark;
                    super::apply_preference(None, cx);
                }
            }
            Err(error) => log::warn!("could not read {}: {error}", path.display()),
        }
    }

    fn parse(bytes: &[u8]) -> anyhow::Result<ThemeConfig> {
        let mut value: serde_json::Value = serde_json::from_slice(bytes)?;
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
        highlight.syntax.title = Some(serde_json::from_value(serde_json::json!({
            "color": colors["primary.background"], "font_weight": 700
        }))?);
        Ok(ThemeConfig {
            name: "Omarchy".into(),
            mode,
            highlight: Some(highlight),
            colors: serde_json::from_value(value["colors"].take())?,
            ..ThemeConfig::default()
        })
    }

    #[cfg(test)]
    mod tests {
        use gpui_kit::TestAppContext;
        use gpui_kit::component::ThemeMode;

        use super::*;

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
        fn rejects_incomplete_palettes() {
            assert!(parse(b"{}").is_err());
            assert!(parse(palette("unknown").as_bytes()).is_err());
            let invalid = palette("light").replacen("#123456", "{{ background }}", 1);
            assert!(parse(invalid.as_bytes()).is_err());
        }

        #[gpui_kit::test]
        fn switches_modes_and_restores_system_defaults(cx: &mut TestAppContext) {
            let dir = tempfile::tempdir().expect("temp dir");
            let path = dir.path().join("dashtext.json");
            cx.update(|cx| {
                gpui_kit::init(cx);
                let original = Theme::global(cx);
                let light = Rc::clone(&original.light_theme);
                let dark = Rc::clone(&original.dark_theme);
                for mode in ["dark", "light"] {
                    fs::write(&path, palette(mode)).expect("write theme");
                    reload(&path, cx);
                    let theme = Theme::global(cx);
                    assert_eq!(theme.is_dark(), mode == "dark");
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
                reload(&path, cx);
                assert_eq!(Theme::global(cx).mode, ThemeMode::Light);
                assert!(cx.has_global::<SystemThemes>());
                fs::remove_file(&path).expect("remove theme");
                reload(&path, cx);
                let theme = Theme::global(cx);
                assert!(Rc::ptr_eq(&theme.light_theme, &light));
                assert!(Rc::ptr_eq(&theme.dark_theme, &dark));
            });
        }
    }
}
