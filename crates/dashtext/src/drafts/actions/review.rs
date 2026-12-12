use std::rc::Rc;

use chrono::Local;
use gpui_kit::InteractiveElement as _;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::select::SearchableVec;
use gpui_kit::component::select::Select;
use gpui_kit::component::select::SelectState;
use gpui_kit::component::v_flex;
use gpui_kit::div;

use super::*;
use crate::drafts::tools::buttons;

pub(super) fn preview(
    script: Script,
    snapshot: Snapshot,
    owner: WeakEntity<DraftsWindow>,
    retry: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let rows = if let Some(action) = &script.action {
        match action.preview(&snapshot) {
            Ok(rows) => rows,
            Err(err) => {
                window.push_notification(
                    Notification::error(format!("Can’t preview action ({err:#})")),
                    cx,
                );
                return;
            }
        }
    } else {
        vec![automation::Preview {
            title: "Send draft to executable".into(),
            detail: automation::excerpt(snapshot.draft.content()),
        }]
    };
    let title = format!("Preview · {}", script.name);
    let snapshot = Rc::new(snapshot);
    window.open_dialog(cx, move |dialog, _, _| {
        let owner = owner.clone();
        let script = script.clone();
        let snapshot = Rc::clone(&snapshot);
        let steps = rows.iter().enumerate().map(|(i, row)| {
            v_flex()
                .gap_1()
                .child(format!("{}. {}", i + 1, row.title))
                .child(div().text_sm().child(row.detail.clone()))
        });
        let dialog = if retry {
            dialog.child("Runs from step 1 on the current text. Earlier steps may repeat.")
        } else {
            dialog
        };
        dialog
            .title(title.clone())
            .child(
                v_flex()
                    .id("action-preview")
                    .gap_4()
                    .max_h_80()
                    .overflow_y_scroll()
                    .children(steps),
            )
            .footer(buttons(if retry { "Run Again" } else { "Run" }))
            .on_ok(move |_, window, cx| {
                let valid = owner
                    .update(cx, |this, cx| {
                        let editor = this.editor.read(cx);
                        editor.draft() == Some(&snapshot.draft)
                            && editor.action_text(cx) == snapshot.draft.content()
                    })
                    .unwrap_or(false);
                if valid {
                    start(
                        script.clone(),
                        (*snapshot).clone(),
                        owner.clone(),
                        window,
                        cx,
                    );
                } else {
                    window.push_notification(
                        Notification::error("Draft changed. Preview the action again."),
                        cx,
                    );
                }
                true
            })
    });
}

pub(in crate::drafts) fn log(
    this: &DraftsWindow,
    window: &mut Window,
    cx: &mut Context<DraftsWindow>,
) {
    let Some(snapshot) = snapshot(this, window, cx) else {
        return;
    };
    let id = snapshot.draft.id();
    let runs = match this.library.read(cx).action_runs(id) {
        Ok(runs) if runs.is_empty() => {
            window.push_notification(Notification::info("No actions have run on this draft."), cx);
            return;
        }
        Ok(runs) => runs,
        Err(err) => {
            super::super::report(window, cx, "Couldn’t read the action log.", &err);
            return;
        }
    };
    let labels: Vec<String> = runs
        .iter()
        .map(|run| {
            let date = chrono::DateTime::from_timestamp_millis(run.finished_at.as_millis())
                .map(|t| {
                    t.with_timezone(&Local)
                        .format("%b %-d %H:%M:%S")
                        .to_string()
                })
                .unwrap_or_default();
            let status = if run.succeeded { "Done" } else { "Failed" };
            format!("{date} · {status} · {}", run.filename)
        })
        .collect();
    let picker = cx.new(|cx| {
        SelectState::new(
            SearchableVec::new(labels),
            Some(IndexPath::new(0)),
            window,
            cx,
        )
    });
    let owner = cx.weak_entity();
    let library = this.library.clone();
    let runs = Rc::new(runs);
    let snapshot = Rc::new(snapshot);
    window.open_dialog(cx, move |dialog, _, _| {
        let runs = Rc::clone(&runs);
        let snapshot = Rc::clone(&snapshot);
        let owner = owner.clone();
        let library = library.clone();
        let picker = picker.clone();
        let clear =
            Button::new("clear-action-log")
                .label("Clear Log")
                .on_click(move |_, window, cx| {
                    if let Err(err) = library.read(cx).clear_action_runs(id) {
                        super::super::report(window, cx, "Couldn’t clear the log.", &err);
                    } else {
                        window.close_dialog(cx);
                    }
                });
        dialog
            .title("Action Log")
            .child("Last 25 runs on this draft, newest first.")
            .child(Select::new(&picker))
            .child(clear)
            .footer(buttons("Review to Run Again"))
            .on_ok(move |_, window, cx| {
                let Some(run) = picker
                    .read(cx)
                    .selected_index(cx)
                    .and_then(|ix| runs.get(ix.row))
                else {
                    return false;
                };
                let selected = Paths::actions()
                    .and_then(|dir| discover(&dir, |_| {}))
                    .ok()
                    .and_then(|scripts| {
                        scripts.into_iter().find(|script| {
                            script.path.file_name().and_then(|name| name.to_str())
                                == Some(&run.filename)
                        })
                    });
                let Some(script) = selected else {
                    window.push_notification(
                        Notification::error("Action is missing or invalid. Check Manage Actions."),
                        cx,
                    );
                    return false;
                };
                let owner = owner.clone();
                let snapshot = Rc::clone(&snapshot);
                window.close_dialog(cx);
                window.defer(cx, move |window, cx| {
                    preview(script, (*snapshot).clone(), owner, true, window, cx);
                });
                false
            })
    });
}
