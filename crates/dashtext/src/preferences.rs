//! Persisted desktop preferences. Missing fields inherit the defaults.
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
    #[cfg(windows)]
    pub capture_shortcut: usize,
    pub writing_checks: WritingChecks,
    pub writing_width: usize,
    pub reduce_motion: bool,
    pub tag_source: usize,
    pub draft_suggestions: DraftSuggestions,
    pub disable_backups: bool,
    pub away_minutes: u32,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum DraftSuggestions {
    #[default]
    // Keep the 0.8.1 settings format. Heddly controls provider selection.
    #[serde(rename = "Local")]
    Heddly,
    Off,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum WritingChecks {
    #[default]
    OnDemand,
    Always,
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_suggestions_preserve_existing_choices() {
        let mut prefs: Preferences =
            serde_json::from_str(r#"{"tag_source":0}"#).expect("older settings");
        assert!(prefs.draft_suggestions == DraftSuggestions::Heddly);
        let previous: Preferences =
            serde_json::from_str(r#"{"draft_suggestions":"Local","resident":true}"#)
                .expect("0.8.1 preferences");
        assert!(previous.resident && previous.draft_suggestions == DraftSuggestions::Heddly);
        prefs.draft_suggestions = DraftSuggestions::Off;
        let saved = serde_json::to_string(&prefs).expect("serialize");
        assert!(
            serde_json::from_str::<Preferences>(&saved)
                .expect("restore")
                .draft_suggestions
                == DraftSuggestions::Off
        );
    }
}
