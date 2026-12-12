# Dashtext on Omarchy

This guide covers the Omarchy fork of [Josh Thomas’s Dashtext](https://github.com/joshuadavidthomas/dashtext). If you use Apple devices, please try [Drafts](https://getdrafts.com/), the app that inspired Dashtext, and consider a [Drafts Pro subscription](https://docs.getdrafts.com/draftspro) to support Agile Tortoise.

Install Dashtext on your PATH and run these commands from an active Lua-based Omarchy session. The integration uses Python 3 from the Arch package named python. The regular app works without it.

    dashtext doctor
    dashtext omarchy setup --dry-run
    dashtext omarchy setup

The preview prints file paths and shortcut conflicts without writing configuration. Setup asks Omarchy for its current keyboard shortcuts, checks raw Hyprland bindings too, and skips each occupied combination. It does not unbind other apps. Run setup again to pick up newly available shortcuts. The doctor command reports missing executables, broken managed files, shortcut conflicts and compositor errors.

| Shortcut | Action |
| --- | --- |
| Super+D | Bring Quick Capture to the active workspace |
| Super+Alt+D | Open Inbox |
| Super+Alt+Shift+D | Find a draft by title or tag |
| Super+Shift+V | Save clipboard text to Inbox |

Clipboard capture uses wl-clipboard and libnotify. The launcher shows pinned drafts first, followed by recent drafts. Search excludes Trash. Numbered rows distinguish identical titles. By default Dashtext uses the Omarchy menu when available and falls back to [Walker's dmenu mode](https://github.com/abenz1267/walker). Run either picker directly with the commands below.

    dashtext omarchy search
    dashtext omarchy search --walker

The native picker displays 100 drafts at a time to fit Omarchy's command length limit. Use the next and previous rows to change pages. Walker searches the entire list at once. Opening either picker shares titles and tags with the local launcher. Omarchy's menu may expose them in local command arguments.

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
