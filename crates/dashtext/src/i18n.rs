//! UI text only. Storage, action identifiers and command output stay locale-independent.
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::LazyLock;

use gpui_kit::App;
use gpui_kit::Global;

type Catalog = HashMap<String, String>;

macro_rules! catalog {
    ($code:literal) => {{
        static DATA: LazyLock<Catalog> = LazyLock::new(|| {
            serde_json::from_str(include_str!(concat!("i18n/", $code, ".json"))).unwrap_or_default()
        });
        &*DATA
    }};
}

// The remaining Omarchy locales currently cover navigation and capture.
static SHORTCUTS: LazyLock<HashMap<String, Catalog>> =
    LazyLock::new(|| serde_json::from_str(include_str!("i18n/shortcuts.json")).unwrap_or_default());

fn catalog_for(language: &str) -> Option<&'static Catalog> {
    match language {
        "de" => Some(catalog!("de")),
        "es" => Some(catalog!("es")),
        "fr" => Some(catalog!("fr")),
        _ => SHORTCUTS.get(language),
    }
}

// GPUI builds the UI and menus on the application thread. Immutable embedded
// catalogs let menu builders borrow labels without leaking on language changes.
thread_local! {
    static CURRENT: Cell<&'static str> = const {Cell::new("en")};
}

pub struct Language;
impl Global for Language {}

pub fn tr(english: &'static str) -> &'static str {
    CURRENT.with(|lang| {
        catalog_for(lang.get())
            .and_then(|catalog| catalog.get(english))
            .map_or_else(
                || match english {
                    "Archive folder" => "Archive",
                    _ => english,
                },
                String::as_str,
            )
    })
}

pub fn current() -> &'static str {
    CURRENT.get()
}

pub fn count_label(count: usize, one: &'static str, many: &'static str) -> String {
    let singular = count == 1 || (count == 0 && current() == "fr");
    tr(if singular { one } else { many }).replace("%1", &count.to_string())
}

fn supported(raw: &str) -> &'static str {
    let locale = raw
        .trim()
        .split('.')
        .next()
        .unwrap_or_default()
        .replace('_', "-");
    let language = locale.split('-').next().unwrap_or_default();
    for candidate in [locale.as_str(), language] {
        if let Some(code) = ["de", "es", "fr"]
            .into_iter()
            .chain(SHORTCUTS.keys().map(String::as_str))
            .find(|code| code.eq_ignore_ascii_case(candidate))
        {
            return code;
        }
    }
    "en"
}

fn apply(code: &'static str, cx: &mut App) {
    if CURRENT.with(|current| current.replace(code)) != code {
        gpui_kit::component::set_locale(code);
        cx.set_global(Language);
        cx.refresh_windows();
    }
}

pub fn init(cx: &mut App) {
    cx.set_global(Language);
    #[cfg(target_os = "linux")]
    if let Some(dirs) = directories::BaseDirs::new() {
        let path = std::env::var_os("OMARCHY_LANGUAGE_FILE")
            .filter(|name| !name.is_empty())
            .map_or_else(
                || dirs.config_dir().join("omarchy/language"),
                std::path::PathBuf::from,
            );
        if let Some(dir) = path.parent().filter(|dir| dir.is_dir()) {
            if let Err(e) = watch(dir, &path, cx) {
                log::warn!("Cannot follow Omarchy language changes: {e}");
            }
            apply(read(&path), cx);
            return;
        }
    }
    #[cfg(any(target_os = "macos", windows))]
    let language = sys_locale::get_locale().as_deref().map_or("en", supported);
    #[cfg(not(any(target_os = "macos", windows)))]
    let language = supported("en");
    apply(language, cx);
}

#[cfg(target_os = "linux")]
fn read(path: &std::path::Path) -> &'static str {
    supported(&std::fs::read_to_string(path).unwrap_or_default())
}

#[cfg(target_os = "linux")]
fn watch(dir: &std::path::Path, path: &std::path::Path, cx: &mut App) -> notify::Result<()> {
    use notify::Watcher as _;
    let language_file = path.to_owned();
    let (sender, events) = async_channel::bounded(1);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && (event.kind.is_modify() || event.kind.is_create() || event.kind.is_remove())
            && event.paths.contains(&language_file)
        {
            _ = sender.try_send(());
        }
    })?;
    // Watch the containing directory so atomic replacement keeps working.
    watcher.watch(dir, notify::RecursiveMode::NonRecursive)?;
    let path = path.to_owned();
    cx.spawn(async move |cx| {
        let _watcher = watcher;
        while events.recv().await.is_ok() {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            _ = events.try_recv();
            let language = read(&path);
            cx.update(|cx| apply(language, cx));
        }
    })
    .detach();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_labels_keep_placeholders_and_fallback() {
        let english = catalog!("en");
        assert!(english.contains_key("Save to Inbox"));
        for (key, label) in english {
            assert_eq!(tr(key), label);
        }
        for language in ["de", "fr", "es"] {
            let messages = catalog_for(language).expect("embedded catalog");
            assert_eq!(messages.len(), english.len());
            for key in english.keys() {
                let value = messages.get(key).expect("missing label");
                assert!(!value.trim().is_empty());
                assert_eq!(
                    key.matches("%1").count(),
                    value.matches("%1").count(),
                    "{language}: {key}"
                );
            }
        }
        assert_eq!(supported("es-MX\n"), "es");
        assert_eq!(supported("fr_CA.UTF-8"), "fr");
        assert_eq!(supported("unknown"), "en");
        assert_eq!(supported("PT_br.UTF-8"), "pt-BR");
        assert_eq!(supported("zh-tw"), "zh-TW");
        assert_eq!(supported("ar"), "ar");
        assert_eq!(SHORTCUTS.len(), 46);
        for catalog in SHORTCUTS.values() {
            for label in [
                "Keyboard shortcuts",
                "Search commands or keys…",
                "Tags",
                "Save",
                "Inbox",
            ] {
                assert!(catalog.get(label).is_some_and(|s| !s.trim().is_empty()));
            }
        }
        CURRENT.with(|lang| {
            let previous = lang.replace("de");
            assert_eq!(tr("Inbox"), "Eingang");
            assert_eq!(tr("Not yet translated"), "Not yet translated");
            assert_eq!(count_label(2, "%1 word", "%1 words"), "2 Wörter");
            lang.set("fr");
            assert_eq!(count_label(0, "%1 word", "%1 words"), "0 mot");
            lang.set(previous);
        });
    }
}
