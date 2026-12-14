//! Destination preferences belong to this device, never to an action.
mod models;
use std::cell::Cell;

use gpui_kit::component::Selectable as _;

use super::client::Server;
use super::*;

fn labels() -> [&'static str; 6] {
    [
        tr("Server"),
        "Codex",
        "Claude Code",
        "LLM",
        "AIChat",
        tr("Custom"),
    ]
}

const DEFAULT_URL: &str = "http://127.0.0.1:11434/v1";
pub(super) const PROVIDERS: [&str; 6] = [
    "server",
    "cli:codex",
    "cli:claude",
    "cli:llm",
    "cli:aichat",
    "cli:custom",
];

pub(super) struct Provider {
    installed: RefCell<Option<Vec<(&'static str, PathBuf)>>>,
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
            installed: RefCell::default(),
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

    pub(super) fn failure(&self) -> &'static str {
        match self.selected.get() {
            "server" => tr("No complete reply. Check the provider and model, then try again."),
            "cli:custom" => tr("Check the executable path and permissions, then try again."),
            _ => tr("Check the CLI installation, sign-in and model, then try again."),
        }
    }

    pub(super) fn destination(&self, c: &App) -> String {
        match self.selected.get() {
            "server" => self.url.read(c).value().trim().to_owned(),
            "cli:custom" => self.executable.read(c).value().trim().to_owned(),
            selected => PROVIDERS
                .into_iter()
                .zip(labels())
                .find_map(|(key, label)| (key == selected).then_some(label))
                .unwrap_or_default()
                .to_owned(),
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
    pub(super) fn detect_clis(self: &Rc<Self>, w: &mut Window, c: &mut App) {
        if flatpak() || self.provider.installed.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        w.spawn(c, async move |cx| {
            let installed = cx.background_spawn(async { cli::installed() }).await;
            _ = cx.update(|w, _| {
                if let Some(form) = weak.upgrade() {
                    form.provider.installed.replace(Some(installed));
                    w.refresh();
                }
            });
        })
        .detach();
    }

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
        self: &Rc<Self>,
        event: &gpui_kit::KeyDownEvent,
        w: &mut Window,
        c: &mut App,
    ) -> bool {
        let key = &event.keystroke;
        let test = key.key == "f7" && !flatpak();
        if event.prefer_character_input || (!test && key.key != "f6") || key.modifiers.modified() {
            return false;
        }
        w.prevent_default();
        c.stop_propagation();
        if !event.is_held && test {
            self.test_provider(w, c);
        } else if !event.is_held {
            let mut names = PROVIDERS.into_iter().cycle();
            names.find(|name| *name == self.provider.selected.get());
            if let Some(name) = names.next() {
                self.choose(name, w, c);
            }
        }
        true
    }

    fn test_provider(self: &Rc<Self>, w: &mut Window, c: &mut App) {
        if !matches!(self.provider.selected.get(), "server" | "cli:custom") {
            self.provider.installed.take();
            self.detect_clis(w, c);
        }
        self.provider.test(w, c);
    }

    pub(super) fn provider_fields(self: &Rc<Self>) -> gpui_kit::Div {
        if flatpak() {
            return gpui_kit::div().child(tr("AI editing requires a native installation."));
        }
        let selected = self.provider.selected.get();
        let installed = self.provider.installed.borrow();
        let mut row = h_flex().flex_wrap().gap_1().child(tr("F6 Provider"));
        for (name, label) in PROVIDERS.into_iter().zip(labels()) {
            let label = if installed
                .as_ref()
                .is_some_and(|names| names.iter().any(|(key, _)| *key == name))
            {
                format!("{label} ✓")
            } else {
                label.to_owned()
            };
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
        let test = Button::new("test-models")
            .small()
            .label(format!(
                "{}  F7",
                if selected == "server" {
                    tr("Test and list models")
                } else {
                    tr("Test CLI")
                }
            ))
            .on_click({
                let form = Rc::clone(self);
                move |_, w, c| form.test_provider(w, c)
            });
        let (fields, notice) = match selected {
            "server" => (
                fields
                    .child(Input::new(&self.provider.url).aria_label(tr("Server URL")))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Input::new(&self.provider.model).aria_label(tr("Model name")))
                            .child(test),
                    ),
                tr(
                    "Generate sends the text and instruction to this local or Tailscale server. It may forward them.",
                ),
            ),
            "cli:custom" => (
                fields.child(
                    h_flex()
                        .gap_2()
                        .child(
                            Input::new(&self.provider.executable)
                                .aria_label(tr("Absolute path to executable")),
                        )
                        .child(test),
                ),
                tr(
                    "Generate runs this program with your permissions. It can read files or send text elsewhere.",
                ),
            ),
            _ => (
                fields.child(
                    h_flex()
                        .gap_2()
                        .child(
                            Input::new(&self.provider.cli_model).aria_label(tr("Model (optional)")),
                        )
                        .child(test),
                ),
                tr(
                    "Generate uses the installed CLI and its account. It may read files, log text or send it to a cloud provider.",
                ),
            ),
        };
        let location = installed.as_ref().and_then(|names| {
            if matches!(selected, "server" | "cli:custom") {
                return None;
            }
            Some(names.iter().find(|(key, _)| *key == selected).map_or_else(
                || tr("CLI not found. Install it on PATH or choose another provider.").to_owned(),
                |(_, path)| path.display().to_string(),
            ))
        });
        fields
            .children(location.map(|text| gpui_kit::div().text_sm().truncate().child(text)))
            .children((selected != "server").then(|| {
                gpui_kit::div().text_sm().child(tr(
                    "Test CLI sends a fixed prompt without your text. It may use account credits.",
                ))
            }))
            .child(gpui_kit::div().text_sm().child(notice))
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
