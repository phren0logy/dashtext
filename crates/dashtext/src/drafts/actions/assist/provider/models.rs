//! F7 checks only the selected destination. Closing the dialog cancels the check.
use super::*;

enum Check {
    Catalogue(anyhow::Result<Vec<String>>),
    Cli(Result<(), cli::CheckError>),
}

fn cli_message(result: &Result<(), cli::CheckError>, custom: bool) -> &'static str {
    use cli::CheckError;
    match result {
        Ok(()) => tr("CLI replied successfully."),
        Err(CheckError::Missing) => {
            tr("CLI not found. Install it on PATH or choose another provider.")
        }
        Err(CheckError::Start) => tr("Check the executable path and permissions, then try again."),
        Err(CheckError::Timeout) => tr("CLI timed out. Check your connection and try again."),
        Err(CheckError::Unexpected) => {
            tr("Unexpected CLI reply. Check that the command returns plain text.")
        }
        Err(CheckError::Failed) if custom => {
            tr("Run the program in a terminal and check that it accepts text on stdin.")
        }
        Err(CheckError::Failed) => {
            tr("Run the CLI in a terminal to check sign-in and model access.")
        }
    }
}

struct Models {
    input: Entity<InputState>,
    names: Vec<String>,
    selected: Option<IndexPath>,
    message: &'static str,
    // Releasing the dialog cancels the lookup and invalidates the weak handle.
    _cancel: async_channel::Sender<()>,
}

impl Provider {
    pub(super) fn test(&self, w: &mut Window, c: &mut App) {
        if flatpak() {
            return;
        }
        let server = match self.read(c) {
            Ok(server) => server,
            Err(error) => {
                w.push_notification(Notification::error(error.to_string()), c);
                return;
            }
        };
        let catalogue = self.selected.get() == "server";
        let custom = self.selected.get() == "cli:custom";
        if !catalogue && let Err(error) = cli::validate(&server.url, &server.model) {
            w.push_notification(Notification::error(error.to_string()), c);
            return;
        }
        let title = if catalogue {
            tr("Choose a model").to_owned()
        } else {
            format!("{} · {}", tr("Test CLI"), self.destination(c))
        };
        let (cancel, rx) = async_channel::bounded(1);
        let state = Models {
            input: self.model.clone(),
            names: Vec::new(),
            selected: None,
            message: if catalogue {
                tr("Checking server…")
            } else {
                tr("Checking CLI…")
            },
            _cancel: cancel,
        };
        let list = c.new(|cx| ListState::new(state, w, cx));
        let weak = list.downgrade();
        let focus = list.focus_handle(c);
        w.show_dialog(c, move |dialog, _, _| {
            dialog
                .title(title.clone())
                .child(List::new(&list).h_48())
                .on_ok(|_, _, _| false)
        });
        focus.focus(w, c);
        w.spawn(c, async move |cx| {
            let result = cx
                .background_spawn(async move {
                    if catalogue {
                        Check::Catalogue(client::models(&server.url, &rx))
                    } else {
                        Check::Cli(cli::check(&server, &rx))
                    }
                })
                .await;
            _ = cx.update(|w, c| {
                _ = weak.update(c, |list, c| {
                    let state = list.delegate_mut();
                    match result {
                        Check::Cli(status) => state.message = cli_message(&status, custom),
                        Check::Catalogue(Ok(names)) if !names.is_empty() => {
                            let current = state.input.read(c).value();
                            let row = names.iter()
                                .position(|name| name == current.as_str())
                                .unwrap_or_default();
                            state.names = names;
                            list.set_selected_index(Some(IndexPath::new(row)), w, c);
                            list.scroll_to_selected_item(w, c);
                        }
                        Check::Catalogue(Ok(_)) => state.message = tr(
                            "Server connected. No models listed. Enter a model name manually.",
                        ),
                        Check::Catalogue(Err(_)) => state.message = tr(
                            "Check the server URL and connection, or enter a model name manually.",
                        ),
                    }
                    c.notify();
                });
            });
        })
        .detach();
    }
}

impl ListDelegate for Models {
    type Item = ListItem;
    fn items_count(&self, _: usize, _: &App) -> usize {
        self.names.len()
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> impl gpui_kit::IntoElement {
        gpui_kit::component::live_region::LiveRegion::new("models-status", self.message).p_3()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let name = SharedString::from(self.names.get(ix.row)?.clone());
        Some(
            ListItem::new(name.clone())
                .py_2()
                .accessibility_label(name.clone())
                .child(gpui_kit::div().truncate().child(name)),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }

    fn confirm(&mut self, _: bool, w: &mut Window, c: &mut Context<ListState<Self>>) {
        if let Some(name) = self.selected.and_then(|ix| self.names.get(ix.row)) {
            self.input
                .update(c, |input, c| input.set_value(name.clone(), w, c));
            w.close_dialog(c);
        }
    }
}
