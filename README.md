# Dashtext for Omarchy

Dashtext for Omarchy is a fork of [Dashtext](https://github.com/joshuadavidthomas/dashtext), created by **Josh Thomas**. We’re grateful to Josh for the native desktop app, quick capture window, and local draft library. This fork brings those tools to Omarchy with desktop shortcuts, theme integration, and Arch packaging.

## Support the original Drafts app

[Drafts](https://getdrafts.com/) by **Agile Tortoise** inspired the workflow we love here. Capture a thought immediately, then decide later whether to turn it into a task, send it to someone, or keep writing.

If you use an iPhone, iPad, or Mac, please **[download Drafts](https://getdrafts.com/) and consider subscribing to [Drafts Pro](https://docs.getdrafts.com/draftspro)** in the app. Your subscription supports the people who created Drafts and funds its continued development.

## About this fork

This fork shares the original Dashtext library location, application ID, and `dashtext` command. The Arch package is named `dashtext-omarchy` and conflicts with the original package.

It is an open-source, cross-platform take on Drafts, written in Rust with [GPUI](https://www.gpui.rs/) and [GPUI Component](https://github.com/longbridge/gpui-component). Linux is the first-class target; macOS and Windows should work but are not yet tested.

> [!NOTE]
> Back up your library before changing builds. The native GPUI app can upgrade earlier GPUI databases. It cannot import the Tauri 0.3 database directly.

## Features

![The drafts window: sidebar with Inbox, Flagged, Archive, All and Trash, the draft list and the editor](assets/drafts-window.png)

When you first open a new library, start typing immediately or choose **Add two examples** to try a Markdown checklist and a short note. Both drafts have the `example` tag so you can find and delete them later.

- **Quick capture window** — a small window for getting text down (a floating panel on macOS). `Ctrl+Enter` saves to the inbox; `Esc` keeps the text, tags and flag together for next time, even across restarts. If a save fails, the window stays open so you can retry or copy the text.
- **Inbox, Flagged, Archive, All and Trash** — drafts live in one folder at a time; flags work across folders. The trash empties itself after 30 days.
- **An editor that stays out of the way** — every draft is plain Markdown text. It saves as you type, the first line becomes the title, and erasing a saved draft moves its last nonempty version to Trash when you leave it.
- **Tiled windows** — in a narrow tile, use `Ctrl+F` to browse the library and Enter to return to the editor. `Ctrl+Shift+B` toggles the library at any width.
- **Search** — words must all match, `"quoted phrases"` match exactly, `-word` excludes.
- **Tags and workspaces** — tag drafts during capture or later. Save a filter, sort order and list preview preference as a workspace.
- **Markdown** — write with syntax highlighting and press `Ctrl+P` for a rendered preview.
- **Version history** — restore any of the last 100 saved text changes. Restoring keeps the newer text in history. Permanently deleting a draft clears its history.
- **Settings** — choose the editor font size, appearance and how many minutes of inactivity should start a new draft. Set the interval to zero to disable it. An active Omarchy theme takes precedence over the appearance setting.
- **Command line** — `dashtext capture` opens the capture window in the running app; `dashtext new` adds a draft without opening anything.

![The quick capture window over the drafts window](assets/quick-capture.png)

## Usage

```text
dashtext                      Open the drafts window
dashtext list --json          List draft metadata, pinned first
dashtext open UUID            Open a specific draft in the running app
dashtext append UUID "Milk"   Append a line or use --prepend
dashtext daily                Open or create today’s note
dashtext scratchpad           Resume a persistent scratchpad, pinned on creation
dashtext inbox                Switch to Inbox, even from another folder
dashtext capture              Open the quick capture window
dashtext clipboard            Save Wayland clipboard text to Inbox (Linux)
dashtext clipboard --primary  Save the current Wayland selection instead
dashtext new "Call Sam"       Add a draft to the inbox
dashtext new --tags "work/notes, calls" "Call Sam"
dashtext import ~/Notes
dashtext export ~/Inbox-export --scope inbox
echo "from a pipe" | dashtext new --flag
```

On Linux, `dashtext clipboard` uses `wl-paste` from `wl-clipboard`. It reads text only when invoked, keeps whitespace and line breaks, and rejects empty or non-text clipboards. Add `--flag` to flag the draft. Like `dashtext new`, it prints the draft ID without opening a window.

Dashtext remembers your cursor in each draft. On Linux and Windows, choose **Settings → Last window → Stay ready** to keep the process available after closing the last window. Use **File → Quit** to exit completely. The default is to quit on close.

Quick Capture suggests **Paste** when empty, **+ #link** for a web URL, **Make checklist** for bullet lists and **+ #checklist** for Markdown tasks. Suggestions only act when you choose them. Drop up to 16 regular UTF-8 `.txt`, `.md` or `.markdown` files totaling up to 1 MiB onto either window to review them together before saving. Drop selected text or web links on the Omarchy bar widget to save directly to Inbox.

### Organize drafts

Separate tags with commas. Search for `tag:work -tag:later` to include `work` and its subtags such as `work/notes`, excluding drafts tagged `later`. Quote the full token for spaces, as in `"tag:next week"`. Use `--tags` with either `new` or `clipboard`.

Press `Ctrl+Alt+N` to save a workspace. Choose a filter and sort by creation, modification or last access. Switch workspaces in the sidebar and edit or delete them from the Workspace menu. The last workspace reopens on launch. Use `dashtext inbox` to return to the unfiltered Inbox.

**Quick Open** (`Ctrl+O`) searches titles and tags, including partial matches such as `strdmkt` for “Saturday market”. Press `Ctrl+Alt+P` to pin the current draft above recently accessed drafts. In Quick Capture use Append or Prepend to choose a destination. The new text starts on its own line, tags combine and existing flags stay set. Simultaneous external edits are preserved in separate copies tagged `conflict` in the Inbox.

**Select Drafts** (`Ctrl+Shift+U`) works on the current view. Click rows or press Enter to mark them. Toggle all matches selects or clears the filtered set. Add tags, move to Inbox, archive, or merge. Merge creates a new draft in view order, combines tags and flags, and archives the originals. The batch commits together.

**Draft links** use `dashtext://open/UUID`. Copy a link with `Ctrl+Alt+C` and paste it into another draft. The Links and Backlinks picker shows outgoing and incoming references. The Linux desktop entry handles these links. Use `dashtext open` with an ID or link from a terminal.

**Templates** are drafts tagged `template`. New from Template copies the content and other tags, replacing `[[date]]` and `[[time]]` with the local date and time. Today’s Note opens the same draft throughout the local day, creating a fresh one if the previous one is in Trash.

### Writing

Use the Format menu while the editor has focus. Click the brackets in a Markdown task to check it off. The live preview is read-only. Search returns to the library.

**Focus Mode** (`Ctrl+Shift+F`) hides navigation and centers the text. Choose a width of 60, 72 (default) or 90 columns in Settings, or use the full window. The measure follows your font size and shrinks to fit narrow tiles. Settings also lets you change the typeface and line spacing or select **Reduce motion** to skip the brief fades when switching drafts and workspaces.

### Import and export

From the File menu, import a Markdown folder or export the visible drafts into a new timestamped folder. The CLI accepts a single file or a directory for import. For export, supply a new directory and optionally `--scope inbox`, `--scope archive`, `--scope flagged` or `--id UUID`. By default the CLI exports all drafts outside Trash.

Each exported `.md` file contains the original text. Keep the matching `.dashtext.json` file to preserve the draft ID, timestamps, tags, flag and archive status. The desktop previews the batch before writing. When an imported file has a known ID with different text, you can skip conflicts or keep both copies. Keeping both assigns the incoming copy a fresh ID and preserves its tags, timestamps, flag and archive status. Existing drafts stay unchanged. Repeating the import skips copies whose text is already present outside Trash.

The CLI stops the entire batch on an unresolved conflict by default. Use `dashtext import <folder> --preview` for counts and conflicting IDs, then `--conflicts skip` or `--conflicts keep-both` to resolve the batch.

Plain Markdown imports scan subfolders for `.md` and `.markdown` files, skip symlinks, blanks and exact duplicates outside Trash, and use the file modification time. They go to Inbox.

**Before upgrading**, quit Dashtext and back up the entire data directory. Opening an older GPUI library upgrades its schema automatically. Earlier builds cannot read the upgraded library. Markdown exports omit history, workspaces and preferences.

### Back up and recover a library

**File → Recover from Backup…** or **Settings → Recover drafts…** opens the automatic snapshots and a file chooser. Pick a trusted backup to verify it and preview the differences. **Keep both versions** creates a separate draft for conflicting text or an original now in Trash. **Skip conflicts** keeps the local version. Repeated recovery skips matching copies. To preserve history, Trash and settings too, save the full library as a separate copy.

**File → Back Up Library…** saves a verified SQLite snapshot to a new timestamped file. You can keep working while it runs. The snapshot includes committed edits, Trash, versions, tags, settings, workspaces, action logs and stashed Quick Capture text. Keep the file private. Scripts and action definitions live separately in your configuration folder. Backups omit API clients and request receipts to prevent an old restore from granting access again.

```bash
dashtext backup ~/Documents/notes-backup.db
dashtext verify ~/Documents/notes-backup.db
dashtext restore ~/Documents/notes-backup.db --to ~/Documents/recovered.db
```

Without a filename, `dashtext verify` checks a temporary copy of the current library. It tests schema upgrades and checks database integrity, relationships and saved views. Use only trusted Dashtext libraries. Older GPUI files are upgraded on the copy.

For full recovery, quit Dashtext and stop the capture service if it is running. Preserve the existing data directory by moving it aside. Run `dashtext restore ~/Documents/notes-backup.db` without `--to` to recover into the standard location. Restore refuses to overwrite existing library files. Recreate API clients as needed.

Dashtext checks for a due backup on launch and hourly while running. By default it keeps 14 verified daily snapshots in the library’s `backups` directory. Settings shows the last successful automatic backup and lets you choose **Manual only**. Local backups contain draft text, history and Trash, so protect them like the library itself. A normal launch after an interruption reopens the last active draft at its latest autosave. Typing saves after a 400 ms pause or every two seconds during continuous editing. A sudden shutdown can still lose the last unsaved keystrokes.

For backups while the app is closed, the Arch package also includes an independent optional user timer. Run `systemctl --user enable --now dashtext-backup.timer` to schedule daily backups, or `systemctl --user disable --now dashtext-backup.timer` to stop them. `dashtext snapshot --keep 14` keeps the latest 14 automatic snapshots in the library’s `backups` directory after a successful write. Reserve filenames starting with `auto-` in that directory for the app. Copy backups off the device for protection against disk loss.

### Capture from other apps

The [Chromium and Firefox extension](resources/browser/README.md) captures a selection or page title with its source URL. It uses the local API described below. The [Linux share helper](resources/share/README.md) adds a file-manager action and a pipeline command. For example, `git diff | dashtext-share --tags review --tee | less` saves a copy and passes the original bytes to the pager. Use `dashtext new --verbatim` to keep trailing whitespace from standard input.

Dashtext has an optional **write-only local API**. The desktop works independently and starts no listener. Open **File → Capture API…** to create a named token, see activity or revoke access. The secret appears once. Anyone with it can add drafts while the service is running. Keep it out of documents, scripts and action files that you share.

For an Arch installation, use `systemctl --user start dashtext-capture.service` for the current session and `systemctl --user stop dashtext-capture.service` to stop. To opt in at login, run `systemctl --user enable --now dashtext-capture.service`. For a source build, run `dashtext api serve` in a separate terminal. The service binds only to `127.0.0.1`. Use `--port` to change the default port of 38471.

This Bash example creates a token for a client named Reader, saves a draft and lists the client's activity. The request sends the header through standard input to avoid putting the token in curl's arguments.

```bash
token=$(dashtext api create Reader)
printf 'Authorization: Bearer %s\\n' "$token" | curl --fail-with-body --header @- \\
  --header 'Content-Type: application/json' \\
  --header 'Idempotency-Key: reader-2026-001' \\
  --data-raw '{"content":"A passage to revisit","tags":["reading"],"source_url":"https://example.org/"}' \\
  http://127.0.0.1:38471/api/drafts
dashtext api list
dashtext api recent
unset token
```

`dashtext api list` shows ID, label, number of drafts and last successful capture. `dashtext api recent` reports the latest 25 receipts with timestamps, client labels and draft IDs. Run `dashtext api revoke ID` with the numeric ID to remove a token and its receipts. Existing drafts stay in the library.

**POST /api/drafts** accepts UTF-8 bodies up to 1 MiB with a bearer token.

| Content type | Body |
| --- | --- |
| `text/plain` | Draft text including leading and trailing whitespace. |
| `application/json` | Required `content` string. Optional `source`, `source_url` (HTTP or HTTPS), `created_at` (RFC 3339), `tags` (array of strings) and `flagged` (boolean). |
| `application/x-www-form-urlencoded` | Same fields. Separate tags with commas or repeat `tags`. Use `true` or `false` for `flagged`. |

The client label supplies the source when omitted. Search for `source:reader` or `"source:reading list"` and use `[[source]]` or `[[source_url]]` in actions. Markdown metadata sidecars preserve both fields.

A successful request returns HTTP 201 and a draft ID. An optional `Idempotency-Key` of 1–128 visible ASCII characters identifies a retry for that token. Reuse the same content type and identical body to receive HTTP 200 with the existing ID. A different payload for that key returns 409. Permanently deleting a draft or revoking the token removes its receipt.

Blank or invalid input returns 400, missing or revoked credentials 401, oversize input 413 and unsupported formats 415. Each token can create up to 60 drafts in a rolling minute. On 429, wait for the interval in `Retry-After` before trying again. On 503, retry later with the same key.

### Global capture shortcut

Wayland does not let applications grab global shortcuts themselves, so bind one in your desktop environment to run `dashtext capture`:

- **GNOME**: Settings → Keyboard → Keyboard Shortcuts → Custom Shortcuts
- **KDE Plasma**: System Settings → Shortcuts → Add New → Command
- **Sway / i3**: `bindsym $mod+Shift+d exec dashtext capture`
- **Hyprland** (hyprlang): `bind = SUPER SHIFT, D, exec, dashtext capture`
- **Omarchy**: see [Omarchy integration](#omarchy-integration) below

### Omarchy integration

After setup, choose **Settings → Shortcuts…** to change global bindings. Use `dashtext omarchy menu install` to add a Dashtext section to the Omarchy menu. See the [Omarchy guide](resources/omarchy/README.md) for optional Scratchpad animation, native plugin installation, clipboard history and removal.

Run `dashtext omarchy widget install` to add an optional Quickshell Inbox counter. Click to open the Inbox, right-click for Quick Capture, or middle-click to search. The chevron opens a keyboard-navigable menu with Scratchpad, Today’s Note, pinned drafts and recent drafts. A dot marks unfinished capture text. See [widget settings](resources/omarchy/README.md#quickshell-widget) to hide titles or stop periodic refreshes.

Install the package, then run `dashtext doctor` and `dashtext omarchy setup --dry-run` in a Lua-based Omarchy session. Run `dashtext omarchy setup` to add shortcuts, floating capture and live themes. Occupied bindings are skipped. Use `dashtext omarchy remove` to reverse setup. See the [integration guide](resources/omarchy/README.md) for existing manual installs, optional Waybar support and launcher behavior.

| Shortcut | Action |
| --- | --- |
| `Super+D` | Toggle Quick Capture on the current workspace |
| `Super+Shift+W` | Resume Scratchpad with `dashtext omarchy setup --scratchpad` |
| `Super+Alt+D` | Open Inbox |
| `Super+Alt+Shift+D` | Search draft titles and tags |
| `Super+Shift+V` | Save clipboard text to Inbox |
| `Super+Alt+Shift+V` | Save selected text to Inbox without changing the clipboard |

`dashtext omarchy search` uses the native menu when available. `dashtext omarchy search --walker` runs Walker directly. Both show draft titles and tags in the local launcher. The native menu passes these labels as local command arguments.

### Actions (Linux and macOS)

Press `Ctrl+Shift+P` or open **Draft → Run Action…**. Search by group or name, choose an action with the arrow keys and press Enter. Esc cancels. Dashtext saves pending edits first. Blank drafts and drafts in Trash are excluded.

**Preview before running.** Highlight an action and press `Ctrl+Enter` to review the steps, rendered text and destinations without running scripts, sending requests or writing files. The preview shortens long text, hides HTTP header values and shows only the HTTP origin. Results that depend on a script or server remain unknown until execution. Press Esc to cancel or Enter to run.

**Draft → Action Log…** (`Ctrl+Alt+L`) shows the last 25 completed attempts on the open draft. The library records only the action filename, time and success status against that draft. Clear the log here or permanently delete the draft to remove it. To retry, choose a run, then review the currently installed definition with the current text and selection. Running again starts at step one and can repeat earlier effects.

**Draft → Manage Actions…** creates a starter action, opens an existing definition in the default editor or reveals the actions folder. Save the file and reopen the picker to see changes. The folder is `$XDG_CONFIG_HOME/dashtext/actions` (usually `~/.config/dashtext/actions`) on Linux and `~/Library/Application Support/app.dashtext.Dashtext/actions/` on macOS.

**Review actions before installing them.** Actions can send text to websites, write files and run installed scripts with your user permissions. Importing a definition checks the structure and templates. It does not run the action or install scripts.

#### Try the examples

From the checkout on Linux, copy the examples you want. With the Arch package, use `/usr/share/dashtext/actions/*` as the source for all six examples.

```bash
actions="${XDG_CONFIG_HOME:-$HOME/.config}/dashtext/actions"
mkdir -p "$actions"
cp -n resources/actions/* "$actions/"
# Optional Omarchy launchers
cp -n resources/omarchy/actions/* "$actions/"
```

- **Append to daily note** writes to `~/Documents/Daily/YYYY-MM-DD.md`. Set `DASHTEXT_NOTES_DIR` to choose another folder.
- **Copy to clipboard** uses `wl-copy` from `wl-clipboard`.
- **Log and archive** writes a timestamped entry to `~/Documents/Dashtext/Log.md` and archives the draft on success.
- **Search the web for selection** sends selected text to DuckDuckGo through your default browser.
- **Open copy in editor** and **Read in terminal** open a private Markdown copy under `$XDG_RUNTIME_DIR/dashtext` using Omarchy's launchers. Copies last until the runtime directory is cleared. Edits to a copy stay separate from the original.

#### Build a multi-step action

Save this as `meeting.action.json` in the actions folder. It copies the title, appends the complete note to a Markdown file and archives it. The optional `shortcut` field assigns `Ctrl+Alt+1` in the drafts window. Slots 1–9 are available. Conflicting assignments disable that shortcut until you resolve them.

```json
{
  "name": "File meeting notes",
  "group": "Work",
  "shortcut": 1,
  "archive": true,
  "steps": [
    { "type": "copy", "text": "[[title]]" },
    { "type": "append", "path": "~/Documents/Meetings.md", "text": "## [[date]]\\n\\n[[draft]]\\n\\n" }
  ]
}
```

| Step | Behavior |
| --- | --- |
| `copy` | Copy `text` with `wl-copy` on Wayland or `pbcopy` on macOS. |
| `append` | Append `text` exactly, creating parent folders as needed. Use a fixed absolute or `~/` path. |
| `open_url` | Open the rendered HTTP or HTTPS `url` in the default browser. |
| `script` | Send `text` to the executable named by `script` in the actions folder. Its UTF-8 output becomes `[[result]]`. |
| `http` | GET the rendered `url`, or POST a plain-text `body` if supplied. Requires curl. Only 2xx responses succeed. The UTF-8 response becomes `[[result]]`. Requests time out after 30 seconds and have an 8 MiB response limit. |
| `replace` | Stage `text` as the new draft. Use `"text": "[[result]]"` after a script or HTTP step. Empty replacements are refused. |

For an HTTP step, optional `headers` override the default plain-text content type and may include template values. For example, use `"headers": {"Content-Type": "application/json"}` with `"body": "{\"note\":\"[[draft|json_escape]]\"}"`. The URL, headers and body travel to curl through standard input. Exported definitions contain every configured value, so keep secrets out of shared files.

The default `text` for copy, append and script is `[[draft]]`. Other tags include `[[title]]`, `[[first_line]]`, `[[body]]`, `[[selection]]`, `[[tags]]`, `[[uuid]]`, `[[created_at]]`, `[[updated_at]]`, `[[date]]`, `[[date|%Y-%m]]` and `[[time]]`. Chain filters as in `[[selection|trim|url_encode]]`. Other filters include `json_escape`, `html_escape`, `uppercase`, `lowercase` and `truncate:80`.

Steps read the original draft and selection. The last replacement and optional archive apply after all steps succeed, provided the same draft is still open and unchanged. The first failure stops execution. Earlier external effects such as appends and requests cannot be undone. Use Version History to recover previous draft text.

Standalone executable scripts with a shebang still receive the entire draft on standard input. Dashtext discards their output and reports the exit status. Hidden files and symlinks are skipped.

#### Manage action files from the terminal

Use the filename without `.action.json` for edit and export. New files and imports never overwrite existing files. Share any referenced scripts separately.

```bash
dashtext actions new meeting
dashtext actions edit meeting
dashtext actions list
dashtext actions check ./log.action.json
dashtext actions import ./log.action.json
dashtext actions export meeting ./meeting.action.json
```

### Processing your Inbox

Choose **Library → Process Inbox** or press `Ctrl+Alt+I`. Use `J` and `K` to move between drafts, `F` to toggle the flag, `A` to archive or `T` to move to Trash. Moving a draft advances to its neighbor. Press `Z` to undo the latest move. Press `Enter` to edit or `Esc` to exit. Single-letter commands only work while the processing bar has focus.

In Quick Capture, select the Tags field for suggestions from recently edited drafts. Type a prefix and press `Enter` to accept the first match, or click a suggestion. Press `Ctrl+Alt+D` to append the capture and its tags to Today’s Note in Dashtext.

### Keyboard shortcuts

| Command | Shortcut |
| --- | --- |
| Toggle library and editor | `Ctrl+Shift+B` |
| Quick Open / pin current draft | `Ctrl+O` / `Ctrl+Alt+P` |
| Append capture to Today’s Note | `Ctrl+Alt+D` |
| Process Inbox / undo last move | `Ctrl+Alt+I` / `Ctrl+Alt+Z` |
| Append / prepend in Quick Capture | `Ctrl+Shift+A` / `Ctrl+Shift+P` |
| Select Drafts | `Ctrl+Shift+U` |
| Copy link / browse links | `Ctrl+Alt+C` / `Ctrl+Alt+K` |
| Today’s Note / New from Template | `Ctrl+Alt+D` / `Ctrl+Alt+T` |
| Bold / italic / inline code | `Ctrl+B` / `Ctrl+I` / `Ctrl+E` |
| Heading / checklist | `Ctrl+Alt+H` / `Ctrl+Shift+X` |
| Find and replace | `Ctrl+Shift+R` |
| Split preview / focus mode | `Ctrl+Shift+M` / `Ctrl+Shift+F` |
| New draft | `Ctrl+N` |
| Save now or retry a failed save | `Ctrl+S` |
| Quick capture | `Ctrl+Shift+N` |
| Edit tags | `Ctrl+Shift+T` |
| New workspace | `Ctrl+Alt+N` |
| Markdown preview | `Ctrl+P` |
| Version history | `Ctrl+Shift+H` |
| Import folder / export visible drafts | `Ctrl+Shift+I` / `Ctrl+Shift+E` |
| Settings | `Ctrl+,` |
| Search drafts | `Ctrl+F` |
| Back to the list from the editor | `Esc` |
| Run action (Linux and macOS) | `Ctrl+Shift+P` |
| Flag / unflag | `Ctrl+Shift+L` |
| Archive / move to inbox | `Ctrl+Shift+A` |
| Move to trash / restore | `Ctrl+Shift+Backspace` |
| Delete permanently (in the trash) | `Ctrl+Shift+Delete` |
| Inbox, Flagged, Archive, All, Trash | `Ctrl+1` … `Ctrl+5` |
| Save capture | `Ctrl+Enter` |

On macOS, `Cmd` replaces `Ctrl`.

### Where your drafts live

Drafts are stored in a SQLite database following the XDG Base Directory specification:

| What | Linux |
| --- | --- |
| Draft library | `$XDG_DATA_HOME/dashtext/library.db` (usually `~/.local/share/dashtext/`) |
| Instance socket | `$XDG_RUNTIME_DIR/dashtext/dashtext.sock` |

macOS uses `~/Library/Application Support/app.dashtext.Dashtext/` and Windows uses `%APPDATA%\dashtext\Dashtext\data\`.

## Installation

Download the [0.6.0 beta for x86-64 Arch Linux](https://github.com/phren0logy/dashtext/releases/tag/v0.6.0) and follow the checksum and installation instructions there. The optional [Omarchy bar widget](https://github.com/phren0logy/omarchy-dashtext) can be installed and updated independently. [Watch Quick Capture and Recent in 11 seconds](https://github.com/phren0logy/omarchy-dashtext/releases/download/v0.6.1/dashtext-demo.mp4).

To build locally on Omarchy or x86-64 Arch Linux, run these commands from this checkout with Rust, Git, `base-devel`, `clang`, `cmake`, `just` and the [runtime dependencies](resources/arch/PKGBUILD) installed.

```bash
just package-arch
sudo pacman -U target/arch/dashtext-omarchy-0.6.0-1-x86_64.pkg.tar.zst
```

If you already installed Dashtext under `~/.local`, run `just upgrade-omarchy` from an updated checkout to rebuild and refresh the app and any managed widget and desktop integration together. For an existing trusted Arch package, use `tools/upgrade-omarchy path/to/package.pkg.tar.zst`. Quit Dashtext first. The first upgrade saves previous files under `~/.local/state/dashtext/` and records checksums to detect subsequent local edits. For a system installation, use pacman and repeat the integration commands you originally enabled.

Run `tools/update-omarchy` to check public GitHub releases. Add `--channel beta` to include prereleases. The command only downloads and applies an upgrade when you pass `--install` for a user-local installation. Quit Dashtext before installing. The updater checks GitHub’s SHA-256 digest before running the installer. It never runs in the background.

The package includes the desktop entry, icon, examples and optional Omarchy integration. Installing it leaves your keybindings and theme configuration alone.

### Other Linux distributions

Binaries are not published yet. To build from source you need [Rust](https://rustup.rs/) and the native libraries GPUI uses. On Debian or Ubuntu:

```bash
sudo apt install build-essential clang cmake pkg-config \
  libfontconfig-dev libfreetype-dev libwayland-dev \
  libx11-xcb-dev libxkbcommon-dev libxkbcommon-x11-dev libvulkan1
```

Then:

```bash
# From this checkout
cargo build --release
install -Dm755 target/release/dashtext ~/.local/bin/dashtext
install -Dm644 resources/linux/app.dashtext.Dashtext.desktop \
  ~/.local/share/applications/app.dashtext.Dashtext.desktop
install -Dm644 resources/linux/app.dashtext.Dashtext.svg ~/.local/share/icons/hicolor/scalable/apps/app.dashtext.Dashtext.svg
```

The desktop entry includes a *Quick Capture* action, so launchers and docks can open the capture window directly.

## Troubleshooting

### It feels slow

Dashtext draws with the GPU through Vulkan. Without a Vulkan driver (in many VMs and remote desktops, for example), it falls back to llvmpipe, which draws every frame on the CPU. Typing and scrolling then lag no matter how fast your CPU is, and Dashtext shows a *No GPU acceleration* notice. Set `DASHTEXT_ALLOW_EMULATED_GPU=1` to hide it.

- Run `vkcube` (from `vulkan-tools`) to check that Vulkan works.
- On machines with two GPUs, choose one with `DRI_PRIME=1`, or with `ZED_DEVICE_ID=0x…` using the device ID shown by `lspci -nn | grep VGA`. Dashtext uses Zed's renderer, so Zed's [GPU troubleshooting](https://zed.dev/docs/linux#zed-fails-to-open-windows) applies too.
- Debug builds are much slower than `cargo build --release`.

### Building runs out of memory

The release profile uses thin LTO with a single codegen unit. On small machines, build with `cargo build --profile release-fast` instead: it is still optimized, but it compiles in parallel without LTO.

## Roadmap

Tracked with [bd](https://github.com/steveyegge/beads) in `.beads/`. Highlights:

- Global shortcuts via the XDG GlobalShortcuts portal
- Signed browser extension distribution
- Sync and eventually mobile apps

## Contributing

The `omarchy` branch carries this distribution. Keep general fixes in focused commits. For a contribution to [upstream](https://github.com/joshuadavidthomas/dashtext), start a branch from the latest upstream main and cherry-pick only the relevant commits. Keep desktop-specific integration optional.

`just release-arch` builds a clean committed revision, source archive, checksums and both AUR recipes under `target/release-arch`. The Arch workflow prepares a draft release on a matching version tag. Manual runs build artifacts only. AUR publishing is opt-in and disabled by default. See [release instructions](resources/arch/README.md).

The code is a Cargo workspace:

- `crates/dashtext-core` — the draft model and SQLite storage, with no UI dependencies
- `crates/dashtext` — the desktop app (GPUI and GPUI Component)

The toolchains and tools come from [devenv](https://devenv.sh/), so you need [Nix](https://nixos.org/download/) and devenv. [direnv](https://direnv.net/) is optional: with it, `direnv allow` loads the environment whenever you `cd` into the repository. Without it, run `devenv shell`.

Run `just` to see the development commands (`just test`, `just clippy`, `just fmt`), and `devenv test` to run everything CI checks.

### Desktop verification

`tools/desktop-ci target/release-fast/dashtext` runs the desktop checks with Docker in a disposable Arch environment. It tests the installer, widget, real Wayland interactions and live theme changes at four display scales. `just benchmark-desktop` measures time to a mapped Quick Capture window, windowless resident memory and five seconds of idle CPU. Software rendering results can differ from a hardware session.

### Headless Wayland test

On Linux, build with `just build --profile release-fast --locked` and run `just test-wayland`. To check a packaged build, pass its extracted binary as the argument to `just test-wayland`. The test needs Sway, wtype, the SQLite CLI and a Vulkan driver. Mesa lavapipe works on machines without a GPU.

The test creates its own headless compositor, home directory, library and runtime sockets. It checks keyboard search in a narrow tile, forces database write failures, retries a save, recovers erased text from Trash and verifies that a flagged capture survives a restart. The temporary directory is removed when the test exits.

## License

Dashtext is licensed under the Apache License, Version 2.0. See the [`LICENSE`](LICENSE) file for more information.
