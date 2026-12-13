//! Persisted desktop preferences. Missing fields inherit the original behavior.
use gpui_kit::App;
use gpui_kit::Global;
use serde::Deserialize;
use serde::Serialize;

use crate::library::Library;

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Preferences {
    pub appearance: usize,
    pub font: usize,
    pub typeface: usize,
    pub spacing: usize,
    pub resident: bool,
    pub writing_width: usize,
    pub reduce_motion: bool,
    pub tag_source: usize,
    pub disable_backups: bool,
    pub away_minutes: u32,
}

impl Global for Preferences {}

impl Preferences {
    pub fn load(cx: &mut App) {
        let prefs = Library::global(cx)
            .read(cx)
            .setting("preferences")
            .and_then(|json| serde_json::from_str::<Self>(&json).ok())
            .unwrap_or_default();
        cx.set_global(prefs);
    }
    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    pub fn save(self, cx: &mut App) -> anyhow::Result<()> {
        Library::global(cx)
            .read(cx)
            .set_setting("preferences", &serde_json::to_string(&self)?)?;
        cx.set_global(self);
        crate::theme::sync_motion(cx);
        cx.refresh_windows();
        Ok(())
    }
}
