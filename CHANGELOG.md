# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project attempts to adhere to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

<!--
## [${version}]
### Added - for new features
### Changed - for changes in existing functionality
### Deprecated - for soon-to-be removed features
### Removed - for now removed features
### Fixed - for any bug fixes
### Security - in case of vulnerabilities
[${version}]: https://github.com/joshuadavidthomas/dashtext/releases/tag/v${version}
-->

## [Unreleased]

### Added

- **Select several drafts in the list.** Use Ctrl+click (Command+click on Mac), Shift+click, Shift with the arrow keys or Ctrl+A. Archive, Trash, Flag and Tags then apply to all of them, and one Undo reverses a move. You can also merge them.
- **Spoken messages.** Screen readers announce notices such as “Archived”, save errors and the number of selected drafts.

### Changed

- **Version History shows what changed.** The earlier version appears beside the current draft with changed words highlighted. Step through the changes with the arrow buttons. Compare and File History for Markdown files highlight changes too.
- Long drafts open faster, and typing in them uses less processor time and memory. Dashtext now uses GPUI Kit 1.1 with official GPUI. Building from source needs Rust 1.100 or later.
- Markdown Preview has rounded checkboxes and gray completed items.

### Fixed

- On Mac, the toolbar, Process Inbox bar and Focus Mode text no longer sit under the window’s close, minimize and zoom buttons.
- When you review or save a proposal, the buttons stay in view below a long file list or note. On iPhone, the result stays in view after saving.
- If you save a copy under a name that is already taken, Dashtext now says that it never replaces the existing file. The system’s save window may still offer to replace it.

## 0.15.0 — unreleased

Edit Markdown files in place, browse shared note folders and write with fewer interruptions. [Back up your library](README.md#back-up-and-recover-a-library) before upgrading.

### Added

- **Edit Markdown files in place.** Choose **File → Open Markdown…** for a local `.md` or `.markdown` file. It opens in its own window and stays out of your library and draft sync. Saving is explicit. Dashtext keeps the previous version, warns if the file changed on disk and lets you compare or restore earlier versions in **File History**.
- **Collections and Review.** Press **Ctrl+6** to browse a folder of Markdown notes, or **Ctrl+7** to review proposed changes and possible sync conflicts (Command on Mac). Filter by title, filename or `#tag`, compare a proposal with its source, then accept it into Inbox or reject it. Your decision never rewrites either file.
- **Save to a note folder.** In **Send To…**, press **0** to save text as a new note in an Open Knowledge Format (OKF) v0.3 inbox. If the folder is unavailable, the note waits in a local queue until you choose **Retry pending**. `dashtext okf` uses the same queue. Dashtext never replaces an existing note.
- **Writing modes.** Use **Format → Typewriter Mode** to keep the active line near the middle, or **Paragraph Focus** to dim the surrounding text. Change the draft text size with **Ctrl+=** and **Ctrl+-**, and reset it with **Ctrl+0** (Command on Mac).
- **Work with one section.** Jump between headings with **Ctrl+Page Up** and **Ctrl+Page Down** (Command on Mac). Select a whole section, copy it to a new draft or send it to T3 Code. The T3 link contains only a fixed instruction. Your text goes to the clipboard for you to paste. Copy the reply and review it in Dashtext before anything changes.
- **Pin append destinations.** In **Send To…**, press **F2**, then **D** to mark drafts you append to often.
- **Command-line tools.** `dashtext markdown` reads or replaces one section of a file. `dashtext --self-test` checks storage and editing offline in a temporary library.

### Changed

- Preview keeps your place when you show or hide it, follows the source when you stop scrolling and opens faster.
- Bold and italic work across several paragraphs, headings and list items. List markers and checkboxes stay outside the formatting, and one Undo reverses it.
- Lists pasted into a nested list or quote keep the surrounding indentation and quote markers. Tab aligns nested items with the parent’s text.
- **Review** shows how many drafts need a sync decision. You can copy the text or choose **Review later** without resolving the conflict.
- Dashtext follows the current Omarchy theme colors without running setup.
- Notes that start with YAML front matter now take their title from the Markdown body. Editing and exporting preserve the front matter.
- The append picker uses less memory with large libraries.
- Packages include the licences of the open-source libraries built into Dashtext.
- `tools/upgrade-omarchy` verifies a library backup before it replaces the app.

### Fixed

- Keep keyboard input working in the Omarchy package when another app adds a virtual keyboard and pointer.
- Prevent two copies from starting when Dashtext is launched twice at the same moment on Linux.
- Allow quitting when a blank draft still needs a sync decision.

### Security

- Update the libraries that handle encrypted connections, certificates and JSON data (`rustls`, `rustls-webpki` and `serde_json`) to include their published security fixes.

### Known limits

- The Omarchy package keeps the keyboard and pointer it chose at launch. If that input group disappears, restart Dashtext.
- The Flatpak does not include the virtual keyboard fix.
- On Windows, the share window opens and cancels correctly, but sending text to another app through it has not been tested. The tray icon and global shortcut were not retested for this release.
- The experimental iPhone app adds note folders, optional sync while open, dictation settings and encrypted library backups. It is available as source only.

## 0.14.0 — 2026-12-16

- Open **Send To…** with **Ctrl+Shift+D** (**Cmd+Shift+D** on Mac) in Quick Capture, the editor or result review. Send selected text or the reviewed result without changing the source.
- Copy, save plain text or Markdown, open a Markdown copy, or append to another draft. Press **F2** to put favorite destinations first without changing their numbers.
- Mac and Windows builds add the system share picker. The Windows adapter has been checked against the Windows APIs but still needs native testing.
- Added an experimental iPhone app in source, including foreground sync, dictation and text-only screenshot import. This release does not distribute an iOS binary.

## 0.13.2 — 2026-12-15

- Prevent Undo and Close Window from affecting the background draft while Quick Capture takes focus on Mac.
- Give editor toolbar buttons accessible names and keyboard shortcuts. Keep icons available in installed Mac and Windows development builds.
- Use Tab and Shift+Tab inside a quoted Markdown list without moving the quote markers or losing the caret.
- Keep remembered sync devices visible when Tailscale is unavailable.
- Wait longer before automatic checks after edits to large drafts. F7 still requests an immediate full check.
- Update tailnet-sync to 0.2.0 so incoming sync connections on macOS and Windows wait for data without spinning a CPU core.
- Isolate paired sync tests from live devices with a test-only protocol and port. The Wayland test runner rejects the old pairing options.
- Show connection problems and the last successful sync separately for each device.
- Keep Quick Capture open when Wayland needs it to hold the copied AI result until you paste.

## 0.13.1 — 2026-12-15

- Fix draft sync when macOS launches Dashtext from Finder or the Dock and the App Store version of Tailscale is installed.
- Reduce temporary memory use when mapping Harper suggestions to long drafts. Both proofreading modes still check the full text.
- Press Shift+Space in AI review to reject or restore the current change and move to the next. Enter still confirms the destination.
- Format selections containing backticks or surrounding spaces as inline Markdown code without losing the original text.

## 0.13.0 — 2026-12-14

- Toggle a live, read-only Markdown preview beside the editable text with the eye button, Ctrl+P or Command+P. The editor’s Shift+Ctrl+M or Shift+Command+M shortcut opens the same pane.
- Defer preview and word-count updates on drafts larger than 32 KiB while typing. Keep the caret and selection in view as the editor changes width.
- Continue blockquotes and quoted lists, indent list items with Tab, and preserve code examples when toggling tasks. Keep table navigation inside the table when prose follows it.
- Check American English spelling and grammar offline with Harper. Choose on demand (F7) or automatic checks after a pause. Review underlined suggestions, ignore an occurrence or add a word to the local dictionary.
- Right-click a writing suggestion for corrections or move between underlines with F8 and Shift+F8. Press F7 to review the selected suggestion.
- Find writing checks in keyboard help by searching for Harper, spelling or grammar. Shortcut searches also accept reordered modifiers.

## 0.12.2 — 2026-12-14

- Keep Quick Capture controls accessible in small windows and preserve the highlighted tag across focus changes.
- Route Mac editing and Close Window commands to the active capture panel, even above an open draft.
- Avoid opening an unrelated draft from an empty search. Format list rows as they become visible.
- Prevent held Enter from applying a suggestion. Show the review destination and the number of included changes.
- Improve editing instructions to preserve the difference between completed work and requests.

## 0.12.1 — 2026-12-14

- Process Inbox shortcuts now require the selected Inbox draft to match the editor. After a draft moves elsewhere, pressing T can no longer trash it from the old Inbox selection.

## 0.12.0 — 2026-12-14

- Edit an unsaved Quick Capture with Ctrl+J or Cmd+J. Copy the result or replace text without saving a draft.
- Capture from Clipboard selects just the new text when an unfinished capture is open.
- Open AI review from the clipboard, Wayland selection, files or stdin with `dashtext capture --ai` and an input option. The Omarchy menu offers selection and clipboard review.
- Save a writing profile with F8, switch with F9 and include it once with Shift+F8.
- Compare suggestions with P and N. Each retains your choices while review is open.
- Check the selected CLI with F7 using a fixed sample. Find editing shortcuts in the keyboard guide.
- Speed up narrowing searches, filtered list updates and large JSON listings. Jump to the first or last draft in Process Inbox with Home or End.

## 0.11.0 — 2026-12-13

- Review highlighted AI edits one change at a time. Use the arrow keys to navigate, Space to reject or restore a change and R to refine the instruction.
- Check which AI commands are installed and press F7 to list server models without sending draft text.
- Find unanswered questions and organize rough notes from the action picker. Find the Handoff now asks for explicit commitments only.
- Use a local or Tailscale model server or an installed AI CLI to edit the selected text or draft with Ctrl+J (Cmd+J on Mac). Review the suggestion before copying or saving.
- Save reusable instructions and assign shortcuts through `@ai`. Review one draft at a time in Process Inbox.
- Combine simple text filters with Draft → Text Actions…
- Preview a built-in transformation and choose where the result goes. Replace the source, copy it, append it or create an Inbox draft.
- Run built-in actions on Windows with the same picker, favorites, shortcuts and action log as Linux and Mac.

## 0.10.0 — 2026-12-13

- Review clipboard text, piped text or files in Quick Capture. Copy a selection or the whole draft from Edit.
- Send text from macOS Services, Windows Send To or Linux Open With. See [desktop sharing](resources/share/README.md).
- Sort lines, remove duplicate lines or toggle Markdown tasks with `dashtext filter`, without opening a library.
- Add Windows tray and shortcut controls, Mac Dock actions and a lighter sync check with tailnet-sync 0.1.5.

## 0.9.2 — 2026-12-13

- Export visible drafts with optional YAML frontmatter from the File menu or with `dashtext export DIR --frontmatter`. Plain Markdown remains the default.
- Bring an existing Quick Capture panel to the front on Omarchy. Show keyboard hints while choosing tags.
- Queue concurrent CLI appends so each writer sees the latest draft.
- Retry interrupted socket reads and writes during sync and limit each Tailscale command to four seconds without an external timer.
- Search, read, edit and tag drafts from the CLI. Run `dashtext skill install` for a local agent guide.
- Use `heddly` for system tags and suggestions.

## 0.9.1 — 2026-12-13

- Press F1 to search shortcuts. Quick Capture, Scratchpad, Inbox processing and the action picker show relevant keys.
- Follow Omarchy’s interface font and language. Widget 0.6.4 shows configured shortcuts and navigation hints in 50 languages.

- Quick Capture can open during another write when sync is already set up and no Trash needs purging.
- Refresh overdue peer discovery after waking from sleep.
- On Linux desktops without Omarchy, check the shortcut listener and find setup commands under **Settings → Shortcuts…**.
- Skip plain copies of conflicting drafts when importing Markdown with **Skip conflicts**.
- Reject backups with unreadable Quick Capture text. Keep the installation record accurate when upgrading older Omarchy icons.

## 0.9.0 — 2026-12-13

- Sync regular drafts automatically over Tailscale on native Linux. Review Trash conflicts from the keyboard and recover offline edits after permanent deletion.
- Limit automatic sync to untagged devices owned by the same Tailscale user. This also blocks shared devices missing sharing flags.
- Keep a flagged draft open when an edit fails to save. Retry the shortcut after fixing the error.
- Skip imported drafts with an all-zero ID during sync so other drafts can still transfer.
- Navigate Markdown table cells with Tab and Shift+Tab.
- Press G for local tags or O for Heddly while processing the Inbox.
- Clarify which app controls sharing excerpts with a suggestion provider.

## 0.8.2 — 2026-12-13

- Ignore repeated Heddly requests while the picker opens and keep late failures from interrupting a different draft.
- Continue Markdown lists with Enter. Press Enter on an empty item to finish.
- Find drafts with `is:untagged` or `is:tagged` and save the current search as a workspace.

## 0.8.1 — 2026-12-13

- Complete existing tags with Tab in Quick Capture and the Tags dialog.
- Open the shared Heddly picker for system tags. Local draft suggestions default to on when you open system tagging. Turn them off in Settings.

## 0.8.0 — 2026-12-13

- Toggle a floating Scratchpad, append the Wayland selection and send the pad to Inbox without losing its history.
- Complete tags with the keyboard, edit system tags directly and page through related items.
- Find suggested actions, search recent runs and apply a template to a selection.
- Resolve the Omarchy font in the background and release unused SQLite caches when resident windows close.

- Follow live Omarchy language and font size changes and Hyprland rounding. Add German, Spanish and French desktop labels.
- Translate the Quickshell widget and replace periodic checks with event-driven updates.
- Check Arch package contents, permissions and metadata before release.
- Save a capture before confirming system tags. Browse related drafts, file paths and URLs through Heddly.
- Keep the current field or picker focused when Quick Capture is requested again.
- Star actions and assign numbered shortcuts in the picker.
- Search headings in the live draft outline and toggle numbered Markdown tasks.
- Check browser packages, Flatpak metadata and upgrades from a previous Arch package.

## 0.7.1 pilot — 2026-12-13

- Switch between Quick Capture text and tags with `Ctrl+Shift+T`. Use the arrows and Enter to complete a tag.
- Suggest Heddly names during capture and edit a saved draft’s system tags separately.
- Toggle checkboxes, sort lines or remove duplicates in a selection or whole draft.
- Give draft titles more room and show how many labels are hidden. Screen readers get the full list.
- Reject backups with unreadable revision text before publishing or restoring them.

### Dashtext for Omarchy 0.5

- Find pinned and recent drafts, follow links, create daily notes and reuse templates.
- Append and prepend in Quick Capture. Select drafts to tag, move or merge together.
- Format Markdown, toggle tasks, find and replace, use focus mode and preview edits side by side.
- Set up and remove optional Omarchy integration, search with the native menu or Walker and show an Inbox count in Waybar.
- Capture browser selections with source links, share text files and preserve pipeline input.
- Schedule verified backups with retention and build versioned Arch and AUR artifacts.

### Fixed

- Adapt to narrow desktop tiles, show full tag rows and update Markdown colors when Omarchy changes themes.
- Keep erased drafts recoverable in Trash and block navigation or closing when saving fails.
- Save Quick Capture text, tags and flag together and preserve intentional trailing whitespace.

### Changed

- Rewrote Dashtext as a native Rust application using GPUI and GPUI Component, replacing the Tauri and SvelteKit app. Drafts from 0.3 are not migrated.
- Drafts are stored in a SQLite library under the XDG data directory (`~/.local/share/dashtext/library.db`).
- Render with [gpui-fast](https://github.com/longbridge/gpui-fast), which redraws only views that changed: much less CPU while idle and typing.

### Added

- Markdown import preview and batch conflict handling in the desktop and CLI
- Verified online SQLite backups and recovery to new files, with automatic migrations on a copy
- Opt-in local capture API with named clients, source filters, duplicate protection and an optional Arch user service
- Dry-run previews, per-draft action logs and reviewed retries
- Templated HTTP headers and private request delivery to curl over stdin
- Portable JSON actions with groups, shortcut slots, templates, script and HTTP results, and optional archiving
- Action management in the Draft menu and CLI, with optional Omarchy editor and terminal launchers
- Tags in Quick Capture, the editor and CLI, with nested tag search and saved workspaces
- Per-workspace sorting and list previews, Markdown highlighting and rendered preview
- Draft version history with restore and a 100-revision limit per draft
- Appearance, font size and inactivity settings
- Markdown import and export from the File menu and CLI, with metadata sidecars
- Desktop icon and a local Arch package via `just package-arch`

- Wayland clipboard and primary selection capture with `dashtext clipboard` and an optional Omarchy shortcut
- Searchable shell actions on Linux and macOS, with daily note and Wayland clipboard examples
- Optional Omarchy shortcuts, floating quick capture and live theme integration
- `dashtext inbox` opens the inbox even when another folder was selected
- Quick capture window that keeps unsaved text across closes and restarts
- Inbox, Flagged, Archive, All and Trash views; the trash is emptied after 30 days
- Search with required words, `"exact phrases"` and `-exclusions`
- `dashtext capture` and `dashtext new` commands, handled by the running instance when there is one
- Application menus and keyboard shortcuts for every draft command
- Desktop entry with a Quick Capture action

### Removed

- Vim mode, the web version and the built-in updater

## [0.3.1]

### Fixed

- Fixed flash of unstyled content (FOUC) on app startup

## [0.3.0]

### Added

- Quick capture window for rapid note-taking

## [0.2.0]

### Added

- Added auto-updating support for the application

## [0.1.0]

### Added

- Text editor powered by CodeMirror 6
- Draft persistence with local SQLite database

### New Contributors

- Josh Thomas <josh@joshthomas.dev> (maintainer)

[unreleased]: https://github.com/joshuadavidthomas/dashtext/compare/v0.3.1...HEAD
[0.1.0]: https://github.com/joshuadavidthomas/dashtext/releases/tag/v0.1.0
[0.2.0]: https://github.com/joshuadavidthomas/dashtext/releases/tag/v0.2.0
[0.3.0]: https://github.com/joshuadavidthomas/dashtext/releases/tag/v0.3.0
[0.3.1]: https://github.com/joshuadavidthomas/dashtext/releases/tag/v0.3.1
