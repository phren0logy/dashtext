//! GPUI provides file paths for OS drops. Read bounded text off the UI
//! thread, then let the user review everything in Quick Capture before saving.
use std::io::Read as _;
use std::path::PathBuf;

use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::ExternalPaths;
use gpui_kit::Window;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;

const LIMIT: usize = 1024 * 1024;

pub(crate) fn read(files: &[PathBuf]) -> anyhow::Result<String> {
    anyhow::ensure!(
        (1..=16).contains(&files.len()),
        "Drop up to 16 text files at a time."
    );
    let mut content = String::new();
    for path in files {
        anyhow::ensure!(
            path.extension().is_some_and(|extension| {
                ["md", "markdown", "txt"]
                    .iter()
                    .any(|ext| extension.eq_ignore_ascii_case(ext))
            }) && path.symlink_metadata()?.is_file(),
            "Drop regular Markdown or plain text files."
        );
        if !content.is_empty() {
            content.push_str("\n\n");
        }
        let remaining = LIMIT.saturating_sub(content.len());
        let mut input = std::fs::File::open(path)?.take((remaining + 1) as u64);
        input.read_to_string(&mut content)?;
        anyhow::ensure!(content.len() <= LIMIT, "Drop at most 1 MiB of text.");
    }
    anyhow::ensure!(
        !content.contains('\0') && !content.trim().is_empty(),
        "Drop nonempty UTF-8 text files."
    );
    Ok(content)
}

pub(crate) fn receive(paths: &ExternalPaths, window: &mut Window, cx: &mut App) {
    let files = paths.paths().to_owned();
    window
        .spawn(
            // The target may have closed while a file was being read.
            // In that case the result is discarded, never automatically saved.
            cx,
            async move |cx| {
                let result = cx.background_spawn(async move { read(&files) }).await;
                _ = cx.update(|window, cx| match result {
                    Ok(text) => cx.defer(move |cx| crate::app::append_to_capture(&text, cx)),
                    Err(error) => window.push_notification(
                        Notification::error(format!("Couldn’t capture files. {error}")),
                        cx,
                    ),
                });
            },
        )
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_regular_bounded_text_and_preserves_whitespace() {
        let dir = tempfile::tempdir().expect("temp");
        let markdown = dir.path().join("one.MD");
        let text = dir.path().join("two.txt");
        std::fs::write(&markdown, "# café  \n").expect("markdown");
        std::fs::write(&text, "Words").expect("text");
        assert_eq!(
            read(&[markdown.clone(), text.clone()]).expect("files"),
            "# café  \n\n\nWords"
        );
        std::fs::write(&text, "a".repeat(LIMIT)).expect("large");
        assert!(read(&[markdown.clone(), text.clone()]).is_err());
        for invalid in [b"".as_slice(), b"\xFF", b"binary\0bytes"] {
            std::fs::write(&text, invalid).expect("write");
            assert!(read(std::slice::from_ref(&text)).is_err());
        }
        let link = dir.path().join("folder.md");
        std::fs::create_dir(&link).expect("folder");
        assert!(read(&[link]).is_err());
        #[cfg(unix)]
        {
            let symlink = dir.path().join("link.txt");
            std::os::unix::fs::symlink(markdown, &symlink).expect("link");
            assert!(read(&[symlink]).is_err());
        }
    }
}
