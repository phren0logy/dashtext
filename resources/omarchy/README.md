# Dashtext on Omarchy

This guide covers the Omarchy fork of [Josh Thomas’s Dashtext](https://github.com/joshuadavidthomas/dashtext). If you use Apple devices, please try [Drafts](https://getdrafts.com/), the app that inspired Dashtext, and consider a [Drafts Pro subscription](https://docs.getdrafts.com/draftspro) to support Agile Tortoise.

Install Dashtext on your PATH and run these commands from an active Lua-based Omarchy session. The integration uses Python 3 from the Arch package named python. The regular app works without it.

    dashtext doctor
    dashtext omarchy setup --dry-run
    dashtext omarchy setup

The preview prints file paths and shortcut conflicts without writing configuration. Setup asks Omarchy for its current keyboard shortcuts, checks raw Hyprland bindings too, and skips occupied combinations by default. Run setup again to pick up newly available shortcuts. The doctor command reports missing executables, broken managed files, shortcut conflicts and compositor errors.

| Shortcut | Action |
| --- | --- |
| Super+D | Bring Quick Capture here, or dismiss it while it has focus |
| Super+Alt+D | Open Inbox |
| Super+Alt+Shift+D | Find a draft by title or tag |
| Super+Shift+V | Save clipboard text to Inbox |
| Super+Alt+Shift+V | Save selected text to Inbox |
| Super+Shift+W | Resume the scratchpad (opt in below) |

Press Super+D again or Esc to keep unfinished text, tags and flag for next time. Ctrl+Enter saves to Inbox. Closing Quick Capture returns focus to the previous visible window on this workspace. Explicit `dashtext capture` calls always open or focus the panel.

Run `dashtext scratchpad` to resume the same draft across sessions. Dashtext creates a pinned Inbox draft on first use. Edit its title, archive it or unpin it without losing the link. It uses normal autosave and version history. Moving the scratchpad to Trash leaves it there and starts a new one on the next request.

To open it with Super+Shift+W, preview and apply this optional change. It replaces the stock Omawrite launcher or uses a free combination. Other bindings are skipped. Omawrite stays installed and Markdown file associations stay intact.

    dashtext omarchy setup --scratchpad --dry-run
    dashtext omarchy setup --scratchpad

Setup remembers your choice on upgrade. Use `dashtext omarchy setup --no-scratchpad` to restore the underlying binding. If you previously added a custom Super+Shift+W override in `~/.config/hypr/bindings.lua`, remove that line first to let setup manage the key.

Clipboard and selection capture use wl-clipboard and libnotify. The selection shortcut reads the Wayland primary selection on demand and leaves the clipboard alone. The launcher shows pinned drafts first, followed by recent drafts. Search excludes Trash. Numbered rows distinguish identical titles. By default Dashtext uses the Omarchy menu when available and falls back to [Walker's dmenu mode](https://github.com/abenz1267/walker). Run either picker directly with the commands below.

    dashtext omarchy search
    dashtext omarchy search --walker

The native picker displays 100 drafts at a time to fit Omarchy's command length limit. Use the next and previous rows to change pages. Walker searches the entire list at once. Opening either picker shares titles and tags with the local launcher. Omarchy's menu may expose them in local command arguments.

## Quickshell widget

Run `dashtext omarchy widget install` from a running Omarchy shell. This adds Dashtext to the right side of the bar. Repeat after upgrading to refresh the plugin files. Omarchy preserves your placement. The installer stops if it finds local edits.

Click the count for Inbox, right-click for Quick Capture, or middle-click to search. The chevron opens Quick Capture, Scratchpad, Today’s Note, Search and up to three pinned and five recent drafts. Navigate with the arrow keys, J/K or Tab. Press Enter or Space to open an item and Esc to close the menu. The widget requests titles only when the menu opens and clears the list when it closes. Trash stays hidden. Opening Search still passes titles to your local launcher.

A dot marks unfinished capture text. A brief confirmation shows where a capture was saved. The widget checks `dashtext list --widget-state` at startup and when the menu opens. Local save events refresh it immediately, even when the 30-second fallback timer is disabled. These events contain no draft titles or text.

Hide titles for screen sharing, disable periodic checks or turn off save confirmations independently. Each option accepts `true` to restore the default.

```sh
omarchy bar set phren0logy.dashtext showTitles false --json
omarchy bar set phren0logy.dashtext autoRefresh false --json
omarchy bar set phren0logy.dashtext confirmSaves false --json
```

The chevron and hover marker follow Omarchy’s animation settings and accent color. The timer pauses while the widget is hidden or covered by a fullscreen window. No Dashtext background service is required.

Run `dashtext omarchy widget remove` to remove the widget independently of your shortcuts and theme integration.

## Optional Waybar indicator

Omarchy's default shell does not need Waybar. For an existing Waybar installation with one JSON or JSONC configuration object and a modules-right array, use the following command and then reload Waybar.

    dashtext omarchy setup --waybar

Click the Inbox count to open the Inbox, right-click to capture, or middle-click to search. The indicator refreshes every 30 seconds. If you maintain multiple bars or use includes, add a module named custom/dashtext to your preferred bar yourself. Its configuration is below.

    "custom/dashtext": {
      "exec": "dashtext omarchy waybar",
      "return-type": "json",
      "interval": 30,
      "on-click": "dashtext inbox",
      "on-click-right": "dashtext capture",
      "on-click-middle": "dashtext omarchy search"
    }

## Removal and recovery

    dashtext omarchy remove --dry-run
    dashtext omarchy remove

Setup adds a marked require line to ~/.config/hypr/hyprland.lua, creates ~/.config/hypr/dashtext.lua and ~/.config/omarchy/themed/dashtext.json.tpl, and stores checksums under ~/.local/state/dashtext/omarchy.json. It backs up edited desktop configurations beside the originals with a .dashtext-….bak suffix, reloads Hyprland, checks for errors and refreshes the theme. If validation fails, it rolls back its changes.

Removal deletes only the managed entries and files. It leaves backups, other settings, drafts and action files alone. Keep edits to personal bindings in a separate Lua file. If a managed file is edited, setup and removal stop so you can save your edits first. A manual installation can stay manual. To switch to managed setup, move your manual Lua and template files outside the configuration tree and remove the matching require line first.

## Live themes

Run `dashtext omarchy setup` again after upgrading to refresh the managed template. Dashtext reads the generated palette at `~/.local/state/omarchy/current/theme/dashtext.json`. Omarchy controls the window chrome, sidebar, list selection, buttons, text selection, Markdown highlighting and Quick Capture. The monospace editor and Quick Capture follow the font selected by `omarchy font set`. The editor’s other typefaces remain available in Settings.

An invalid palette keeps the last working theme. Removing the palette restores the saved appearance preference. The browser popup uses the browser’s system colors and has no access to desktop configuration files.

To test locally, run `just build --profile release-fast --locked` and `just test-themes`. This uses the headless Wayland test dependencies plus grim, Python 3 and Omarchy’s installed theme renderer. It renders each stock theme in a temporary home, switches themes with both windows open and checks the background pixels in each window.
