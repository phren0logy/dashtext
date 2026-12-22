//! Only act on an exact, still-visible pair. A decision cannot modify the folder.
use dashtext_core::Comparison;
use dashtext_core::ReviewChoice;
use gpui_kit::base::Root;

use super::*;

impl Snapshot {
    pub(super) fn pair(&self, folder: &Path, name: &str) -> Option<Comparison> {
        if self.comparing {
            return None;
        }
        let (source, original) = self.original.as_ref()?;
        let pair = Comparison {
            folder: folder.to_str()?.to_owned(),
            name: name.to_owned(),
            text: self.preview.clone()?,
            source: source.clone(),
            original: original.clone(),
        };
        pair.eligible().then_some(pair)
    }
}

pub(super) fn controls(
    inbox: &Rc<Inbox>,
    pair: Comparison,
    status: Option<ReviewChoice>,
) -> impl IntoElement {
    // A background refresh may have swapped either text. Bind the choices to
    // what the user reviewed, and ask again here. Dialogs cover notifications.
    if inbox
        .live
        .pairs
        .borrow()
        .get(&pair.name)
        .is_some_and(|shown| *shown != pair)
    {
        let owner = Rc::clone(inbox);
        return v_flex()
            .gap_1()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("Comparison changed. Review again.")),
            )
            .child(
                Button::new("review-changed")
                    .small()
                    .label(tr("Use the new version"))
                    .on_click(move |_, w, _| {
                        owner
                            .live
                            .pairs
                            .borrow_mut()
                            .insert(pair.name.clone(), pair.clone());
                        owner.live.wake(w);
                    }),
            );
    }
    let message = match status {
        Some(ReviewChoice::Accept) => tr("Accepted into Inbox on this device"),
        Some(ReviewChoice::Reject) => tr("Rejected on this device"),
        Some(ReviewChoice::Revise) => tr("Flagged Inbox copy made for revision"),
        _ => tr("Copies keep the original Markdown. Both files stay unchanged."),
    };
    let choices: &[(&str, &str, ReviewChoice)] = if status.is_some() {
        &[("reopen", tr("Reopen review"), ReviewChoice::Reopen)]
    } else {
        &[
            ("accept", tr("Accept into Inbox"), ReviewChoice::Accept),
            ("revise", tr("Revise flagged copy"), ReviewChoice::Revise),
            ("reject", tr("Reject locally"), ReviewChoice::Reject),
        ]
    };
    let pair = Rc::new(pair);
    v_flex()
        .gap_1()
        .child(message)
        .children(inbox.live.problem.borrow().clone())
        .child(
            h_flex()
                .gap_1()
                .flex_wrap()
                .children(choices.iter().map(|&(id, label, choice)| {
                    let owner = Rc::clone(inbox);
                    let selected = Rc::clone(&pair);
                    Button::new(id.to_owned())
                        .small()
                        .label(label.to_owned())
                        .disabled(inbox.live.checking.get())
                        .on_click(move |_, w, c| {
                            apply(&owner, (*selected).clone(), choice, w, c);
                        })
                })),
        )
}

fn still_current(pair: &Comparison) -> bool {
    let folder = Path::new(&pair.folder);
    snapshot(folder, Some(&pair.name), true, false)
        .ok()
        .and_then(|s| s.pair(folder, &pair.name))
        .as_ref()
        == Some(pair)
}

fn apply(inbox: &Rc<Inbox>, pair: Comparison, choice: ReviewChoice, w: &mut Window, c: &mut App) {
    if inbox.live.checking.replace(true) {
        return;
    }
    inbox.live.problem.replace(None);
    w.refresh();
    let weak = Rc::downgrade(inbox);
    w.spawn(c, async move |cx| {
        let (pair, current) = cx
            .background_spawn(async move {
                let current = still_current(&pair);
                (pair, current)
            })
            .await;
        _ = cx.update(|w, c| {
            let Some(inbox) = weak.upgrade() else {
                return;
            };
            let live = &inbox.live;
            live.checking.set(false);
            w.refresh();
            if let Some(wake) = live.wake.get() {
                _ = wake.try_send(());
            }
            if !current
                || live.citation.borrow().is_some()
                || live.selected.borrow().as_ref() != Some(&pair.name)
            {
                w.push_notification(
                    Notification::warning(tr("Comparison changed. Review again.")),
                    c,
                );
                return;
            }
            match Library::global(c).update(c, |library, c| library.decide(&pair, choice, c)) {
                Ok(Some(draft)) => {
                    w.close_dialog(c);
                    if let Ok(view) = Root::read(w, c).view().clone().downcast::<DraftsWindow>() {
                        view.update(c, |drafts, c| drafts.open_id(draft.id(), w, c));
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    live.problem
                        .replace(Some(format!("{} {error:#}", tr("Couldn’t save review."))));
                    report(w, c, tr("Couldn’t save review."), &error);
                }
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn a_refresh_cannot_swap_the_comparison_under_a_choice(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        use crate::test_support;
        let dir = test_support::init(cx, &[]);
        let folder = dir.path().join("Collection");
        fs::create_dir(&folder).expect("folder");
        let source = folder.join("source.md");
        fs::write(&source, "Saturday").expect("source");
        fs::write(
            folder.join("reply.md"),
            "---\nstatus: draft\nsources:\n  - resource: ./source.md\n---\nafter",
        )
        .expect("reply");
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update(|c| c.set_reduce_motion(true));
        cx.update_window(window.into(), |_, w, c| {
            Inbox::show_selected(
                Paths::in_dir(dir.path()),
                Mode::Review,
                folder.clone(),
                Some("reply.md".into()),
                w,
                c,
            );
        })
        .expect("review");
        cx.run_until_parked();
        let has = |cx: &mut gpui_kit::TestAppContext, id: &'static str| {
            cx.update_window(window.into(), |_, w, c| {
                w.render_frame(c);
                w.try_find(id).is_some()
            })
            .expect("find")
        };
        let click = |cx: &mut gpui_kit::TestAppContext, id: &'static str| {
            cx.update_window(window.into(), |_, w, c| w.click(id, c))
                .expect("click");
            cx.run_until_parked();
        };
        assert!(has(cx, "accept") && !has(cx, "review-changed"));
        // Changed since the last refresh: refused, with the reason in view.
        fs::write(&source, "Sunday").expect("peer edit");
        click(cx, "accept");
        assert!(!has(cx, "accept") && has(cx, "review-changed"));
        // A later refresh must not quietly restore the choices.
        cx.executor().advance_clock(Duration::from_secs(4));
        cx.run_until_parked();
        assert!(!has(cx, "accept") && has(cx, "review-changed"));
        assert!(test_support::contents(cx, Scope::Inbox).is_empty());
        click(cx, "review-changed");
        click(cx, "accept");
        assert_eq!(test_support::contents(cx, Scope::Inbox).len(), 1);
        assert_eq!(fs::read_to_string(&source).expect("source"), "Sunday");
    }

    #[test]
    fn changing_either_file_invalidates_the_action() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path();
        let source = path.join("source.md");
        let reply = path.join("reply.md");
        fs::write(&source, "before").expect("source");
        fs::write(
            &reply,
            "---\nstatus: draft\nsources:\n  - resource: ./source.md\n---\nafter",
        )
        .expect("reply");
        let pair = snapshot(path, Some("reply.md"), true, false)
            .expect("scan")
            .pair(path, "reply.md")
            .expect("pair");
        assert!(still_current(&pair));
        fs::write(&source, "other").expect("change source");
        assert!(!still_current(&pair));
        fs::write(&source, "before").expect("restore");
        fs::write(&reply, "other").expect("change reply");
        assert!(!still_current(&pair));
    }
}
