//! A single explicit request, scoped to the current selection or draft.
mod client;
mod save;
use std::cell::RefCell;
use std::rc::Rc;

use client::Request;
use client::Server;
use gpui_kit::Entity;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::IndentInline;
use gpui_kit::component::input::Input;
use gpui_kit::component::input::InputState;
use gpui_kit::component::input::OutdentInline;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::input::TextareaState;
use gpui_kit::component::v_flex;
pub(crate) use save::SAVE_AS_KEY;

use super::*;
use crate::drafts::tools;
use crate::library::Library;

const SETTING: &str = "assist.server";
struct Form {
    prompt: Entity<TextareaState>,
    script: RefCell<Option<Script>>,
    model: Entity<InputState>,
    port: Entity<InputState>,
    source: Snapshot,
    owner: WeakEntity<DraftsWindow>,
    waiting_focus: gpui_kit::FocusHandle,
    pending: RefCell<Option<async_channel::Sender<()>>>,
}

pub(in crate::drafts) fn open(this: &DraftsWindow, w: &mut Window, c: &mut Context<DraftsWindow>) {
    let Some(source) = snapshot(this, w, c) else {
        return;
    };
    show(None, source, c.weak_entity(), w, c);
}

pub(super) fn open_script(
    script: Script,
    source: Snapshot,
    owner: WeakEntity<DraftsWindow>,
    w: &mut Window,
    c: &mut App,
) {
    show(Some(script), source, owner, w, c);
}

fn show(
    script: Option<Script>,
    source: Snapshot,
    owner: WeakEntity<DraftsWindow>,
    w: &mut Window,
    c: &mut App,
) {
    let server: Server = Library::global(c)
        .read(c)
        .setting(SETTING)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Server {
            model: String::new(),
            port: 11434,
        });
    let instruction = script
        .as_ref()
        .and_then(|s| s.action.as_ref())
        .and_then(automation::Action::instruction)
        .unwrap_or_default();
    let prompt = c.new(|cx| {
        TextareaState::new(w, cx)
            .soft_wrap(true)
            .auto_grow(2, 5)
            .submit_on_enter(true)
            .placeholder(tr("How should this text change?"))
            .default_value(instruction.to_owned())
    });
    let focus = prompt.focus_handle(c);
    let form = Rc::new(Form {
        prompt,
        model: tools::field(&server.model, tr("Model name"), w, c),
        port: tools::field(&server.port.to_string(), tr("Port"), w, c),
        source,
        owner,
        script: RefCell::new(script),
        waiting_focus: c.focus_handle(),
        pending: RefCell::new(None),
    });
    w.open_dialog(c, move |dialog, w, _| {
        let form = Rc::clone(&form);
        let waiting = form.pending.borrow().is_some();
        let mut title = tr("Edit with AI…").to_owned();
        if let Some(script) = form.script.borrow().as_ref() {
            title.push_str(" · ");
            title.push_str(&script.name);
        }
        let dialog = dialog
            .title(title)
            .w(w.rem_size() * 36.)
            .max_w(w.viewport_size().width * 0.94);
        if waiting {
            return dialog
                .child(
                    gpui_kit::div()
                        .track_focus(&form.waiting_focus)
                        .child(tr("Waiting for the model…")),
                )
                .footer(
                    Button::new("stop")
                        .label(format!("{}  Esc", tr("Cancel")))
                        .on_click({
                            let form = Rc::clone(&form);
                            move |_, w, c| {
                                form.pending.take();
                                w.close_dialog(c);
                            }
                        }),
                )
                .on_close(move |_, _, _| {
                    form.pending.take();
                })
                .on_ok(|_, _, _| false);
        }
        dialog
            .child(form.fields())
            .footer(tools::buttons(tr("Generate")))
            .on_ok(move |_, w, c| {
                if let Err(err) = form.submit(w, c) {
                    w.push_notification(Notification::error(err.to_string()), c);
                }
                false
            })
    });
    focus.focus(w, c);
}

impl Form {
    fn range(&self) -> std::ops::Range<usize> {
        if self.source.selection.is_empty() {
            0..self.source.draft.content().len()
        } else {
            self.source.selection.clone()
        }
    }

    fn fields(self: &Rc<Self>) -> gpui_kit::Div {
        let mut presets = h_flex().flex_wrap().gap_1();
        for (label, instruction) in automation::ai_presets().into_iter().take(3) {
            let field = self.prompt.clone();
            presets = presets.child(Button::new(label).small().label(label).on_click(
                move |_, w, c| {
                    field.update(c, |f, c| f.set_value(instruction, w, c));
                    field.focus_handle(c).focus(w, c);
                },
            ));
        }
        let scope = if self.source.selection.is_empty() {
            tr("Whole draft")
        } else {
            tr("Selected text")
        };
        let size = tr("%1 bytes").replace("%1", &self.range().len().to_string());
        let form = Rc::clone(self);
        let notice = if flatpak() {
            tr("Flatpak can’t reach a model server on the host.")
        } else {
            tr(
                "Generate sends the text and instruction to this server. It may forward them. Dashtext remembers the model and port.",
            )
        };
        v_flex()
            .gap_2()
            .child(format!("{scope} · {size}"))
            // Keep Tab for navigation, even when the instruction spans several lines.
            .child(
                gpui_kit::div()
                    .capture_action(|_: &IndentInline, w, c| {
                        c.stop_propagation();
                        w.focus_next(c);
                    })
                    .capture_action(|_: &OutdentInline, w, c| {
                        c.stop_propagation();
                        w.focus_prev(c);
                    })
                    .child(Textarea::new(&self.prompt)),
            )
            .child(presets)
            .child(self.save_buttons())
            .child(
                h_flex()
                    .gap_2()
                    .child("127.0.0.1")
                    .child(Input::new(&self.port).aria_label(tr("Port")))
                    .child(Input::new(&self.model).aria_label(tr("Model name"))),
            )
            .child(gpui_kit::div().text_sm().child(notice))
            .capture_key_down(move |event, w, c| form.save_shortcut(event, w, c))
    }

    fn submit(self: &Rc<Self>, w: &mut Window, c: &mut App) -> anyhow::Result<()> {
        if self.pending.borrow().is_some() {
            return Ok(());
        }
        ensure!(
            !flatpak(),
            "{}",
            tr("Flatpak can’t reach a model server on the host.")
        );
        let server = Server {
            port: self
                .port
                .read(c)
                .value()
                .trim()
                .parse()
                .context(tr("Enter a model and a valid local port."))?,
            model: self.model.read(c).value().trim().to_owned(),
        };
        let request = Request {
            server,
            instruction: self.prompt.read(c).value().trim().to_owned(),
            source: self
                .source
                .draft
                .content()
                .get(self.range())
                .context("invalid selection")?
                .to_owned(),
        };
        request.validate()?;
        Library::global(c)
            .read(c)
            .set_setting(SETTING, &serde_json::to_string(&request.server)?)?;
        let (tx, rx) = async_channel::bounded(1);
        self.pending.replace(Some(tx));
        let weak = Rc::downgrade(self);
        self.waiting_focus.focus(w, c);
        w.refresh();
        w.spawn(c, async move |cx| {
            let result = cx.background_spawn(async move { request.run(&rx) }).await;
            _ = cx.update(|w, c| {
                let Some(form) = weak.upgrade() else { return };
                if form.pending.take().is_none() {
                    return;
                }
                if let Ok(text) = result {
                    w.close_dialog(c);
                    w.defer(c, move |w, c| {
                        review::route::show(
                            form.script.borrow().as_ref(),
                            form.owner.clone(),
                            form.source.clone(),
                            (form.range(), text),
                            w,
                            c,
                        );
                    });
                } else {
                    w.refresh();
                    let message = tr("No complete reply. Check the local server, port and model, then try again.");
                    w.push_notification(Notification::error(message), c);
                    form.prompt.focus_handle(c).focus(w, c);
                }
            });
        })
        .detach();
        Ok(())
    }
}

fn flatpak() -> bool {
    std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists()
}
