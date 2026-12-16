//! Hand off an immutable text snapshot without filing or changing the source.
use std::io::Write as _;
use std::path::Path;
use std::rc::Rc;

use gpui_kit::App;

use super::*;

#[derive(Clone, Copy)]
enum Destination {
    Clipboard,
    Markdown,
    Plain,
    OpenMarkdown,
}

pub(crate) fn source(
    text: &str,
    range: std::ops::Range<usize>,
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
        scope,
        w,
        cx,
    );
}

pub(crate) fn show(text: String, scope: &'static str, window: &mut Window, cx: &mut App) {
    if text.is_empty() {
        window.push_notification(Notification::info(tr("Empty draft")), cx);
        return;
    }
    let text = Rc::new(text);
    let choices = [
        ("1", tr("Copy"), Destination::Clipboard),
        ("2", tr("Save Markdown…"), Destination::Markdown),
        ("3", tr("Save plain text…"), Destination::Plain),
        (
            "4",
            tr("Save and open Markdown…"),
            Destination::OpenMarkdown,
        ),
    ];
    let focus = cx.focus_handle();
    let keys = focus.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let value = Rc::clone(&text);
        dialog.title(format!("{} · {scope}", tr("Send To…"))).child(
            h_flex()
                .flex_wrap()
                .gap_1()
                .track_focus(&keys)
                .on_key_down(move |event, w, cx| {
                    if event.keystroke.modifiers == gpui_kit::Modifiers::default()
                        && let Some((_, _, dest)) = choices
                            .iter()
                            .find(|(key, _, _)| *key == event.keystroke.key)
                    {
                        cx.stop_propagation();
                        if !event.is_held {
                            dest.send(&value, w, cx);
                        }
                    }
                })
                .children(choices.into_iter().map(|(key, label, dest)| {
                    let value = Rc::clone(&text);
                    Button::new(key)
                        .small()
                        .label(format!("{key}  {label}"))
                        .on_click(move |_, w, cx| dest.send(&value, w, cx))
                })),
        )
    });
    focus.focus(window, cx);
}

impl Destination {
    fn send(self, text: &str, w: &mut Window, cx: &mut App) {
        w.close_dialog(cx);
        let (name, extension) = match self {
            Self::Clipboard => return navigation::copy_text(text, w, cx),
            Self::Plain => ("Draft.txt", "txt"),
            Self::Markdown | Self::OpenMarkdown => ("Draft.md", "md"),
        };
        let Some(home) = directories::BaseDirs::new() else {
            w.push_notification(Notification::error(tr("Couldn’t save copy.")), cx);
            return;
        };
        let path = cx.prompt_for_new_path(home.home_dir(), Some(name));
        let text = text.to_owned();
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
                    if matches!(self, Self::OpenMarkdown) {
                        cx.open_with_system(&saved);
                    }
                    w.push_notification(Notification::info(tr("Copy saved.")), cx);
                })?;
                Ok(())
            }
            .await;
            if let Err(error) = result {
                _ = cx.update(|w, cx| {
                    w.push_notification(
                        Notification::error(format!("{} {error:#}", tr("Couldn’t save copy."))),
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

    #[test]
    fn send_copy_preserves_exact_text_and_never_overwrites() {
        let dir = tempfile::tempdir().expect("temporary folder");
        let path = dir.path().join("Draft.md");
        let text = "# β  \r\n\n- [ ] task  ";
        write_copy(&path, text).expect("save");
        assert_eq!(
            write_copy(&path, "other").expect_err("collision").kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read_to_string(path).expect("read"), text);
    }
}
