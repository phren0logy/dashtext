//! Destination preferences belong to this device, never to an action.
use std::cell::Cell;

use gpui_kit::component::Selectable as _;

use super::client::Server;
use super::*;

const DEFAULT_URL: &str = "http://127.0.0.1:11434/v1";
const PROVIDERS: [&str; 6] = [
    "server",
    "cli:codex",
    "cli:claude",
    "cli:llm",
    "cli:aichat",
    "cli:custom",
];

pub(super) struct Provider {
    selected: Cell<&'static str>,
    url: Entity<InputState>,
    model: Entity<InputState>,
    cli_model: Entity<InputState>,
    executable: Entity<InputState>,
}

fn restore(value: &str) -> Option<Server> {
    #[derive(serde::Deserialize)]
    struct Legacy {
        port: u16,
        model: String,
    }
    serde_json::from_str(value).ok().or_else(|| {
        let legacy: Legacy = serde_json::from_str(value).ok()?;
        Some(Server {
            url: format!("http://127.0.0.1:{}/v1", legacy.port),
            model: legacy.model,
        })
    })
}

impl Provider {
    pub(super) fn new(value: Option<&str>, w: &mut Window, c: &mut App) -> Self {
        let saved = value.and_then(restore).unwrap_or_else(|| Server {
            url: DEFAULT_URL.into(),
            model: String::new(),
        });
        let selected = PROVIDERS
            .into_iter()
            .find(|name| *name == saved.url)
            .unwrap_or("server");
        let server = selected == "server";
        let custom = selected == "cli:custom";
        Self {
            selected: Cell::new(selected),
            url: tools::field(
                if server { &saved.url } else { DEFAULT_URL },
                tr("Server URL"),
                w,
                c,
            ),
            model: tools::field(
                if server { &saved.model } else { "" },
                tr("Model name"),
                w,
                c,
            ),
            cli_model: tools::field(
                if server || custom { "" } else { &saved.model },
                tr("Model (optional)"),
                w,
                c,
            ),
            executable: tools::field(
                if custom { &saved.model } else { "" },
                tr("Absolute path to executable"),
                w,
                c,
            ),
        }
    }

    pub(super) fn read(&self, c: &App) -> anyhow::Result<Server> {
        let selected = self.selected.get();
        let url = if selected == "server" {
            let url = self.url.read(c).value().trim().to_owned();
            ensure!(
                !url.starts_with("cli:"),
                "{}",
                tr("Enter a model and a valid local or Tailscale server URL.")
            );
            url
        } else {
            selected.to_owned()
        };
        let field = match selected {
            "server" => &self.model,
            "cli:custom" => &self.executable,
            _ => &self.cli_model,
        };
        Ok(Server {
            url,
            model: field.read(c).value().trim().to_owned(),
        })
    }
}

impl Form {
    fn choose(&self, name: &'static str, w: &mut Window, c: &mut App) {
        if self.provider.selected.replace(name) != name {
            self.provider
                .cli_model
                .update(c, |f, c| f.set_value("", w, c));
            self.prompt.focus_handle(c).focus(w, c);
            w.refresh();
        }
    }

    pub(super) fn provider_key(
        &self,
        event: &gpui_kit::KeyDownEvent,
        w: &mut Window,
        c: &mut App,
    ) -> bool {
        let key = &event.keystroke;
        if event.prefer_character_input || key.key != "f6" || key.modifiers.modified() {
            return false;
        }
        w.prevent_default();
        c.stop_propagation();
        if !event.is_held {
            let mut names = PROVIDERS.into_iter().cycle();
            names.find(|name| *name == self.provider.selected.get());
            if let Some(name) = names.next() {
                self.choose(name, w, c);
            }
        }
        true
    }

    pub(super) fn provider_fields(self: &Rc<Self>) -> gpui_kit::Div {
        if flatpak() {
            return gpui_kit::div().child(tr("AI editing requires a native installation."));
        }
        let selected = self.provider.selected.get();
        let mut row = h_flex().flex_wrap().gap_1().child(tr("F6 Provider"));
        for (name, label) in PROVIDERS.into_iter().zip([
            tr("Server"),
            "Codex",
            "Claude Code",
            "LLM",
            "AIChat",
            tr("Custom"),
        ]) {
            let form = Rc::clone(self);
            row = row.child(
                Button::new(name)
                    .small()
                    .selected(selected == name)
                    .label(label)
                    .on_click(move |_, w, c| form.choose(name, w, c)),
            );
        }
        let fields = v_flex().gap_1().child(row);
        let (fields, notice) = match selected {
            "server" => (
                fields
                    .child(Input::new(&self.provider.url).aria_label(tr("Server URL")))
                    .child(Input::new(&self.provider.model).aria_label(tr("Model name"))),
                tr(
                    "Generate sends the text and instruction to this local or Tailscale server. It may forward them.",
                ),
            ),
            "cli:custom" => (
                fields.child(
                    Input::new(&self.provider.executable)
                        .aria_label(tr("Absolute path to executable")),
                ),
                tr(
                    "Generate runs this program with your permissions. It can read files or send text elsewhere.",
                ),
            ),
            _ => (
                fields
                    .child(Input::new(&self.provider.cli_model).aria_label(tr("Model (optional)"))),
                tr(
                    "Generate uses the installed CLI and its account. It may read files, log text or send it to a cloud provider.",
                ),
            ),
        };
        fields.child(gpui_kit::div().text_sm().child(notice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remembers_urls_and_reads_old_ports() {
        let old = restore(r#"{"port":9876,"model":"test"}"#).expect("old settings");
        assert_eq!(old.url, "http://127.0.0.1:9876/v1");
        assert_eq!(old.model, "test");
        let cli = restore(r#"{"url":"cli:llm","model":""}"#).expect("cli");
        assert_eq!(cli.url, "cli:llm");
        assert!(restore("{}").is_none());
    }
}
