# Send to Dashtext

## Edit a file in place

Select a single local Markdown file. On Linux, use **Open With → Edit Markdown in Dashtext**. On Mac, choose **Open With → Dashtext** in Finder. On Windows, install the shortcuts below and use **Send to → Edit Markdown in Dashtext**. You can also run `dashtext markdown open -- notes.md`. The file stays outside the Inbox. Save explicitly to update the original.

## Review before saving

Use `dashtext capture --stdin` for a pipe or `dashtext capture --files one.md two.txt` for files. Up to 16 regular .txt, .md or .markdown files open together in order, separated by a blank line. Input must be nonblank UTF-8 without NUL bytes, up to 1 MiB including separators. If a capture is unfinished, Enter appends and Esc declines the incoming text. Save with Ctrl+Enter or Command+Enter on Mac.

A running instance acknowledges delivery before you decide what to save. A new process can stay open with the app. Keep your source until you confirm the result. Unfinished captures can be stored locally for recovery. Saved drafts follow your sync settings. Clipboard managers may keep copied text.

## Review with AI

If `dashtext capture --help` lists `--ai`, add it to any one input option.

| Input | Command |
| --- | --- |
| Copied text | `dashtext capture --ai --clipboard` |
| Wayland selection | `dashtext capture --ai --primary` |
| Text file | `dashtext capture --ai --files notes.md` |
| Pipe | `git diff --stat \| dashtext capture --ai --stdin` |

On Wayland, install `wl-clipboard` for clipboard and selection input. The shorter `dashtext clipboard` command saves immediately to Inbox.

[Review the selection and provider](../actions.md#edit-text-from-another-app) before choosing **Generate**. The edit limit is 64 KiB. Press **Enter** to copy the result and paste it back yourself.

## macOS

Use [Services](mac/README.md) to send selected text to the Inbox or review it in Quick Capture.

## Windows

From the portable app folder, run `.\Install-SendTo.ps1` in PowerShell. In Explorer, select text files, then **Show more options → Send to → Review in Dashtext**. Run `.\Install-SendTo.ps1 -Remove` before moving or deleting the app. The script leaves unrelated shortcuts alone.

## Linux

Choose **Open With → Review in Dashtext** or run `dashtext-share --review -- notes.md`. For a Wayland selection, try `wl-paste --primary --no-newline | dashtext capture --stdin`.

For immediate capture, in your Linux file manager, select one or more local UTF-8 text or Markdown files and choose **Open With → Send to Dashtext**. Each file becomes a separate draft, including trailing spaces and newlines. Source files remain unchanged. The desktop entry is hidden from the normal app launcher. If `notify-send` is installed, it reports how many drafts were saved.

The Arch package installs the desktop entry and `dashtext-share`. To try it from a checkout with a matching `dashtext` on your PATH, run these commands from the repository root. Make sure `~/.local/bin` is on the desktop session's PATH.

```sh
install -Dm755 resources/share/dashtext-share ~/.local/bin/dashtext-share
install -Dm644 -t "${XDG_DATA_HOME:-$HOME/.local/share}/applications" resources/share/*.desktop
update-desktop-database "${XDG_DATA_HOME:-$HOME/.local/share}/applications"
```

## Shell pipelines

```sh
printf 'One thing to remember\n' | dashtext-share --flag --tags 'inbox,work'
dashtext-share --tags research -- 'Field notes.md' 'Another note.txt'
git diff --stat | dashtext-share --tee --tags project | less
```

The command prints a draft ID per file by default. Use `--` before paths beginning with a dash. `--tee` copies stdin to stdout as it arrives and saves a draft after the stream finishes. It uses a temporary file with private permissions, removed on exit. A downstream command that quits early may interrupt the stream before capture. In Bash, use `set -o pipefail` to catch failed steps.

Empty, whitespace-only or invalid UTF-8 input fails. Paths are checked before the first capture. If a later file fails during capture, the helper reports how many previous files already succeeded. Files with identical text create separate drafts. Use Markdown import instead to detect duplicates or restore metadata.

For the isolated Linux integration test, build Dashtext and run `resources/share/tests/integration.sh` from the project root. Set `DASHTEXT_BIN` to override `target/release-fast/dashtext` and `DASHTEXT_SHARE` to override the checkout helper.
