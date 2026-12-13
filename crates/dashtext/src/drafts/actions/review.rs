pub(super) mod route;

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
    let mut rows = if let Some(action) = &script.action {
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
        let (title, detail) = match favorites::key(&script) {
            CAPTURE_CLIPBOARD => (
                tr("Quick Capture"),
                tr("Paste text from the clipboard").to_owned(),
            ),
            COPY_SELECTION => (
                tr("Copy"),
                automation::excerpt(crate::drafts::navigation::copy_source(
                    snapshot.draft.content(),
                    snapshot.selection.clone(),
                )),
            ),
            _ => (
                "Send draft to executable",
                automation::excerpt(snapshot.draft.content()),
            ),
        };
        vec![automation::Preview {
            title: title.to_owned(),
            detail,
            replacement: None,
        }]
    };
    if (favorites::key(&script).starts_with(".builtin-")
        || script
            .action
            .as_ref()
            .is_some_and(|a| a.filters().is_some()))
        && let Some(output) = rows.last_mut().and_then(|row| row.replacement.take())
    {
        route::show(Some(&script), owner, snapshot, output, window, cx);
        return;
    }
    let title = format!("{} · {}", tr("Preview"), script.name);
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
            dialog.child(tr(
                "Runs from step 1 on the current text. Earlier steps may repeat.",
            ))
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
            .footer(buttons(if retry { tr("Run Again") } else { tr("Run") }))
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
                        Notification::error(tr("Draft changed. Preview the action again.")),
                        cx,
                    );
                }
                true
            })
    });
}

pub(super) fn when(run: &dashtext_core::ActionRun) -> String {
    let date = chrono::DateTime::from_timestamp_millis(run.finished_at.as_millis())
        .map(|t| {
            t.with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default();
    let status = if run.succeeded {
        tr("Done")
    } else {
        tr("Failed")
    };
    format!("{status} · {date}")
}

// A filtered row number is not a stable reference to the original run.
#[derive(Clone, PartialEq, Eq)]
struct RunLabel {
    finished_at: i64,
    label: SharedString,
    filename: String,
}

impl gpui_kit::component::select::SelectItem for RunLabel {
    type Value = Self;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self {
        self
    }

    fn matches(&self, query: &str) -> bool {
        let text = format!("{} {}", self.label, self.filename).to_lowercase();
        query
            .to_lowercase()
            .split_whitespace()
            .all(|token| text.contains(token))
    }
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
    let scripts = Paths::actions()
        .and_then(|dir| all_scripts(&dir, |_| {}))
        .unwrap_or_default();
    let labels: Vec<RunLabel> = runs
        .iter()
        .map(|run| {
            let name = scripts
                .iter()
                .find(|s| favorites::key(s) == run.filename)
                .map_or(run.filename.as_str(), |s| s.name.as_str());
            RunLabel {
                finished_at: run.finished_at.as_millis(),
                label: format!("{} · {name}", when(run)).into(),
                filename: run.filename.clone(),
            }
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
    let snapshot = Rc::new(snapshot);
    window.open_dialog(cx, move |dialog, _, _| {
        let snapshot = Rc::clone(&snapshot);
        let owner = owner.clone();
        let library = library.clone();
        let picker = picker.clone();
        let clear = Button::new("clear-action-log")
            .label(tr("Clear Log"))
            .on_click(move |_, window, cx| {
                if let Err(err) = library.read(cx).clear_action_runs(id) {
                    super::super::report(window, cx, "Couldn’t clear the log.", &err);
                } else {
                    window.close_dialog(cx);
                }
            });
        dialog
            .title(tr("Action Log"))
            .child(tr("Last 25 runs on this draft, newest first."))
            .child(Select::new(&picker))
            .child(clear)
            .footer(buttons(tr("Review to Run Again")))
            .on_ok(move |_, window, cx| {
                let Some(run) = picker.read(cx).selected_value().cloned() else {
                    return false;
                };
                let selected = Paths::actions()
                    .and_then(|dir| all_scripts(&dir, |_| {}))
                    .ok()
                    .and_then(|scripts| {
                        scripts.into_iter().find(|script| {
                            script.path.file_name().and_then(|name| name.to_str())
                                == Some(run.filename.as_str())
                        })
                    });
                let Some(script) = selected else {
                    window.push_notification(
                        Notification::error("Action is missing or invalid. Check Manage Actions."),
                        cx,
                    );
                    return false;
                };
                setup::prepare(
                    script,
                    (*snapshot).clone(),
                    owner.clone(),
                    LaunchMode::Retry,
                    window,
                    cx,
                );
                true
            })
    });
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::select::SelectItem as _;

    use super::*;

    #[test]
    fn log_rows_match_name_filename_status_and_date_in_any_order() {
        let run = RunLabel {
            finished_at: 0,
            label: "Failed · 2026-10-04 15:01:10 · Writing / Format Project".into(),
            filename: "make-tasks.action.json".into(),
        };
        assert!(run.matches("PROJECT failed 2026-10"));
        assert!(run.matches("make-tasks writing"));
        assert!(!run.matches("project done"));
        assert_eq!(run.value().filename, "make-tasks.action.json");
    }
}
