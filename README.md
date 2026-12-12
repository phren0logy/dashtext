# Dashtext

Quick capture for plain text, inspired by [Drafts](https://getdrafts.com/).

## About

Dashtext is a place to put text first and decide what to do with it later. Press a shortcut, type, save — the draft lands in your inbox. Come back when you have time to process it.

It is an open-source, cross-platform take on Drafts, written in Rust with [GPUI](https://www.gpui.rs/) and [GPUI Component](https://github.com/longbridge/gpui-component). Linux is the first-class target; macOS and Windows should work but are not yet tested.

> [!NOTE]
> This is an early, opinionated personal project. Version 0.4 is a ground-up rewrite; nothing from the Tauri-based 0.3 releases carries over, including their data.

## Features

![The drafts window: sidebar with Inbox, Flagged, Archive, All and Trash, the draft list and the editor](assets/drafts-window.png)

- **Quick capture window** — a small window for getting text down (a floating panel on macOS). `Ctrl+Enter` saves to the inbox; `Esc` closes it and keeps the text for next time, even across restarts.
- **Inbox, Flagged, Archive, All and Trash** — drafts live in one folder at a time; flags work across folders. The trash empties itself after 30 days.
- **An editor that stays out of the way** — every draft is plain Markdown text. It saves as you type, the first line becomes the title, and empty drafts are discarded instead of piling up.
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

A second `dashtext` hands its request to the running instance, so `dashtext capture` opens instantly once the app is running.

### Organize drafts

Separate tags with commas. Search for `tag:work -tag:later` to include `work` and its subtags such as `work/notes`, excluding drafts tagged `later`. Quote the full token for spaces, as in `"tag:next week"`. Use `--tags` with either `new` or `clipboard`.

Press `Ctrl+Alt+N` to save a workspace. Choose a filter and sort by creation, modification or last access. Switch workspaces in the sidebar and edit or delete them from the Workspace menu. The last workspace reopens on launch. Use `dashtext inbox` to return to the unfiltered Inbox.

### Import and export

From the File menu, import a Markdown folder or export the visible drafts into a new timestamped folder. The CLI accepts a single file or a directory for import. For export, supply a new directory and optionally `--scope inbox`, `--scope archive`, `--scope flagged` or `--id UUID`. By default the CLI exports all drafts outside Trash.

Each exported `.md` file contains the original text. Keep the matching `.dashtext.json` file to preserve the draft ID, timestamps, tags, flag and archive status. Identical imports are skipped. A conflicting draft with the same ID stops the entire import. To import an edited copy as a separate draft, copy its Markdown file alone into a new folder and import that folder.

Plain Markdown imports scan subfolders for `.md` and `.markdown` files, skip symlinks, blanks and exact duplicates outside Trash, and use the file modification time. They go to Inbox.

**Before upgrading**, quit Dashtext and back up the entire data directory. Opening an older GPUI library upgrades its schema automatically. Earlier builds cannot read the upgraded library. Markdown exports omit history, workspaces and preferences.

### Global capture shortcut

Wayland does not let applications grab global shortcuts themselves, so bind one in your desktop environment to run `dashtext capture`:

- **GNOME**: Settings → Keyboard → Keyboard Shortcuts → Custom Shortcuts
- **KDE Plasma**: System Settings → Shortcuts → Add New → Command
- **Sway / i3**: `bindsym $mod+Shift+d exec dashtext capture`
- **Hyprland** (hyprlang): `bind = SUPER SHIFT, D, exec, dashtext capture`
- **Omarchy**: see [Omarchy integration](#omarchy-integration) below

### Omarchy integration

With Dashtext on your `PATH`, you can enable either or both integrations from the repository root.

After installing the Arch package, replace `resources` with `/usr/share/dashtext` in the Omarchy and shell action examples.

**Keyboard and window rules** (Lua-based Hyprland on Omarchy)

| Shortcut | Behavior |
| --- | --- |
| `Super+D` | Bring Quick Capture to the active workspace, centered and ready to type |
| `Super+Alt+D` | Open or focus the drafts window and switch to Inbox |
| `Super+Shift+V` | Save clipboard text directly to Inbox and show a notification |

The clipboard shortcut uses `wl-paste` and `notify-send`. Check for conflicts with `omarchy menu keybindings --print`. To change a shortcut, edit the bindings at the end of the installed Lua file.

```bash
install -Dm644 resources/omarchy/dashtext.lua ~/.config/hypr/dashtext.lua
```

Add `require("hypr.dashtext")` once at the end of `~/.config/hypr/hyprland.lua`, then run `hyprctl reload`. Only the capture window (`app.dashtext.Dashtext.capture`) gets the floating rule. Press `Ctrl+Enter` to save or `Esc` to keep the unfinished text for next time.

**Live theme**

```bash
install -Dm644 resources/omarchy/dashtext.json.tpl ~/.config/omarchy/themed/dashtext.json.tpl
omarchy theme refresh
```

Dashtext reads `~/.local/state/omarchy/current/theme/dashtext.json` and updates open windows when Omarchy switches themes. To restore system appearance, remove the template and run `omarchy theme refresh` again. To disable the shortcuts and window rules, remove the `require` line and reload Hyprland.

### Shell actions (Linux and macOS)

Open **Draft → Run Action…** or press `Ctrl+Shift+P`. Type to filter, use the arrow keys to choose an action, and press Enter to run it or Esc to cancel. Actions receive the current text, including edits waiting for autosave. Blank drafts and drafts in Trash are excluded.

On Linux, install the two optional examples from the repository root.

```bash
actions="${XDG_CONFIG_HOME:-$HOME/.config}/dashtext/actions"
mkdir -p "$actions"
cp -n resources/actions/* "$actions/"
```

- **Append to daily note** appends to `~/Documents/Daily/YYYY-MM-DD.md`. Set `DASHTEXT_NOTES_DIR` to choose another folder.
- **Copy to clipboard** uses `wl-copy` from `wl-clipboard` on Wayland.

To add an action, put an executable script with a shebang in that directory. On macOS use `~/Library/Application Support/app.dashtext.Dashtext/actions/`. The picker reads the directory each time it opens and uses filenames as labels. Hidden files and symlinks are skipped.

**Only install scripts you trust.** They run with your user permissions and receive the full draft on standard input. Dashtext leaves the draft unchanged, discards stdout and stderr, and reports success or failure from the exit status.

### Keyboard shortcuts

| Command | Shortcut |
| --- | --- |
| New draft | `Ctrl+N` |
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

On Omarchy or x86-64 Arch Linux, run these commands from this checkout with Rust, Git, `base-devel` and `just` installed.

```bash
just package-arch
sudo pacman -U target/arch/dashtext-0.4.0-1-x86_64.pkg.tar.zst
```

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

- Multi-step actions and templates alongside the existing shell actions
- Global shortcuts via the XDG GlobalShortcuts portal
- A capture API for external tools
- Sync and eventually mobile apps

## Contributing

PRs are welcome, though I may be slow to review. The code is a Cargo workspace:

- `crates/dashtext-core` — the draft model and SQLite storage, with no UI dependencies
- `crates/dashtext` — the desktop app (GPUI and GPUI Component)

The toolchains and tools come from [devenv](https://devenv.sh/), so you need [Nix](https://nixos.org/download/) and devenv. [direnv](https://direnv.net/) is optional: with it, `direnv allow` loads the environment whenever you `cd` into the repository. Without it, run `devenv shell`.

Run `just` to see the development commands (`just test`, `just clippy`, `just fmt`), and `devenv test` to run everything CI checks.

## Acknowledgments

Inspired by [Drafts](https://getdrafts.com/) by Agile Tortoise.

## License

Dashtext is licensed under the Apache License, Version 2.0. See the [`LICENSE`](LICENSE) file for more information.
