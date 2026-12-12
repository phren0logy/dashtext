# Send to Dashtext

In your Linux file manager, select one or more local UTF-8 text or Markdown files and choose **Open With → Send to Dashtext**. Each file becomes a separate draft, including trailing spaces and newlines. Source files remain unchanged. The desktop entry is hidden from the normal app launcher. If `notify-send` is installed, it reports how many drafts were saved.

The Arch package installs the desktop entry and `dashtext-share`. To try it from a checkout with a matching `dashtext` on your PATH, run these commands from the repository root. Make sure `~/.local/bin` is on the desktop session's PATH.

```sh
install -Dm755 resources/share/dashtext-share ~/.local/bin/dashtext-share
install -Dm644 resources/share/app.dashtext.Dashtext.Share.desktop \
  "${XDG_DATA_HOME:-$HOME/.local/share}/applications/app.dashtext.Dashtext.Share.desktop"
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
