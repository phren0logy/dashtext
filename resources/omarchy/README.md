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

Super+D brings Quick Capture above other floating windows on the current workspace. Press Super+D again or Esc to keep unfinished text, tags and flag for next time. Ctrl+Enter saves to Inbox. Closing Quick Capture returns focus to the previous visible window on this workspace. Explicit `dashtext capture` calls always open or focus the panel.

Run `dashtext scratchpad` to resume the same draft across sessions. Dashtext creates a pinned Inbox draft on first use. Edit its title, archive it or unpin it without losing the link. It uses normal autosave and version history. Moving the scratchpad to Trash leaves it there and starts a new one on the next request.

To open it with Super+Shift+W, preview and apply this optional change. It replaces the stock Omawrite launcher or uses a free combination. Other bindings are skipped. Omawrite stays installed and Markdown file associations stay intact.

    dashtext omarchy setup --scratchpad --dry-run
    dashtext omarchy setup --scratchpad

Setup remembers your choice on upgrade. Use `dashtext omarchy setup --no-scratchpad` to restore the underlying binding. If you previously added a custom Super+Shift+W override in `~/.config/hypr/bindings.lua`, remove that line first to let setup manage the key.

For a compact editor, run `dashtext omarchy setup --scratchpad --floating-scratchpad`. Press Super+Shift+W to show it on the current workspace. Press the shortcut again while focused, or press Esc, to save and close it. The normal drafts window stays open. Use `--no-floating-scratchpad` to restore the full editor shortcut. To open the compact window directly, run `dashtext scratchpad --floating`.

Press Ctrl+Enter in the compact editor to send the note to Inbox and unpin it. Its links, tags and history stay intact. The next Scratchpad starts fresh. You can also run `dashtext scratchpad --promote` without opening a window.

To append selected Wayland text without switching windows, run `dashtext scratchpad --append-selection`. This requires `wl-clipboard`. The existing Super+Alt+Shift+V shortcut still sends the selection to a separate Inbox draft.

For a subtle pop-in when the scratchpad shortcut starts a new Dashtext process, use `dashtext omarchy setup --scratchpad --scratchpad-animation`. Hyprland applies the rule to that process. Reusing an existing window or forwarding to an already running process uses normal window behavior. Global animation settings still apply. Use `--no-scratchpad-animation` to turn the effect off.

Press Ctrl+Shift+T to edit tags or return to the text. The guide shows available keys as you type. Use ↑ and ↓ to select a match, then Enter to add it. Tab also completes a typed prefix. Press F1 for all shortcuts.

## Customize global shortcuts

After setup, edit shortcuts in Dashtext Settings or pass a JSON object with just the actions you want to change. Preview a change first.

    dashtext omarchy shortcuts
    dashtext omarchy shortcuts --set '{"capture":"SUPER + ALT + F8","selection":""}' --dry-run
    dashtext omarchy shortcuts --set '{"capture":"SUPER + ALT + F8","selection":""}'

Use `capture`, `inbox`, `scratchpad`, `search`, `clipboard` or `selection`. Combine one or more of Super, Ctrl, Alt and Shift with a letter, digit, F1–F24, Space or Return. An empty string disables the shortcut. A single update can swap two keys. Duplicate or occupied assignments stop the whole edit, with the same Omawrite exception for Scratchpad as above. Explicit changes survive future setup runs.

## Omarchy menu and search

Run `dashtext omarchy menu install` to add or refresh the Dashtext submenu. Open it with `omarchy menu summon dashtext`. The installer preserves unrelated entries and comments in `~/.config/omarchy/extensions/omarchy-menu.jsonc`. Local changes to the managed block stop installation or removal. Run `dashtext omarchy menu remove` to undo it.

If `dashtext capture --help` lists `--ai`, choose **Edit selection with AI…** or **Edit clipboard with AI…**. Check the selection and provider, then press **Generate**. Press **Enter** to copy the result and paste it yourself. The existing clipboard and selection shortcuts still save immediately.

Clipboard and selection capture use wl-clipboard and libnotify. The selection shortcut reads the Wayland primary selection on demand and leaves the clipboard alone. The launcher shows pinned drafts first, followed by recent drafts. Search excludes Trash. Numbered rows distinguish identical titles. By default Dashtext uses the Omarchy menu when available and falls back to [Walker's dmenu mode](https://github.com/abenz1267/walker). Run either picker directly with the commands below.

    dashtext omarchy search
    dashtext omarchy search --walker

The native picker displays 100 drafts at a time to fit Omarchy's command length limit. Use the next and previous rows to change pages. Walker searches the entire list at once. Opening either picker shares titles and tags with the local launcher. Omarchy's menu may expose them in local command arguments.

## Quickshell widget

Run `dashtext omarchy widget install` from a running Omarchy shell. This adds Dashtext to the right side of the bar. Repeat after upgrading to refresh the plugin files. Omarchy preserves your placement. The installer stops if it finds local edits.

Click the count for Inbox, right-click for Quick Capture, or middle-click to search. The chevron opens Quick Capture, Scratchpad, Today’s Note, Search and up to three pinned and five recent drafts. Navigate with the arrow keys, J/K or Tab. Press Enter or Space to open an item and Esc to close the menu. The widget requests titles only when the menu opens and clears the list when it closes. Trash stays hidden. Opening Search still passes titles to your local launcher.

Choose **Capture from clipboard history…** to view up to ten text previews from Omarchy’s local clipboard history. Choose one to save it to Inbox without changing the clipboard. Dashtext reads history only on request, excludes images and entries marked sensitive, and clears previews when the menu closes. If the history changes before you choose, reopen it to see the new list. Turning off `showTitles` also hides this feature. Other clips may still contain private information.

The widget uses Python 3 to limit how much data it reads. It stops stalled reads after two seconds. Closing the menu cancels pending title and clipboard reads.

A dot marks unfinished capture text. A brief confirmation shows where a capture was saved. Dashtext sends local change events without draft titles or text. The widget also checks the Inbox count and pending capture at startup, when you open the menu, when the bar reappears and when you return after a minute of inactivity.

Hide titles for screen sharing or turn off save confirmations independently. Each option accepts `true` to restore the default.

```sh
omarchy bar set phren0logy.dashtext showTitles false --json
omarchy bar set phren0logy.dashtext confirmSaves false --json
```

Open the widget menu to see navigation keys and configured shortcuts for Quick Capture, Scratchpad and Search. Disabled or skipped shortcuts stay hidden. The widget reads the managed bindings on open. It does not register new keys.

The bundled widget includes all 50 current Omarchy languages and mirrors icon spacing for right-to-left text. The chevron and hover marker follow Omarchy’s animation settings and accent color. The widget skips checks while hidden, locked or covered by a fullscreen window. It no longer polls on a timer. No Dashtext background service is required.

Run `dashtext omarchy widget remove` to remove the widget independently of your shortcuts and theme integration.

### Install with Omarchy’s plugin manager

Install Dashtext for Omarchy 0.6.0 or later on your PATH. Use only one widget installation method. Before switching, save local changes and note the bar placement. Remove an app-managed copy with `dashtext omarchy widget remove` or a bundle with `omarchy plugin remove phren0logy.dashtext`.

Review the [standalone widget](https://github.com/phren0logy/omarchy-dashtext), then install it from Git.

    omarchy plugin add https://github.com/phren0logy/omarchy-dashtext.git --enable

Update with `omarchy plugin update phren0logy.dashtext`. Remove with `omarchy plugin remove phren0logy.dashtext`. Your drafts stay in place.

For offline installation, download the matching `phren0logy.dashtext.bundle` release asset. From its directory, run the following command.

    omarchy plugin add "$PWD/phren0logy.dashtext.bundle" --enable

The bundle contains only the widget. Each bundle is a standalone Git snapshot. To upgrade a bundle installation, remove it with `omarchy plugin remove phren0logy.dashtext` and add the new bundle. Keep any personal changes before removing it.

From a checkout, `tools/package-plugin dist` creates both the Git bundle and a tarball for inspection or manual staging. The plugin manager expects a Git source with the manifest at its root.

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

## Sway

On Sway, add these lines to `~/.config/sway/config` and reload the configuration. Replace Mod4+Mod1+n (Super+Alt+N) if it’s taken. The shortcut brings an existing Quick Capture panel to the current workspace and focuses it, or opens a new one. Press Esc to dismiss it.

```sway
for_window [app_id="^app\.dashtext\.Dashtext\.(capture|scratchpad)$"] floating enable, move position center
bindsym Mod4+Mod1+n exec "swaymsg -q '[app_id=^app\\.dashtext\\.Dashtext\\.capture$] move window to workspace current, move position center, focus' || dashtext capture"
```

On other Wayland compositors, match `app.dashtext.Dashtext.capture` for Quick Capture and `app.dashtext.Dashtext.scratchpad` for the compact Scratchpad. Keep the regular editor’s window rules separate.

## Removal and recovery

    dashtext omarchy remove --dry-run
    dashtext omarchy remove

Setup adds a marked require line to ~/.config/hypr/hyprland.lua, creates ~/.config/hypr/dashtext.lua and ~/.config/omarchy/themed/dashtext.json.tpl, and stores checksums under ~/.local/state/dashtext/omarchy.json. It backs up edited desktop configurations beside the originals with a .dashtext-….bak suffix, reloads Hyprland, checks for errors and refreshes the theme. If validation fails, it rolls back its changes.

Removal deletes only the managed entries and files. It leaves backups, other settings, drafts and action files alone. Keep edits to personal bindings in a separate Lua file. If a managed file is edited, setup and removal stop so you can save your edits first. A manual installation can stay manual. To switch to managed setup, move your manual Lua and template files outside the configuration tree and remove the matching require line first.

## Live themes

Dashtext follows `~/.local/state/omarchy/current/theme/colors.toml` on startup and when the theme changes. This works without running setup or changing any Hyprland bindings. If Omarchy generates a `dashtext.json` in the same folder, that palette takes precedence. Run `dashtext omarchy setup` again after upgrading to refresh the managed template.

Omarchy controls the window chrome, sidebar, list selection, buttons, text selection, Markdown highlighting and Quick Capture. The monospace editor and Quick Capture follow the font selected by `omarchy font set`. The editor’s other typefaces remain available in Settings.

Setup adds Dashtext to Omarchy’s Papercraft and Arcade icon sets under `~/.config/omarchy/icons/`. The launcher icon follows theme changes. Existing custom icons and templates stay in place. For older per-user installs, setup moves the stock Dashtext SVG from the hicolor path to `$XDG_DATA_HOME/icons/app.dashtext.Dashtext.svg` (by default `~/.local/share/icons/app.dashtext.Dashtext.svg`). It stays there as a fallback for the Original set and after removal.

Draft and workspace changes use a 100 ms fade. Dashtext skips the fade when Omarchy disables animations or you choose **Reduce motion** in Dashtext Settings.

An invalid palette keeps the last working theme. Removing the generated palette falls back to Omarchy’s colors. If neither file is present, Dashtext uses your saved appearance preference. The browser popup uses the browser’s system colors and has no access to desktop configuration files.

To test locally, run `just build --profile release-fast --locked` and `just test-themes`. This uses the headless Wayland test dependencies plus grim, Python 3 and Omarchy’s installed theme renderer. It renders each stock theme in a temporary home, switches themes with both windows open and checks the background pixels in each window.
