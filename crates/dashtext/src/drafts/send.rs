//! Hand off an immutable text snapshot without filing or changing the source.
mod append;
mod folder;
pub(crate) use folder::Attempt;
pub(super) use folder::browse;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::cell::Cell;
use std::cell::RefCell;
use std::io::Write as _;
use std::path::Path;
use std::rc::Rc;

use dashtext_core::DraftId;
use gpui_kit::App;

use super::*;

#[derive(Clone, Copy)]
enum Destination {
    Clipboard,
    Markdown,
    Plain,
    OpenMarkdown,
    Append,
    Folder,
    #[cfg(any(target_os = "macos", windows))]
    System,
}

pub(crate) fn source(
    text: &str,
    range: std::ops::Range<usize>,
    exclude: Option<DraftId>,
    label: &'static str,
    w: &mut Window,
    cx: &mut App,
) {
    let scope = if range.is_empty() {
        label
    } else {
        tr("Selected text")
    };
    show(
        navigation::copy_source(text, range).to_owned(),
        exclude,
        scope,
        w,
        cx,
    );
}

pub(crate) fn show(
    text: String,
    exclude: Option<DraftId>,
    scope: &'static str,
    window: &mut Window,
    cx: &mut App,
) {
    let inbox = folder::configured(cx);
    if text.is_empty() {
        if inbox.is_some() {
            folder::start(text, window, cx);
        } else {
            window.push_notification(Notification::info(tr("Empty draft")), cx);
        }
        return;
    }
    let picker = Rc::new(Picker {
        text,
        exclude,
        inbox: folder::caption(inbox.as_deref()),
        editing: Cell::new(false),
        shortcuts: append::shortcuts(Library::global(cx).read(cx), exclude),
        favorites: RefCell::new(
            Library::global(cx)
                .read(cx)
                .setting(FAVORITES)
                .unwrap_or_default(),
        ),
    });
    let focus = cx.focus_handle();
    let keys = focus.clone();
    window.show_dialog(cx, move |dialog, _, _| {
        dialog
            .title(format!("{} · {scope}", tr("Send To…")))
            .child(picker.buttons(&keys))
    });
    focus.focus(window, cx);
}

/// Never copy automatically. That would replace the user's clipboard.
#[cfg(any(target_os = "macos", windows))]
fn sharing_failed(detail: &str, w: &mut Window, cx: &mut App) {
    w.push_notification(
        Notification::error(format!(
            "{detail}\n{}",
            tr("Click the Dashtext window and try again, or press 1 in Send To to copy the text.")
        ))
        .title(tr("Couldn’t open sharing."))
        .autohide(false),
        cx,
    );
}

pub(crate) fn proposal(text: String, attempt: Rc<Attempt>, w: &mut Window, cx: &mut App) {
    folder::proposal(text, attempt, w, cx);
}

const FAVORITES: &str = "send.favorites";

struct Picker {
    text: String,
    exclude: Option<DraftId>,
    inbox: (String, String),
    editing: Cell<bool>,
    shortcuts: Vec<append::Shortcut>,
    // Destination numbers are stable across sorting, languages and platforms.
    favorites: RefCell<String>,
}

impl Picker {
    fn targets(self: &Rc<Self>, key: &str, w: &mut Window, cx: &mut App) -> bool {
        if self.editing.get() {
            if key != "d" {
                return false;
            }
            w.close_dialog(cx);
            append::manage(self.exclude, w, cx);
        } else if let Some(target) = self.shortcuts.iter().find(|s| s.key == key) {
            w.close_dialog(cx);
            append::confirm(target, &self.text, w, cx);
        } else {
            return false;
        }
        true
    }

    fn target_buttons(self: &Rc<Self>) -> Vec<Button> {
        if self.editing.get() {
            let picker = Rc::clone(self);
            return vec![
                Button::new("draft-stars")
                    .small()
                    .label(format!("D  {}", tr("Favorite drafts")))
                    .on_click(move |_, w, cx| {
                        picker.targets("d", w, cx);
                    }),
            ];
        }
        self.shortcuts
            .iter()
            .map(|s| {
                let picker = Rc::clone(self);
                let key = s.key;
                let mark = if s.starred { "★" } else { "↶" };
                let kind = if s.starred {
                    tr("Favorite")
                } else {
                    tr("Recent")
                };
                let label = format!("{kind} · {} {}", tr("Append to draft"), s.title);
                let mut short = s.title.chars().take(14).collect::<String>();
                if short.len() < s.title.len() {
                    short.push('…');
                }
                Button::new(gpui_kit::ElementId::Uuid(s.id.as_uuid()))
                    .small()
                    .label(format!("{mark} {key}  {short}"))
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .on_click(move |_, w, cx| {
                        picker.targets(key, w, cx);
                    })
            })
            .collect()
    }

    fn buttons(self: &Rc<Self>, keys: &FocusHandle) -> Div {
        let mut choices = [
            ("1", tr("Copy"), Destination::Clipboard),
            ("2", tr("Save Markdown…"), Destination::Markdown),
            ("3", tr("Save plain text…"), Destination::Plain),
            (
                "4",
                tr("Save and open Markdown…"),
                Destination::OpenMarkdown,
            ),
            ("5", tr("Append to draft"), Destination::Append),
            #[cfg(any(target_os = "macos", windows))]
            ("6", tr("Share…"), Destination::System),
            ("0", self.inbox.0.as_str(), Destination::Folder),
        ];
        let editing = self.editing.get();
        let favorites = self.favorites.borrow();
        if !editing {
            choices.sort_by_key(|(key, _, _)| !favorites.contains(key));
        }
        let shortcuts = choices.map(|(key, _, dest)| (key, dest));
        let picker = Rc::clone(self);
        let toggle = Rc::clone(self);
        h_flex()
            .flex_wrap()
            .gap_1()
            .track_focus(keys)
            .on_key_down(move |event, w, cx| {
                if event.keystroke.modifiers != gpui_kit::Modifiers::default() {
                    return;
                }
                let key = event.keystroke.key.as_str();
                if key == "f2" {
                    cx.stop_propagation();
                    if !event.is_held {
                        picker.toggle(w);
                    }
                } else if let Some((_, dest)) = shortcuts.iter().find(|(digit, _)| *digit == key) {
                    cx.stop_propagation();
                    if !event.is_held {
                        picker.choose(key, *dest, w, cx);
                    }
                } else if !event.is_held && picker.targets(key, w, cx) {
                    cx.stop_propagation();
                }
            })
            .children(choices.into_iter().map(|(key, label, dest)| {
                let picker = Rc::clone(self);
                let pinned = favorites.contains(key);
                let star = if pinned {
                    "★ "
                } else if editing {
                    "☆ "
                } else {
                    ""
                };
                Button::new(key)
                    .small()
                    .label(format!("{star}{key}  {label}"))
                    .when(matches!(dest, Destination::Folder), |button| {
                        button
                            .tooltip(self.inbox.1.clone())
                            .accessibility_label(format!("{star}{key}  {}", self.inbox.1))
                    })
                    .selected(editing && pinned)
                    .on_click(move |_, w, cx| picker.choose(key, dest, w, cx))
            }))
            .children(self.target_buttons())
            .child(
                Button::new("send-favorites")
                    .small()
                    .ghost()
                    .selected(editing)
                    .label(format!(
                        "{} · F2",
                        if editing {
                            tr("Done")
                        } else {
                            tr("Edit favorites")
                        }
                    ))
                    .on_click(move |_, w, _| toggle.toggle(w)),
            )
    }

    fn toggle(&self, w: &mut Window) {
        self.editing.set(!self.editing.get());
        w.refresh();
    }

    fn choose(&self, key: &str, dest: Destination, w: &mut Window, cx: &mut App) {
        if self.editing.get() {
            let mut next = self.favorites.borrow().clone();
            if next.contains(key) {
                next = next.replace(key, "");
            } else {
                next.push_str(key);
            }
            match Library::global(cx).read(cx).set_setting(FAVORITES, &next) {
                Ok(()) => *self.favorites.borrow_mut() = next,
                Err(_) => {
                    w.push_notification(Notification::error(tr("Couldn’t save favorites.")), cx);
                }
            }
            w.refresh();
            return;
        }
        w.close_dialog(cx);
        let (name, extension) = match dest {
            Destination::Folder => {
                folder::start(self.text.clone(), w, cx);
                return;
            }
            Destination::Append => return append::choose(&self.text, self.exclude, w, cx),
            #[cfg(any(target_os = "macos", windows))]
            Destination::System => {
                #[cfg(target_os = "macos")]
                use macos::share;
                #[cfg(windows)]
                use windows::share;
                if let Err(err) = share(&self.text, w, cx) {
                    sharing_failed(&err.to_string(), w, cx);
                }
                return;
            }
            Destination::Clipboard => return navigation::copy_text(&self.text, w, cx),
            Destination::Plain => ("Draft.txt", "txt"),
            Destination::Markdown | Destination::OpenMarkdown => ("Draft.md", "md"),
        };
        self.save(
            name,
            extension,
            matches!(dest, Destination::OpenMarkdown),
            w,
            cx,
        );
    }

    fn save(&self, name: &str, extension: &'static str, open: bool, w: &mut Window, cx: &mut App) {
        let Some(home) = directories::BaseDirs::new() else {
            w.push_notification(Notification::error(tr("Couldn’t save copy.")), cx);
            return;
        };
        let path = cx.prompt_for_new_path(home.home_dir(), Some(name));
        let text = self.text.clone();
        w.spawn(cx, async move |cx| {
            let result: anyhow::Result<()> = async {
                let Some(mut path) = path.await?? else {
                    return Ok(());
                };
                if path.extension().is_none() {
                    path.set_extension(extension);
                }
                anyhow::ensure!(
                    path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension)),
                    "{}",
                    tr("Keep the suggested file extension.")
                );
                let saved = cx
                    .background_spawn(async move {
                        write_copy(&path, &text)?;
                        Ok::<_, std::io::Error>(path)
                    })
                    .await?;
                cx.update(|w, cx| {
                    if open {
                        cx.open_with_system(&saved);
                    }
                    w.push_notification(Notification::info(tr("Copy saved.")), cx);
                })?;
                Ok(())
            }
            .await;
            if let Err(error) = result {
                _ = cx.update(|w, cx| {
                    let reason = match crate::file_editor::name_taken(&error) {
                        Some(reason) => reason.to_owned(),
                        None => format!("{error:#}"),
                    };
                    w.push_notification(
                        Notification::error(format!("{} {reason}", tr("Couldn’t save copy."))),
                        cx,
                    );
                });
            }
        })
        .detach();
    }
}

fn write_copy(path: &Path, text: &str) -> std::io::Result<()> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
    file.write_all(text.as_bytes())?;
    file.persist_noclobber(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn favorite_mode_never_sends_and_keeps_original_keys(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        use crate::test_support;
        let _dir = test_support::init(cx, &["Example"]);
        let (window, _) = test_support::open(cx, |w, c| c.new(|c| DraftsWindow::new(None, w, c)));
        cx.update(|c| c.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));
        let press = |cx: &mut gpui_kit::TestAppContext, keys: &[&str]| {
            for key in keys {
                cx.run_until_parked();
                cx.update_window(window.into(), |_, w, c| w.press(key, c))
                    .expect("key");
            }
            cx.run_until_parked();
        };
        press(cx, &["secondary-shift-d", "f2", "1", "5", "1", "escape"]);
        assert_eq!(
            cx.update(|c| Library::global(c).read(c).setting(FAVORITES))
                .as_deref(),
            Some("5")
        );
        assert_eq!(
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
                .as_deref(),
            Some("before")
        );
        press(cx, &["secondary-shift-d", "1"]);
        assert_eq!(
            cx.update(|c| c.read_from_clipboard().and_then(|item| item.text()))
                .as_deref(),
            Some("Example")
        );
    }

    #[test]
    fn send_copy_preserves_exact_text_and_never_overwrites() {
        let dir = tempfile::tempdir().expect("temporary folder");
        let path = dir.path().join("Draft.md");
        let text = "# β  \r\n\n- [ ] task  ";
        write_copy(&path, text).expect("save");
        let refused = write_copy(&path, "other").expect_err("collision").into();
        assert!(crate::file_editor::name_taken(&refused).is_some());
        assert_eq!(std::fs::read_to_string(path).expect("read"), text);
    }
}
