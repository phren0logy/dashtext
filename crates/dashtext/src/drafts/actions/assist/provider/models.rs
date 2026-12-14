//! Clicking Test or pressing F7 opens a chooser, without a generation request.
use super::*;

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
        if flatpak() || self.selected.get() != "server" {
            return;
        }
        let url = self.url.read(c).value().trim().to_owned();
        let (cancel, rx) = async_channel::bounded(1);
        let state = Models {
            input: self.model.clone(),
            names: Vec::new(),
            selected: None,
            message: tr("Checking server…"),
            _cancel: cancel,
        };
        let list = c.new(|cx| ListState::new(state, w, cx));
        let weak = list.downgrade();
        let focus = list.focus_handle(c);
        w.open_dialog(c, move |dialog, _, _| {
            dialog
                .title(tr("Choose a model"))
                .child(List::new(&list).h_48())
                .on_ok(|_, _, _| false)
        });
        focus.focus(w, c);
        w.spawn(c, async move |cx| {
            let result = cx
                .background_spawn(async move { client::models(&url, &rx) })
                .await;
            _ = cx.update(|w, c| {
                _ = weak.update(c, |list, c| {
                    let state = list.delegate_mut();
                    match result {
                        Ok(names) if !names.is_empty() => {
                            let current = state.input.read(c).value();
                            let row = names.iter()
                                .position(|name| name == current.as_str())
                                .unwrap_or_default();
                            state.names = names;
                            list.set_selected_index(Some(IndexPath::new(row)), w, c);
                            list.scroll_to_selected_item(w, c);
                        }
                        Ok(_) => state.message = tr(
                            "Server connected. No models listed. Enter a model name manually.",
                        ),
                        Err(_) => state.message = tr(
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
        gpui_kit::div().p_3().child(self.message)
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
