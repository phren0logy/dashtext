//! Review a result before applying it. AI replies default to a non-editing copy.
use std::cell::Cell;
use std::ops::Range;

use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::h_flex;

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Replace,
    Copy,
    Append,
    New,
}

struct ResultText {
    snapshot: Snapshot,
    range: Range<usize>,
    text: String,
    filename: Option<String>,
}

impl ResultText {
    fn apply_and_log(
        &self,
        route: Route,
        this: &mut DraftsWindow,
        window: &mut Window,
        cx: &mut Context<DraftsWindow>,
    ) -> anyhow::Result<()> {
        let result = self.commit(route, this, window, cx);
        if let Some(filename) = &self.filename
            && let Err(err) = this.library.read(cx).record_action(
                self.snapshot.draft.id(),
                filename,
                result.is_ok(),
            )
        {
            log::warn!("Could not record action outcome: {err}");
        }
        result
    }

    fn commit(
        &self,
        route: Route,
        this: &mut DraftsWindow,
        window: &mut Window,
        cx: &mut Context<DraftsWindow>,
    ) -> anyhow::Result<()> {
        let draft = &self.snapshot.draft;
        let editor = this.editor.read(cx);
        // Opening a draft updates accessed_at on disk without an editor event.
        // The result only depends on the source text, selection and location.
        let selection = editor.selection(cx);
        ensure!(
            editor.draft() == Some(draft)
                && editor.action_text(cx) == draft.content()
                && (selection == self.snapshot.selection
                    || (selection.is_empty() && self.snapshot.selection.is_empty()))
                && this
                    .library
                    .read(cx)
                    .draft(draft.id())?
                    .is_some_and(|current| {
                        current.folder() == draft.folder() && current.content() == draft.content()
                    }),
            "{}",
            tr("Draft changed. Preview the action again.")
        );
        let mut out = Outcome::default();
        match route {
            Route::Copy => {
                crate::drafts::navigation::copy_text(&self.text, window, cx);
                return Ok(());
            }
            Route::New => {
                this.library
                    .update(cx, |lib, cx| lib.create(&self.text, false, cx))?;
            }
            Route::Append => out.insertion = Some((draft.id(), self.text.clone(), false)),
            Route::Replace => {
                let mut updated = draft.content().to_owned();
                updated.replace_range(self.range.clone(), &self.text);
                ensure!(!updated.trim().is_empty(), "{}", tr("Empty draft"));
                out.replacement = Some(updated);
            }
        }
        if route != Route::New {
            apply(this, draft, out, window, cx)?;
        }
        window.push_notification(Notification::success(tr("Done")), cx);
        Ok(())
    }
}

fn compare(snapshot: &Snapshot, range: &Range<usize>, text: &str) -> String {
    let original = &snapshot.draft.content()[range.clone()];
    format!(
        "{}\n{original}\n\n{}\n{text}",
        tr("Original"),
        tr("Suggestion")
    )
}

pub(in crate::drafts::actions) fn show(
    script: Option<&Script>,
    owner: WeakEntity<DraftsWindow>,
    snapshot: Snapshot,
    (range, text): (Range<usize>, String),
    window: &mut Window,
    cx: &mut App,
) {
    let (title, preview) = if let Some(s) = script {
        (
            format!("{} · {}", tr("Preview"), s.name),
            automation::excerpt(&text),
        )
    } else {
        (
            tr("Review AI edit").to_owned(),
            compare(&snapshot, &range, &text),
        )
    };
    let output = Rc::new(ResultText {
        snapshot,
        range,
        text,
        filename: script.map(|s| favorites::key(s).to_owned()),
    });
    let initial = script.map_or(Route::Copy, |_| Route::Replace);
    let selected = Rc::new(Cell::new(initial));
    let focus = cx.focus_handle();
    let keys = focus.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let replace = if output.range == (0..output.snapshot.draft.content().len()) {
            tr("Replace Draft")
        } else {
            tr("Replace Selection")
        };
        let choices = [
            ("1", Route::Replace, replace),
            ("2", Route::Copy, tr("Copy")),
            ("3", Route::Append, tr("Append to This Draft")),
            ("4", Route::New, tr("New Inbox Draft")),
        ];
        let key_choice = Rc::clone(&selected);
        let routes = h_flex()
            .mt_2()
            .flex_wrap()
            .gap_1()
            .track_focus(&keys)
            .on_key_down(move |event, window, cx| {
                if event.keystroke.modifiers == gpui_kit::Modifiers::default()
                    && let Some((_, route, _)) = choices
                        .iter()
                        .find(|(key, _, _)| *key == event.keystroke.key)
                {
                    key_choice.set(*route);
                    cx.stop_propagation();
                    window.refresh();
                }
            })
            .children(choices.into_iter().map(|(key, route, label)| {
                let selected = Rc::clone(&selected);
                Button::new(key)
                    .small()
                    .ghost()
                    .label(format!("{key}  {label}"))
                    .selected(selected.get() == route)
                    .toggled(selected.get() == route)
                    .on_click(move |_, window, _| {
                        selected.set(route);
                        window.refresh();
                    })
            }));
        let owner = owner.clone();
        let output = Rc::clone(&output);
        let selected = Rc::clone(&selected);
        dialog
            .title(title.clone())
            .child(
                div()
                    .id("transform-output")
                    .max_h_64()
                    .overflow_y_scroll()
                    .text_sm()
                    .child(preview.clone()),
            )
            .child(routes)
            .footer(buttons(tr("Apply")))
            .on_ok(move |_, window, cx| {
                let status = owner
                    .update(cx, |this, cx| {
                        output.apply_and_log(selected.get(), this, window, cx)
                    })
                    .and_then(std::convert::identity);
                if let Err(err) = status {
                    window.push_notification(
                        Notification::error(format!("{} {err}", tr("Couldn’t apply the result."))),
                        cx,
                    );
                }
                true
            })
    });
    focus.focus(window, cx);
}

#[cfg(test)]
mod tests {
    use dashtext_core::Scope;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::test_support;

    #[gpui_kit::test]
    fn route_keys_stage_until_confirm_and_preserve_history(cx: &mut TestAppContext) {
        let dir = test_support::init(cx, &["β\na"]);
        let (window, drafts) =
            test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        let open = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, w, c| {
                drafts.update(c, |this, c| {
                    let source = snapshot(this, w, c).expect("snapshot");
                    let id = source.draft.id();
                    let sort = all_scripts(dir.path(), |_| {})
                        .expect("actions")
                        .into_iter()
                        .find(|s| favorites::key(s) == ".builtin-sort-lines")
                        .expect("sort");
                    preview(sort, source, c.weak_entity(), false, w, c);
                    id
                })
            })
            .expect("open")
        };
        let press = |cx: &mut TestAppContext, key: &str| {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, c| {
                assert!(w.has_active_dialog(c), "missing dialog before {key}");
                w.press(key, c);
            })
            .expect("key");
            cx.run_until_parked();
        };
        let clipboard = |cx: &mut TestAppContext| {
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
        };
        cx.update(|c| c.write_to_clipboard(gpui_kit::ClipboardItem::new_string("old".into())));
        let id = open(cx);
        press(cx, "2");
        assert_eq!(clipboard(cx).as_deref(), Some("old"));
        press(cx, "escape");
        assert_eq!(clipboard(cx).as_deref(), Some("old"));
        open(cx);
        press(cx, "2");
        press(cx, "enter");
        assert_eq!(clipboard(cx).as_deref(), Some("a\nβ"));
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["β\na"]);
        open(cx);
        press(cx, "4");
        press(cx, "enter");
        assert_eq!(test_support::contents(cx, Scope::Inbox), ["a\nβ", "β\na"]);
        open(cx);
        press(cx, "3");
        press(cx, "enter");
        assert!(
            test_support::contents(cx, Scope::Inbox)
                .iter()
                .any(|s| s == "β\na\na\nβ")
        );
        open(cx);
        press(cx, "enter");
        assert!(
            test_support::contents(cx, Scope::Inbox)
                .iter()
                .any(|s| s == "a\na\nβ\nβ")
        );
        cx.update(|c| {
            let lib = drafts.read(c).library.read(c);
            assert_eq!(
                lib.history(id).expect("history").first().expect("prior").2,
                "β\na\na\nβ"
            );
            assert_eq!(lib.action_runs(id).expect("log").len(), 4);
        });
        open(cx);
        press(cx, "2");
        dashtext_core::Store::open(&dir.path().join("library.db"))
            .expect("writer")
            .extend_draft(id, "later", false)
            .expect("concurrent edit");
        press(cx, "enter");
        assert_eq!(clipboard(cx).as_deref(), Some("a\nβ"));
        assert!(
            test_support::contents(cx, Scope::Inbox)
                .iter()
                .any(|s| s.ends_with("later"))
        );
    }
}
