# Dashtext for Omarchy

Dashtext for Omarchy is a fork of [Dashtext](https://github.com/joshuadavidthomas/dashtext), created by **Josh Thomas**. We’re grateful to Josh for the native desktop app, quick capture window, and local draft library. This fork brings those tools to Omarchy with desktop shortcuts, theme integration, and Arch packaging.

## Support the original Drafts app

[Drafts](https://getdrafts.com/) by **Agile Tortoise** inspired the workflow we love here. Capture a thought immediately, then decide later whether to turn it into a task, send it to someone, or keep writing.

If you use an iPhone, iPad, or Mac, please **[download Drafts](https://getdrafts.com/) and consider subscribing to [Drafts Pro](https://docs.getdrafts.com/draftspro)** in the app. Your subscription supports the people who created Drafts and funds its continued development.

## About this fork

Use the desktop sidebar or iPhone tabs to move between three places. Desktop shortcuts use Command on Mac in place of Ctrl.

- **Inbox** (Ctrl+1) keeps captures and edits in your private draft library.
- **Collections** (Ctrl+6) opens a Markdown folder, even with an empty Inbox. Use **Switch collection** to revisit a folder or add another one.
- **Review** (Ctrl+7) shows draft proposals, overdue notes and possible conflict copies in that folder. Select a proposal to compare it with its linked source when available.

The [iPhone prototype](ios/README.md) supports offline Markdown editing, sharing, search and organization. Its separate library stays local by default. On a sync-enabled device build, **Sync All** exchanges saved drafts with eligible online computers while the app is open. After connecting, you can enable **Settings → Automatic Sync** to sync on launch, return to the app and save. The prototype is available from source only.

The native build shares the original Dashtext library location, application ID, and `dashtext` command. The Arch package is named `dashtext-omarchy` and conflicts with the original package.

Dashtext is an open-source desktop app for quick capture and keyboard-driven text editing. It is written in Rust with [GPUI](https://www.gpui.rs/) and [GPUI Component](https://github.com/longbridge/gpui-component). Linux is the primary target. The [Mac](#macos-development-build) and [Windows](#windows-development-build) ports are in development.

> [!IMPORTANT]
> **[Back up your library](#back-up-and-recover-a-library) before upgrading.** Native Linux, Mac and Windows builds [sync drafts](#draft-sync) by default between eligible devices on your Tailscale account. To start offline, quit Dashtext and run `DASHTEXT_SYNC_OFF=1 dashtext inbox`. Keep your pre-upgrade backup for rollback. The old Tauri 0.3 database cannot be imported directly.

## Coming in 0.15.0

- [Edit a Markdown file in place](#edit-a-markdown-file-in-place) with **File → Open Markdown…**. Dashtext keeps the previous version each time you save and warns if the file changed on disk.
- Browse a folder of notes in **Collections** (**Ctrl+6**) and check proposed changes in **Review** (**Ctrl+7**). Use Command on Mac.
- Save text as a new note in an [OKF Markdown inbox](#capture-to-an-okf-folder) with **Send To → 0**. If the folder is unavailable, choose **Retry pending** later to avoid a second copy.
- [Write](#writing) with Typewriter Mode, Paragraph Focus and adjustable text size. Preview keeps your place and opens faster.
- [Work with one section](#work-with-a-section): jump between headings, copy a section to a new draft or send it to T3 Code and review the reply.

See the [changelog](CHANGELOG.md) for fixes and known limits.

## What’s new in 0.14.0

- Open **Send To…** with **Ctrl+Shift+D** (**Cmd+Shift+D** on Mac) in Quick Capture, the editor or result review. Send selected text or the reviewed result without changing the source.
- Copy, save plain text or Markdown, open a Markdown copy, or append to another draft. Press **F2** to put favorite destinations first without changing their numbers.
- Mac and Windows builds add the system share picker. The Windows adapter has been checked against the Windows APIs but still needs native testing.

## What’s new in 0.13.2

[Download the latest release](https://github.com/phren0logy/dashtext/releases/latest) · [Installation](#installation) · [Changelog](CHANGELOG.md) · [Agent guide](resources/agents.md)

Use **Tab** and **Shift+Tab** to indent and outdent list items within a Markdown quote. Draft sync remembers devices that you’ve synced with or excluded, even when Tailscale is unavailable. On Wayland, Quick Capture stays open when it needs to hold copied text for your next paste.

### New in 0.13.1

On Mac, draft sync now works when you open Dashtext from Finder or the Dock with the App Store version of Tailscale. On all desktops, Harper uses less memory for long drafts. Inline code preserves spaces and backticks. In AI review, press **Shift+Space** to reject or restore a change and advance.

### New in 0.13.0

Preview Markdown beside your text with **Ctrl+P** (**Cmd+P** on Mac). Lists, quotes and tables are easier to edit, and large drafts defer preview updates while you type. Press **F7** for offline English proofreading with Harper. Right-click an underline or use **F8** and **Shift+F8** to move between suggestions.

### New in 0.12.0

- [Edit text from another app](#capture-from-other-apps) in Quick Capture. Press **Ctrl+J** (**Cmd+J** on Mac), review the changes and copy the result back without saving a draft.
- Save a writing profile with **F8** and compare suggestions with **P** and **N**. [AI editing](resources/actions.md#edit-with-ai) requires a native build and a configured provider.
- Narrow a search in a large library faster. Use **Home** and **End** in Process Inbox to jump to the first and last drafts.

### New in 0.11.0

- Press **Ctrl+J** (**Cmd+J** on Mac) to [edit with AI](resources/actions.md#edit-with-ai) in native builds. Review each change before saving.
- Open the action picker and enter `@ai` to organize notes, find commitments or save your own instructions.
- Combine text filters and preview the result offline, including in the Flatpak.

### New in 0.10.0

- [Review text and files](#capture-from-other-apps) before saving. Copy a selection or the whole draft from the Edit menu.
- Use macOS Services, Windows Send To or Linux Open With to send text to Dashtext.
- Run `dashtext filter` to sort lines, remove duplicates or toggle Markdown tasks without opening your library.

### New in 0.9.2

- [Save and resume agent handoffs](resources/agents.md), search drafts and check for edits before replacing text. Concurrent appends now queue.
- [Export Markdown with optional YAML frontmatter](#import-and-export) from the File menu or CLI.
- Recall a floating Quick Capture panel on Omarchy and see the available keys while choosing tags. [Sway users can add a focus rule](resources/omarchy/README.md#sway).

### Earlier in 0.9

- In 0.9.1, press **F1** to search keyboard shortcuts. Quick Capture and the action picker show the keys you can use. The Omarchy widget shows your configured shortcuts.
- Keep the app open on both devices to sync drafts, local tags, flags and folders. Use **Settings → Draft sync…** to turn sync off, exclude a device or review a Trash conflict. Flatpak stays offline.
- Use Tab and Shift+Tab to move between Markdown table cells.
- While processing the Inbox, press G for local tags or O for Heddly. If a save fails while unflagging a draft, the draft stays open for retry.

## What’s new in 0.8

- Try `dashtext scratchpad --floating` for a compact autosaving editor. Press Esc to keep working later or Ctrl+Enter to send the note to Inbox. The next Scratchpad opens fresh.
- In the action picker (`Ctrl+Shift+P`), type `?` for suggestions, `!` for recent actions, `!failed` for failures or `!done` for successful runs on this draft. Add a search term to narrow the results.
- Dashtext follows Omarchy’s colors, language, font family, base size, rounding and reduced motion. You can still choose a separate editor typeface. The widget and common capture and shortcut labels cover all 50 Omarchy languages. The desktop app has broader coverage in English, German, Spanish and French. Untranslated text appears in English.
- The Quickshell widget refreshes on changes, unlock, return from idle and menu open. It no longer polls. If an outside tool changes the database silently, open the menu to refresh.
- In Quick Capture, press `Ctrl+Alt+T` to save to Inbox and review system tags. Confirm to assign them in Heddly. Canceling leaves the local draft intact. Use `Ctrl+Enter` for a local save as usual.
- In the drafts window, press `Ctrl+Alt+Shift+T` to edit the saved draft’s system tags. Use `Ctrl+Alt+Y` to browse Heddly. Both commands use the shared Heddly picker when available. Enabling Heddly suggestions in Settings also adds a sidebar entry and a Quick Capture button.
- Open **Format → Draft Outline…** with `Ctrl+Shift+O`. Type part of a Markdown heading, select it with the arrow keys and press Enter to jump there. Numbered task lists now support checkbox toggling.
- In the action picker, press `F2` to star an action. Type `*` to see favorites. Assign a shortcut with `Ctrl+1` through `Ctrl+9` and run it later with `Ctrl+Alt` and that number. [Action shortcuts](resources/actions.md#favorites-and-shortcuts) stay in your library.

## Features

In native builds, press **Ctrl+J** (**Cmd+J** on Mac) to [edit with AI](resources/actions.md#edit-with-ai). Use a local or Tailscale model server, Codex, Claude Code, LLM, AIChat or a trusted command to tighten a paragraph, extract tasks or follow your own instruction. Use **←** and **→** to review changes, **Space** to reject or restore a change and **R** to refine the instruction. Press **Enter** to copy the result. Open the action picker and type `@ai` to [reuse an instruction](resources/actions.md#reuse-an-instruction) or assign a shortcut.

![The drafts window: sidebar with Inbox, Flagged, Archive, All and Trash, the draft list and the editor](assets/drafts-window.png)

When you first open a new library, start typing immediately or choose **Add two examples** to try a Markdown checklist and a short note. Both drafts have the `example` tag so you can find and delete them later.

- **Quick capture window** — a small window for getting text down (a floating panel on macOS). `Ctrl+Enter` saves to the inbox; `Esc` keeps the text, tags and flag together for next time, even across restarts. If a save fails, the window stays open so you can retry or copy the text.
- **Inbox, Flagged, Archive, All and Trash** — drafts live in one folder at a time; flags work across folders. The trash empties itself after 30 days.
- **An editor that stays out of the way** — every draft is plain Markdown text. It saves as you type, the first line becomes the title, and erasing a saved draft moves its last nonempty version to Trash when you leave it.
- **Tiled windows** — in a narrow tile, use `Ctrl+F` to browse the library and Enter to return to the editor. `Ctrl+Shift+B` toggles the library at any width.
- **Search** — words must all match, `"quoted phrases"` match exactly, `-word` excludes.
- **Tags and workspaces** — tag drafts during capture or later. Save a filter, sort order and list preview preference as a workspace.
- **Markdown** — write with syntax highlighting and press `Ctrl+P` to show or hide a live preview on the right.
- **Version history** — compare any of the last 100 saved text changes with the current draft, with changed words highlighted, and restore one. Restoring keeps the newer text in history. Permanently deleting a draft clears its history.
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
dashtext scratchpad --floating          Open a compact editor
dashtext scratchpad --append-selection  Append selected Wayland text without opening a window
dashtext scratchpad --promote           Send the saved pad to Inbox and unpin it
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

Dashtext remembers your cursor in each draft. On Linux and Windows, choose **Settings → Last window → Stay ready** to reopen Quick Capture faster. Dashtext stays in memory after you close the last window. Use **File → Quit** to exit completely. The default is to quit on close.

Quick Capture suggests **Paste** when empty, **+ #link** for a web URL, **Make checklist** for bullet lists and **+ #checklist** for Markdown tasks. Suggestions only act when you choose them. Drop up to 16 regular UTF-8 `.txt`, `.md` or `.markdown` files totaling up to 1 MiB onto either window to review them together before saving. Drop selected text or web links on the Omarchy bar widget to save directly to Inbox.

### Organize drafts

Separate tags with commas. Search for `tag:work -tag:later` to include `work` and its subtags such as `work/notes`, excluding drafts tagged `later`. Quote the full token for spaces, as in `"tag:next week"`. Use `--tags` with either `new` or `clipboard`.

Search for `is:untagged` to find drafts that still need local tags. Use `is:tagged` for drafts with at least one. Heddly assignments are separate. Quote an operator like `"is:untagged"` to search for the words themselves.

Press `Ctrl+Alt+N` to save the current search as a workspace. Dashtext combines the current workspace filter and your search. Edit the filter and sort by creation, modification or last access. Switch workspaces in the sidebar and edit or delete them from the Workspace menu. The last workspace reopens on launch. Use `dashtext inbox` to return to the unfiltered Inbox.

**Quick Open** (`Ctrl+O`) searches titles and tags, including partial matches such as `strdmkt` for “Saturday market”. Press `Ctrl+Alt+P` to pin the current draft above recently accessed drafts. In Quick Capture use Append or Prepend to choose a destination. The new text starts on its own line, tags combine and existing flags stay set. Simultaneous external edits are preserved in separate copies tagged `conflict` in the Inbox.

To change several drafts at once, select them in the draft list. Ctrl+click (`Command`+click on Mac) adds or removes one, and Shift+click or `Shift+↑`/`Shift+↓` selects a range. `Ctrl+A` selects every draft shown, or the search text when there is some. Archive, Trash, Flag and Tags then apply to all of them, and one **Undo** returns moved drafts to their folders. The top of the list then shows buttons for these commands and for **Merge**. Press Esc, search or start editing to go back to one draft.

**Select Drafts** (`Ctrl+Shift+U`) works on the current view. Click rows or press Enter to mark them. Toggle all matches selects or clears the filtered set. Add tags, move to Inbox, archive, or merge. Merge creates a new draft in view order, combines tags and flags, and archives the originals. The batch commits together.

**Draft links** use `dashtext://open/UUID`. Copy a link with `Ctrl+Alt+C` and paste it into another draft. The Links and Backlinks picker shows outgoing and incoming references. The Linux desktop entry handles these links. Use `dashtext open` with an ID or link from a terminal.

**Templates** are drafts tagged `template`. New from Template copies the content and other tags, replacing `[[date]]` and `[[time]]` with the local date and time. Today’s Note opens the same draft throughout the local day, creating a fresh one if the previous one is in Trash.

### Writing

In a draft, select several paragraphs or headings and press `Ctrl+B` or `Ctrl+I` (Command on Mac) to toggle bold or italic. Dashtext keeps list markers and checkboxes outside the emphasis and skips fenced code blocks in multiline selections. Undo reverses the whole change.

Jump to the previous or next Markdown heading with `Ctrl+Page Up` or `Ctrl+Page Down` in a draft or standalone file. Use Command on Mac. The outline parser skips headings inside fenced code.

Press `Enter` at the end of a Markdown list item to continue it. Numbers advance and new tasks start unchecked. With the caret in a list item, press `Tab` to indent that line or `Shift+Tab` to outdent it. Tab aligns a child with the parent’s text, including after wider markers like `10.`. Press `Enter` on an empty nested item to return to the parent list and continue its numbering. At the top level, an empty item ends the list. Use `Shift+Enter` for a plain line break.

When you paste a multiline list into an empty item with the same marker, Dashtext reuses that marker. If you paste a top-level list inside a nested list or blockquote, each pasted line inherits the empty item’s indentation and quote markers. Undo restores the empty item.

Enter continues a blockquote, including lists inside it. Select several quoted list items and press Tab or Shift+Tab to change their indentation inside the quote. An empty list item ends the list and keeps the quote. Press Enter on an empty quote line to leave one level of quoting.

In a Markdown table, press `Tab` or `Shift+Tab` to move between cells. Tab in the last cell adds a row.

Use the Format menu while the editor has focus. Click the brackets in a Markdown task to check it off. Brackets in fenced or indented code examples stay literal. When you format several lines as tasks, Dashtext skips blank lines, code blocks and horizontal rules. Search returns to the library.

Choose **Settings → Spelling and grammar (English)** to control [Harper](https://github.com/Automattic/harper), an offline American English checker.

- **On demand** (default) starts a check with **Format → Check Writing…** or `F7`. Select text first to see only suggestions within that selection. Harper reads the draft locally for Markdown context.
- **Always** checks the open draft in the background after a 900 ms pause. After edits to drafts larger than 32 KiB, it waits 2.5 seconds so brief pauses don’t trigger repeated scans. Press `F7` to skip the wait or review a running check when it finishes. You can also click the suggestion count in the status bar. Nothing changes automatically.

Always keeps Harper loaded and checks the full draft. On long notes this can take several seconds after you stop typing. Choose On demand to reduce memory and CPU use. Both modes support drafts up to 1 MiB. Quick Capture never runs Harper.

Right-click a wavy underline to apply the suggested correction, ignore it once, or add a spelling word to the dictionary. The usual editing commands remain in the menu.

Press `F8` to select the next suggestion in the draft or `Shift+F8` for the previous one. Navigation wraps at either end and starts a check when needed. Press `F7` to review the selected suggestion. With no selection, F7 opens the full list. Use the arrow keys to move through it.

- `Enter` applies the correction or selects text that needs manual attention. Undo reverses a correction.
- `I` ignores one occurrence for this check.
- `D` adds a spelling word to this library’s personal dictionary. The dictionary ignores capitalization and leaves grammar checks active.
- `Esc` returns to the draft. Editing clears outdated suggestions.

Click the eye button or press `Ctrl+P` (`Command+P` on Mac) to toggle Markdown Preview. Keep typing in the source on the left. If you scroll away from the caret, toggling preview tries to keep the same passage at the top of the editor, even within a paragraph that spans several screens. The rendered text on the right is selectable and read-only. The editor shortcut `Ctrl+Shift+M` toggles the same pane. In both drafts and standalone files, the preview tries to show the corresponding passage when you stop scrolling the source. Scrolling the preview leaves the source in place. For documents larger than 32 KiB, the preview refreshes after a 400 ms pause or every two seconds during continuous typing. Shorter notes update as you type.

**Focus Mode** (`Ctrl+Shift+F`) hides navigation and centers the text. Choose a width of 60, 72 (default) or 90 columns in Settings, or use the full window. The measure follows your font size and shrinks to fit narrow tiles. Settings also lets you change the typeface and line spacing or select **Reduce motion** to skip the brief fades when switching drafts and workspaces.

In **Format**, turn on **Typewriter Mode** to keep the active line near the middle of the window or **Paragraph Focus** to dim surrounding paragraphs. Increase or decrease draft text size with **Ctrl+=** and **Ctrl+-**, and reset with **Ctrl+0** (Command on Mac). These settings last for the editor session and leave Quick Capture unchanged.

### Work with a section

Choose **Draft → Section Actions…** or **Section Actions…** in a file window. Check the selected text or the section under the cursor. **Extract Section to New Draft** copies it to Inbox and leaves the original intact.

For a [T3 prompt link](https://github.com/pingdotgg/t3code/blob/main/docs/user/prompt-links.md), choose **Send Section to T3**, **Develop This Idea** or **Rewrite This Section**. The link contains a fixed instruction. Dashtext copies the excerpt to the clipboard, where clipboard managers may retain it. Paste it in T3, verify the destination and contents, then send. Copy the response and return to **Review Clipboard Response…**. Edit out private comments in the review window. This leaves the clipboard unchanged. Check the result and its source before replacing text or saving a copy. **Save Response as Proposal…** asks you to choose the original in a collection and writes a separate proposal alongside it. Review both texts before saving. If the original changes while you review, Dashtext highlights the new lines. Choose **Use the new version** before you can save. If the source is uncertain, use **Save to Inbox**.

### Edit a Markdown file in place

From the drafts window, choose **File → Open Markdown…** and pick a local UTF-8 `.md` or `.markdown` file up to 8 MiB. The file opens in its own window and stays outside the draft library and draft sync. Use **Select Section** in a file window or **Format → Select Section** in a library draft to select the heading above the caret, its text and any subheadings up to the next heading of equal or higher rank. Headings inside code examples, lists and blockquotes are excluded.

Use the toolbar for Markdown preview, outline and find and replace. **File → Recent Markdown…** lists up to ten local paths and lets you clear the list. You can also [open a file from the desktop](resources/share/README.md#edit-a-file-in-place) or run `dashtext markdown open -- notes.md`.

Press **Ctrl+S** (**Command+S** on Mac) to save explicitly. Closing with unsaved edits gives you a chance to save, cancel or discard. If the file changed on disk, Dashtext keeps your edits in the window. Choose **Compare** to see the disk copy beside your text with changed words highlighted, then reload it or use **Save As…** to keep your edits in a new file. Save and Save As read back the local file before confirming the write. If the bytes differ, compare the copies before retrying. A local revision check cannot see edits on an offline peer.

Each changed save first writes the previous file to `markdown-recovery` beside [your library](#where-your-drafts-live). Use **File History** to compare a snapshot and restore it to the editor. Save explicitly to write the restored text. These files contain the original contents and stay on this device until you remove them. Saves preserve UTF-8 BOM and consistent LF or CRLF line endings. Use ordinary files with a single line-ending convention. Mixed endings and symlink files are unsupported. Saving replaces the file and may change filesystem metadata such as extended attributes.

In a shared collection, reserve direct edits for authorized corrections. Use a [separate proposal](resources/agents.md#review-an-agent-proposal) for a new decision so the original remains readable.

### Import and export

From the File menu, import a Markdown folder or export the visible drafts into a new timestamped folder. The CLI accepts a single file or a directory for import. For export, supply a new directory and optionally `--scope inbox`, `--scope archive`, `--scope flagged` or `--id UUID`. By default the CLI exports all drafts outside Trash.

By default, each exported `.md` file contains the original text. Keep the matching `.dashtext.json` file to preserve the draft ID, timestamps, tags, flag and archive status. The desktop previews the batch before writing. When an imported file has a known ID with different text, you can skip conflicts or keep both copies. Keeping both assigns the incoming copy a fresh ID and preserves its tags, timestamps, flag and archive status. Existing drafts stay unchanged. Repeating the import skips copies whose text is already present outside Trash.

The CLI stops the entire batch on an unresolved conflict by default. Use `dashtext import <folder> --preview` for counts and conflicting IDs, then `--conflicts skip` or `--conflicts keep-both` to resolve the batch.

Choose **File → Export Visible Drafts with Frontmatter…** or run `dashtext export ~/Notes-export --frontmatter` to include YAML metadata for other editors. The header includes the draft ID, timestamps, tags, archive and flag state, and any recorded source and URL. Check it before sharing. Edit the body freely. If the header no longer matches its sidecar, import stops to protect your changes. Without a sidecar, Dashtext treats the header as draft text.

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

### Send text to another app

In the desktop editor, Quick Capture or a result review, choose **Send To…** or press **Ctrl+Shift+D** (**Cmd+Shift+D** on Mac). The picker shows whether you’re sending selected text, the whole note or the reviewed result. In review, rejected changes stay out of the copy.

Press **1** to copy, **2** to save a Markdown file, **3** to save plain text or **4** to save Markdown and open the copy in your default app. Pick a new filename. Dashtext preserves whitespace and Markdown characters in both formats and leaves existing files alone. Press **Esc** to cancel.

Press **5** to find another draft by title or tag. Choose it to append the text on a new line. Your source draft is excluded. On macOS and Windows, press **6** to open the system share picker, then choose the receiving app.

Press **F2** then **D** to add or remove a favorite draft. The next time you open Send To, **7–9** show up to three destinations, favorites first, followed by recent drafts. Confirm the title before appending. If the destination changed, choose it again.

Use **Edit favorites** (**F2**) to star or unstar destinations by clicking them or pressing their numbers. Press **F2** again to finish. Favorites appear first on this device. Numbers stay the same, and editing favorites never sends text.

Sending leaves Quick Capture open and doesn’t file it. Edits in another app affect only the saved copy.

### Capture to an OKF folder

This optional workflow treats an existing folder as the destination for new [OKF v0.3](https://github.com/open-knowledge-format/open-knowledge-format/blob/dfef2d1572aba0f9a1b7d305f6cf02836b62cce1/SPEC.md) notes. On Strix, choose the ordinary local path to the inbox. Use a dedicated subfolder inside the share so a missing mount leaves no writable fallback directory. Confirm that the right filesystem is mounted before retrying.

On desktop, open **Send To** with **Ctrl+Shift+D** (**Cmd+Shift+D** on Mac), press **0** and select the existing **Inbox** folder inside the bundle. Check the displayed path. Press **1** to save a copy of the selection, full draft, Quick Capture text or reviewed result. Press **2** to retry all pending notes for that folder, or **3** to change folders. Changing the folder leaves earlier pending notes with their original destination. Select that folder again to retry. The desktop picker and CLI share the same local queue. The picker remembers its own choice independently of the CLI environment.

On [iPhone](ios/README.md#save-an-okf-note), choose **Share → Save OKF Note…** to send the entire editor text. The phone has its own queue. Neither interface deletes the original or changes its sync settings. Verification checks what the selected filesystem returns. With a remote provider, this does not confirm that the server has received the bytes.

#### Portable Context Pilot 01 and Syncthing

See the [GUI tester guide](resources/portable-context.md) for platform setup, offline checks and a selected-text handoff.

Start with a separate folder per tester. Use fictional Markdown in an existing `Inbox` directory. Local use needs no server. For automatic replication, pair only your own devices in Syncthing, share the containing folder as Send & Receive, enable Watch for Changes on both ends and keep a periodic rescan as a fallback. Select the local `Inbox` on each device. Keep the Dashtext database, private queues and backups outside the share. Use one replication tool per folder.

An explicit OKF save creates a new file. Ordinary private draft autosaves stay in Dashtext. Syncthing handles propagation, including after daemon restart or reconnection. The OKF dialog and save result show how many notes remain queued for this folder. Even with zero pending, a successful local save gives no peer receipt. Check the other device before repeating a save. A missing folder or failed safe write leaves a pending copy for **Retry pending**.

In **Collections**, try `pilot #work #team` to find files containing “pilot” in their filename, title or tags and carrying both tags. `#work` also matches `work/design`. The filter uses a local, in-memory index. It reads simple OKF metadata from complete frontmatter with a `type` in the first 8 KiB of each file. Files without usable metadata remain searchable by filename. Body text stays out of search. The [pinned okf-index snapshot](crates/dashtext-core/vendor/okf-index/ORIGIN) is shared with the iPhone bridge.

In **Collections**, search includes stable notes and drafts pending review. An OKF note without a status defaults to stable. Only stable notes are ready. Clear the filter to browse deprecated notes and unknown status values. A deprecated note can link to a replacement in the same folder. Open it to check its status and text. Following the link never approves a draft or rewrites a file.

Collections and Review follow the same active folder. Use **Switch collection** to revisit a folder, and **Local label** to mark it Personal, Project or Shared. Labels only organize this device’s list. They never grant access or configure sync. Forgetting a collection leaves the files, explicit save destination and queued notes intact.

To combine tags, type a prefix such as `#wo` and press Tab on desktop or tap a suggestion on iPhone. Counts show how many notes matching your completed filters carry each tag directly. Use quotes for spaces, as in `#"design team"`. Suggestions come from the current collection using Heddly’s shared index. Filtering never changes a note’s tags or contacts a model.

**Send To** and **Save OKF Note** remember their own destinations. On iPhone, use **Choose Saved Destination** to explicitly select a remembered collection. Check the path before saving.

In **Review** and the proposal source picker, narrow the list by filename, title or `#tag`. Review searches the notes already eligible for review. The proposal picker searches current notes. Use Tab to complete tags. When comparing a proposal with its source or a note with its previous version, highlighted lines and the removal and addition counts include Markdown frontmatter.

Review checks simple frontmatter in the first 8 KiB for `status: draft` or an overdue or unrecognized `stale_after`. It also lists filenames containing `.sync-conflict-`. For a proposal written by Dashtext, Review can show the current source file alongside it on desktop or under **Source** on iPhone. Only visible Markdown siblings in that folder qualify. The comparison reflects the file as it exists now. Opening a proposal leaves both files unchanged and grants no approval.

Review also shows notes with filenames that differ only in case when the provider lists both. A conflict copy stays visible even after the original disappears. Use **Copy Markdown** on desktop or **Copy Markdown for Recovery** on iPhone and paste into a new draft. Ambiguous files have no approval or proposal controls. Dashtext never invokes a merger, restores a missing file automatically or deletes conflict copies. After a rename, select the new name explicitly. A case-sensitive filesystem can still receive a racing write from another device. Check provider errors if only one spelling is visible.

For a nonempty proposal with a readable source in the same folder, choose **Accept into Inbox** to open a new draft or **Revise flagged copy** to flag it for further editing. Both keep the proposal’s full Markdown. **Reject locally** records a decision without creating a draft. Neither file is rewritten. Decisions apply on this device to the exact versions compared. If either file changes while you review, choose **Use the new version** before deciding. Select the proposal again to see the decision or **Reopen review**. Earlier copies remain in the library and follow your usual draft sync settings.

While the desktop OKF dialog is open it checks the chosen folder every three seconds. Click a Markdown filename to follow its contents. The view covers direct, visible `.md` files and previews UTF-8 up to 64 KiB. It skips links and leaves optional PortableAI metadata intact. A ⚠ marks a possible Syncthing conflict. Compare both files before resolving them. No file is imported, merged or sent automatically by the viewer.

The same viewer works with a selected collection root or a different working folder. It skips `index.md` (bundle metadata such as `okf_version: "0.3"`) and `log.md`. It shows all concept types, including PortableAI 0.3 personas and projects, without executing instructions or applying preferences. Simple top-level `status` and `stale_after` fields are display hints. Omitted status defaults to stable in frontmatter. A draft needs review, and a deprecated note may point to its successor through `superseded_by`. A date warning means overdue or unrecognized. Neither status nor freshness establishes verification. Inspect the original for complex YAML, provenance and verification history. No bundle or profile is created automatically.

For a handoff, select only the passage you intend to share in the editor. Check the scope in **Send To**, then copy it to your chosen tool. Review the reply in a separate draft. With the reply selected, open the OKF dialog, choose the original file and press **Save outgoing text as a separate proposal**. This creates a new sibling with `status: draft` and a relative `sources[].resource` link. The original and its citations stay intact. The link names a file, so review it again if the source changed offline.

To reproduce the Linux loopback test, use a trusted checkout of the Portable Context kit containing `tests/folders/loopback.py` and a Syncthing v2 binary. The test generates temporary identities and profiles, disables discovery and relays, and uses no forced rescans.

```sh
just build --locked
python3 -B tools/test-okf-autosync.py ../portable-context-and-interchange "$(command -v syncthing)" target/debug/dashtext
```

#### Command-line capture

From a terminal, use the same Inbox path.

```sh
export DASHTEXT_OKF_FOLDER="$HOME/Notes/Inbox"
printf '%s\n' 'Follow up on the launch' | dashtext okf capture --tag work
dashtext okf capture --offline 'Review the notes'
dashtext okf pending
dashtext okf retry
```

You can override the folder with `dashtext okf --folder PATH capture`. Repeat `--tag` for separate tags. Use `--resource` for a card’s subject URI and `--source` for each source. Add `--draft` to mark a proposal with `status: draft`. Citing a source alone leaves status unset. Dashtext writes only new Markdown files with `type: Note`. It preserves the body verbatim from stdin. Existing files, unknown metadata and bundle indexes stay untouched. This command does not create a bundle or interpret the body as frontmatter.

Each capture first saves a private, unencrypted pending file under `okf-pending` beside the desktop database. Keep that directory backed up separately. The queue is keyed by destination path. Use the same absolute path on retry. A reported pending failure means **retry**, since another capture creates another ID. Only retry against a trusted folder. Dashtext stages and verifies the bytes, creates the final name by hard link without replacing anything, then checks the final bytes before clearing the pending copy. A differing file needs manual review.

This pilot requires hard-link support for new files. An ordinary WebDAV or Taildrive mount may lack it. Use `--offline` to queue without contacting the folder. A missing destination is never created automatically. No background worker, direct WebDAV upload, GUI inbox or peer sync is involved in these commands. Existing library and sync settings are unaffected.

### Capture from other apps

Choose **File → Capture from Clipboard…** to review copied text. In newer builds, Dashtext selects the new text so you can press **Ctrl+J** (**Cmd+J** on Mac) to edit just that part. To send text or files from a terminal, use one of these commands.

```sh
git diff --stat | dashtext capture --stdin
dashtext capture --files notes.md "Meeting notes.txt"
```

Quick Capture accepts up to 1 MiB of UTF-8. **Ctrl+Enter** (**Cmd+Enter** on Mac) saves to Inbox. **Esc** keeps unfinished text for later. See [sharing on Linux, macOS and Windows](resources/share/README.md) for desktop shortcuts and file limits.

**AI review in newer native builds.** If `dashtext capture --help` lists `--ai`, copy text and run `dashtext capture --ai --clipboard`. On Wayland, use `dashtext capture --ai --primary` to work directly on a selection. Both need `wl-clipboard` on Wayland. On Omarchy, choose **Dashtext → Edit selection with AI…** from the menu.

Check the selected text and provider, type an instruction and press **Generate**. **Enter** copies the reviewed result. Paste it back yourself. If Wayland can’t keep the clipboard available after Dashtext exits, Quick Capture stays open. Paste before closing it. The original input stays in local recovery. For more options, see [AI review](resources/actions.md#edit-with-ai).

**Edit → Copy Selection or Draft** copies the selection or, with nothing selected, the entire draft. Search for `@clipboard` in Run Action. To preview filtered text without changing the original, pipe it back into Quick Capture.

```sh
dashtext get "$id" | dashtext filter unique-lines | dashtext filter sort-lines | dashtext capture --stdin
```

The [Chromium and Firefox extension](resources/browser/README.md) saves selected text or a page title. Review the text and source URL before saving. The extension removes common tracking parameters. Choose **Original** to restore them or clear the URL to leave it out.

For scripts, pipe text into `dashtext new --verbatim`. It prints the new draft ID. Use `dashtext get` to send the text back out. This shell example keeps both the original and a quoted copy.

```sh
id=$(git diff --stat | dashtext new --verbatim --tags review)
dashtext get "$id" | sed 's/^/> /' | dashtext new --verbatim
```

To copy the original, use `dashtext get "$id" | wl-copy` on Wayland or `dashtext get "$id" | pbcopy` on macOS. For more examples, see [the CLI guide](resources/agents.md) and [selection-aware actions](resources/actions.md#reuse-a-template-on-a-selection).

The Linux share helper also supports immediate saves. For example, `git diff | dashtext-share --tags review --tee | less` saves a copy and passes the original bytes to the pager. Use `dashtext new --verbatim` to keep trailing whitespace from standard input.

Dashtext has an optional **local capture API**. The desktop works independently and starts no listener. Open **File → Capture API…** to create a named token, see activity or revoke access. The secret appears once. Anyone with it can add drafts while the service is running. Keep it out of documents, scripts and action files that you share.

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

The extension checks your token with `GET /api/connection`. It sends no page content and creates no draft. On 0.6, the first save checks the token instead. Neither version lets the extension read your drafts.

The client label supplies the source when omitted. Search for `source:reader` or `"source:reading list"` and use `[[source]]` or `[[source_url]]` in actions. Markdown metadata sidecars preserve both fields.

A successful `POST /api/drafts` returns HTTP 201 and a draft ID. An optional `Idempotency-Key` of 1–128 visible ASCII characters identifies a retry for that token. Reuse the same content type and identical body to receive HTTP 200 with the existing ID. A different payload for that key returns 409. Permanently deleting a draft or revoking the token removes its receipt.

Blank or invalid input returns 400, missing or revoked credentials 401, oversize input 413 and unsupported formats 415. Each token can create up to 60 drafts in a rolling minute. On 429, wait for the interval in `Retry-After` before trying again. On 503, retry later with the same key.

### Global shortcuts on Linux

On Omarchy, use the [built-in setup](#omarchy-integration). On other Linux desktops, open **Settings → Shortcuts…** to check whether the shortcut listener is running and see the commands for your installation. If your desktop supports the GlobalShortcuts portal, run `dashtext shortcuts` for a native installation or `flatpak run io.github.phren0logy.Dashtext shortcuts` for Flatpak. Your desktop chooses or asks you to assign keys for Quick Capture and Inbox. Keep the command running. Press Ctrl+C to stop listening.

You can also bind `dashtext capture` or `dashtext inbox` directly. Choose an unused key.

- **GNOME** — Settings → Keyboard → Keyboard Shortcuts → Custom Shortcuts
- **KDE Plasma** — System Settings → Shortcuts → Add New → Command
- **Sway or i3** — `bindsym $mod+Mod1+n exec dashtext capture`. See [Sway focus rules](resources/omarchy/README.md#sway).
- **Niri** — add `Mod+Alt+N { spawn "dashtext" "capture"; }` inside `binds`
- **Hyprland** (hyprlang) — `bind = SUPER ALT, N, exec, dashtext capture`

### Omarchy integration

To toggle the compact Scratchpad with `Super+Shift+W`, run `dashtext omarchy setup --scratchpad --floating-scratchpad`. This opts into replacing Omawrite’s shortcut. Use `--no-floating-scratchpad` instead of `--floating-scratchpad` to return to the full editor. Sending the pad to Inbox preserves its tags, history and links.

After setup, choose **Settings → Shortcuts…** to change global bindings. Use `dashtext omarchy menu install` to add a Dashtext section to the Omarchy menu. See the [Omarchy guide](resources/omarchy/README.md) for optional Scratchpad animation, native plugin installation, clipboard history and removal.

Run `dashtext omarchy widget install` to add an optional Quickshell Inbox counter. Click to open the Inbox, right-click for Quick Capture, or middle-click to search. The chevron opens a keyboard-navigable menu with Scratchpad, Today’s Note, pinned drafts and recent drafts. A dot marks unfinished capture text. See [widget settings](resources/omarchy/README.md#quickshell-widget) to hide titles or turn off save confirmations.

On Linux, Dashtext follows the active Omarchy theme automatically. Switch themes with the editor and Quick Capture open to see both update. No setup is needed for colors.

For optional desktop integration, install the package, then run `dashtext doctor` and `dashtext omarchy setup --dry-run` in a Lua-based Omarchy session. Run `dashtext omarchy setup` to add shortcuts, floating capture and a customizable theme template. Occupied bindings are skipped. Use `dashtext omarchy remove` to reverse setup. See the [integration guide](resources/omarchy/README.md) for existing manual installs, optional Waybar support and launcher behavior.

| Shortcut | Action |
| --- | --- |
| `Super+D` | Toggle Quick Capture on the current workspace |
| `Super+Shift+W` | Resume Scratchpad with `dashtext omarchy setup --scratchpad` |
| `Super+Alt+D` | Open Inbox |
| `Super+Alt+Shift+D` | Search draft titles and tags |
| `Super+Shift+V` | Save clipboard text to Inbox |
| `Super+Alt+Shift+V` | Save selected text to Inbox without changing the clipboard |

`dashtext omarchy search` uses the native menu when available. `dashtext omarchy search --walker` runs Walker directly. Both show draft titles and tags in the local launcher. The native menu passes these labels as local command arguments.

### Actions

Press `Ctrl+Shift+P` or open **Draft → Run Action…**. Type a name or try `@markdown` to see quote, checklist and bullet list actions. Choose with the arrow keys and press Enter. Esc cancels. Dashtext saves pending edits first. Blank drafts and drafts in Trash are excluded.

Try **Sort Lines** on a selection. Press **Ctrl+Enter** to preview the result, then choose whether to replace the selection, copy the result, append it to the draft or create a new Inbox draft. On Mac, use Command instead of Ctrl.

**Append to Draft…** and **Prepend to Draft…** copy the selection or the whole note to another draft. Search by title or tag to choose where it goes. The source stays open.

On Linux and macOS, use **Draft → Manage Actions…** to import or export a collection. The [actions guide](resources/actions.md) shows how to ask for input, reuse steps and share a group.

Press `Ctrl+Enter` to preview steps before running them. Actions can write files, send requests and run scripts. Only install actions you trust.

**Draft → Action Log…** (`Ctrl+Alt+L`) shows the last 25 attempts for this draft. A retry uses the current action, text and selection. It repeats every step, including any that already succeeded.

### Processing your Inbox

Choose **Library → Process Inbox** or press `Ctrl+Alt+I`. Use `J` and `K` or the down and up arrows to move between drafts. `Home` and `End` jump to the first and last drafts. Press `G` for Dashtext tags or `O` for the shared Heddly picker. Use `F` to toggle the flag, `A` to archive or `T` to move to Trash. Moving a draft advances to its neighbor. Press `Z` to undo the latest move. Press `Enter` to edit or `Esc` to exit. Single-letter commands only work while the processing bar has focus.

### Tagging without a mouse

In Quick Capture, press `F1` or click the shortcut hint to see available commands. Close the guide to resume typing in the same field. Press `Ctrl+Shift+T` to switch between text and Tags. Type a prefix and press `Tab` to complete a match, or use ↑ or ↓ and `Enter`. The suggestions scroll to keep the selected tag visible. Keep typing to combine existing tags. Save from either field with `Ctrl+Enter`. Use `Ctrl+Alt+D` to append the capture and its tags to Today’s Note.

**Optional Heddly integration** requires `heddly` on your desktop’s PATH and an initialized library (`heddly init`). Choose **Settings → Capture tags → Heddly suggestions** to include system names after recent Dashtext tags. Quick Capture saves these as local Dashtext tags.

Prefer combining existing tags before creating a new one. In the local Tags dialog, type a prefix and press `Tab` to complete it. Use ↑ or ↓ and `Enter` to add a different match. Press `Enter` without a selection to save.

Press `Ctrl+Alt+Shift+T` to edit a saved draft’s system tags. Heddly handles the picker and confirmation. System tags stay separate from Dashtext tags.

**Settings → Draft suggestions** is on by default. When you open system tagging, Dashtext can pass up to 2,048 UTF-8 bytes of the saved draft to Heddly through standard input. Heddly chooses the model. On versions with server support, sending excerpts to a server requires separate permission in Heddly. Choose **Off** in Dashtext to withhold draft text regardless of provider. Typing and ordinary saves never request analysis.

If the shared picker is unavailable, Dashtext offers a manual editor. It uses the draft ID, tag changes and typed prefixes. Older versions without draft review receive no draft text.

### Keyboard shortcuts

Use the same letter on each desktop. On Mac, use **Command** for Ctrl and **Option** for Alt. For example, Process Inbox is **Command+Option+I** on Mac and **Ctrl+Alt+I** on Linux and Windows. [Global shortcuts](#global-shortcuts-on-linux) follow the desktop.

Press **F1** in the editor, Quick Capture or floating Scratchpad. Search by command, key or window name. Press **Esc** to return to your text. You can also choose **File → Keyboard shortcuts**.

The [AI editing guide](resources/actions.md#edit-with-ai) lists which shortcuts require a newer build. Quick Capture shows save and append keys as you type. The action picker shows assigned shortcuts beside each action. Its footer changes as you select an action or browse history.

| Command | Shortcut |
| --- | --- |
| Toggle library and editor | `Ctrl+Shift+B` |
| Quick Open / pin current draft | `Ctrl+O` / `Ctrl+Alt+P` |
| Append capture to Today’s Note | `Ctrl+Alt+D` |
| Edit with AI / save an instruction in the AI dialog | `Ctrl+J` / `Ctrl+Shift+S` |
| Switch provider / check server or CLI | `F6` / `F7` |
| Edit writing profile / switch profile / include once | `F8` / `F9` / `Shift+F8` |
| Review changes / reject or restore / refine | `←` and `→` / `Space` / `R` |
| Reject or restore and advance | `Shift+Space` |
| Previous / next suggestion during review | `P` / `N` |
| Process Inbox / undo last move | `Ctrl+Alt+I` / `Ctrl+Alt+Z` |
| Append / prepend in Quick Capture | `Ctrl+Shift+A` / `Ctrl+Shift+P` |
| Select Drafts | `Ctrl+Shift+U` |
| Copy link / browse links | `Ctrl+Alt+C` / `Ctrl+Alt+K` |
| Today’s Note / New from Template | `Ctrl+Alt+D` / `Ctrl+Alt+T` |
| Bold / italic / inline code | `Ctrl+B` / `Ctrl+I` / `Ctrl+E` |
| Heading / checklist | `Ctrl+Alt+H` / `Ctrl+Shift+X` |
| Find and replace | `Ctrl+Shift+R` |
| Check Writing | `F7` |
| Next / previous writing suggestion | `F8` / `Shift+F8` |
| Focus mode | `Ctrl+Shift+F` |
| New draft | `Ctrl+N` |
| Save now or retry a failed save | `Ctrl+S` |
| Quick capture | `Ctrl+Shift+N` |
| Edit local tags in a draft or capture | `Ctrl+Shift+T` |
| Edit system tags / browse by system tag | `Ctrl+Alt+Shift+T` / `Ctrl+Alt+Y` |
| Save Quick Capture and open Heddly | `Ctrl+Alt+T` |
| New workspace | `Ctrl+Alt+N` |
| Toggle Markdown preview on the right | `Ctrl+P` or `Ctrl+Shift+M` in the editor |
| Version history | `Ctrl+Shift+H` |
| Import folder / export visible drafts | `Ctrl+Shift+I` / `Ctrl+Shift+E` |
| Settings | `Ctrl+,` |
| Search drafts | `Ctrl+F` |
| Edit the selected search result | `Enter` |
| Clear search, then return to the editor | `Esc`, then `Esc` |
| Back to the list from the editor | `Esc` |
| Run action | `Ctrl+Shift+P` |
| Flag / unflag | `Ctrl+Shift+L` |
| Archive / move to inbox | `Ctrl+Shift+A` |
| Move to trash / restore | `Ctrl+Shift+Backspace` |
| Delete permanently (in the trash) | `Ctrl+Shift+Delete` |
| Inbox, Flagged, Archive, All, Trash | `Ctrl+1` … `Ctrl+5` |
| Collections / Review | `Ctrl+6` / `Ctrl+7` |
| Previous / next heading | `Ctrl+Page Up` / `Ctrl+Page Down` |
| Larger / smaller / default draft text | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` |
| Save capture / send Scratchpad to Inbox | `Ctrl+Enter` |
| Close window / quit | `Ctrl+W` / `Ctrl+Q` |

### Where your drafts live

Drafts are stored in a SQLite database following the XDG Base Directory specification:

| What | Linux |
| --- | --- |
| Draft library | `$XDG_DATA_HOME/dashtext/library.db` (usually `~/.local/share/dashtext/`) |
| Instance socket | `$XDG_RUNTIME_DIR/dashtext/dashtext.sock` |

macOS uses `~/Library/Application Support/app.dashtext.Dashtext/` and Windows uses `%APPDATA%\dashtext\Dashtext\data\`.

### Use Dashtext with a local agent

In 0.9.2 or later, run `dashtext skill install` to install the guide for agents that read `~/.agents/skills`. For Codex, use `dashtext skill install --dir ~/.codex/skills`. Run `dashtext skill` to read the instructions.

Give a trusted agent permission to run Dashtext as your desktop user with access to your library. The skill itself grants no access. For capture alone, use the [write-only API](#capture-from-other-apps).

Try asking, “Save a Dashtext handoff with the decisions, test results and next step. Give me a link so I can resume tomorrow.”

The [agent guide](resources/agents.md) covers setup, search, local tags, history and safe edits when someone else is typing.

## Installation

Download the [latest x86-64 Arch package](https://github.com/phren0logy/dashtext/releases/latest) and follow the checksum and installation instructions there. The [AUR packages](resources/arch/README.md#preview-aur-packages) are pending publication.

The optional [Omarchy bar widget](https://github.com/phren0logy/omarchy-dashtext) can be installed and updated independently. [Watch Quick Capture and Recent in 11 seconds](https://github.com/phren0logy/omarchy-dashtext/releases/download/v0.6.1/dashtext-demo.mp4).

To build locally on Omarchy or x86-64 Arch Linux, run these commands from this checkout with Rust, Git, `base-devel`, `clang`, `cmake`, `just` and the [runtime dependencies](resources/arch/PKGBUILD) installed.

```bash
just package-arch
sudo pacman -U target/arch/dashtext-omarchy-0.15.0-1-x86_64.pkg.tar.zst
```

If you already installed Dashtext under `~/.local`, run `just upgrade-omarchy` from an updated checkout to rebuild and refresh the app and any managed widget and desktop integration together. For an existing trusted Arch package, use `tools/upgrade-omarchy path/to/package.pkg.tar.zst`. Quit Dashtext first. Before the first managed upgrade or a binary change, the helper backs up an existing library to `~/.local/state/dashtext/upgrade-*/library.db`. It includes committed changes from the SQLite write-ahead log. Verification must pass before files are replaced. As with other library backups, capture client credentials and the active editor setting are omitted. The first upgrade saves previous files under `~/.local/state/dashtext/` and records checksums to detect subsequent local edits. For a system installation, use pacman and repeat the integration commands you originally enabled.

Run `tools/update-omarchy` to check public GitHub releases. Add `--channel beta` to include prereleases. The command only downloads and applies an upgrade when you pass `--install` for a user-local installation. Quit Dashtext before installing. The updater checks GitHub’s SHA-256 digest before running the installer. It never runs in the background.

The package includes the desktop entry, icon, examples and optional Omarchy integration. Installing it leaves your keybindings and theme configuration alone.

### Other Linux distributions

[Download Dashtext 0.14.0 for Linux x86_64](https://github.com/phren0logy/dashtext/releases/download/v0.14.0/io.github.phren0logy.Dashtext.flatpak). With Flatpak installed, run these commands in your download folder.

```sh
flatpak install --user ./io.github.phren0logy.Dashtext.flatpak
flatpak run io.github.phren0logy.Dashtext
```

The [standalone Flatpak](resources/flatpak/README.md) keeps its own offline library. Use the native build for Tailscale sync, the Omarchy widget or browser capture.

For a native build, install [Rust](https://rustup.rs/) and the native libraries GPUI uses. On Debian or Ubuntu:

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

### macOS development build

On a Mac with Rust, Xcode command line tools and Python 3, run these commands from the repository root. The last command opens the Inbox with sync off for this session. Quit any running Dashtext instance first.

```sh
cargo build --locked -p dashtext
tools/package-macos target/debug/dashtext target/mac
open --env DASHTEXT_SYNC_OFF=1 target/mac/Dashtext.app
```

The packager creates an ad-hoc signed app for local testing. It refuses to replace an existing bundle. Choose a fresh output directory for another build. This app uses your regular Mac library. [Back up](#back-up-and-recover-a-library) before testing with existing drafts.

Press **Command+Shift+N** in Dashtext to open Quick Capture. **Command+Enter** saves. Use **Esc** to dismiss Quick Capture and keep unfinished text. On this Mac build, **Close Window** can close the Inbox behind the panel or be unavailable when the panel is alone. Use **Command+,** for Settings and **Command+Q** to quit. To open capture from a shortcut while the app is running, run `target/mac/Dashtext.app/Contents/MacOS/dashtext capture` using its absolute path.

Right-click the Dock icon for **Quick Capture**, **Capture from Clipboard** or **Search**. Clipboard capture appends to any unfinished text and waits for you to save. The same commands are available in the File and View menus. Click the Dock icon to reopen the drafts window. Dashtext follows the system accent and Reduce Motion preference.

Opening the app normally enables [draft sync](#draft-sync) by default. Tailscale can be in Applications or on your PATH. Use `python3 tools/test-agent.py target/mac/Dashtext.app/Contents/MacOS/dashtext` for a disposable offline test.

### Windows development build

Use a Windows PC with the MSVC Rust toolchain, Visual Studio C++ Build Tools, a Windows SDK and Python 3. From the repository root in PowerShell, build into a new folder and check the CLI with disposable drafts.

```powershell
python tools/package-windows.py target/windows
python tools/test-agent.py target/windows/dashtext.exe
```

The portable build is unsigned. Open **DashtextDesktop.exe** for the Inbox or make a shortcut to **DashtextDesktop.exe** with the argument `capture`. A second launch sends the command to the running app. Use **dashtext.exe** in a terminal for scripts and agents. Both use the same Windows account’s library.

[Draft sync](#draft-sync) is on by default. To test offline, quit Dashtext first, then use a fresh PowerShell window.

```powershell
$env:DASHTEXT_SYNC_OFF = '1'
.\target\windows\DashtextDesktop.exe capture
```

Press **Ctrl+Enter** to save or **Esc** to keep the capture for later. **Ctrl+Shift+N** opens Quick Capture in the app. **Ctrl+Q** exits. Use **Ctrl+Shift+P** for built-in actions. Windows also supports saved AI instructions and filters made in **Text Actions…**. Scripts and advanced JSON actions require Linux or macOS.

In **Settings → Global Quick Capture**, choose **Ctrl+Alt+D** or **Ctrl+Shift+F10** to capture from another app while Dashtext is running. The default is **Off**. If another app owns the shortcut, choose a different one.

With 64-bit Python, run `python tools/test-windows-shell.py target/windows` to check shortcuts and tray routing on a hidden desktop. The test uses a private taskbar stand-in and a temporary library. Add `--strict-cleanup` to fail the test when Windows reports the known drag-and-drop or window destruction errors. The default reports these as warnings.

Choose **Last window → Stay ready** to keep Dashtext running in the notification area. Click its icon to capture or right-click for Quick Capture, Inbox and Quit. The default is to quit when the last window closes. Dashtext uses Segoe UI and reads the Windows accent, contrast and animation settings.

## Troubleshooting

### It feels slow

Dashtext draws with the GPU through Vulkan. Without a Vulkan driver (in many VMs and remote desktops, for example), it falls back to llvmpipe, which draws every frame on the CPU. Typing and scrolling then lag no matter how fast your CPU is, and Dashtext shows a *No GPU acceleration* notice. Set `DASHTEXT_ALLOW_EMULATED_GPU=1` to hide it.

- Run `vkcube` (from `vulkan-tools`) to check that Vulkan works.
- On machines with two GPUs, choose one with `DRI_PRIME=1`, or with `ZED_DEVICE_ID=0x…` using the device ID shown by `lspci -nn | grep VGA`. Dashtext uses Zed's renderer, so Zed's [GPU troubleshooting](https://zed.dev/docs/linux#zed-fails-to-open-windows) applies too.
- If only the first capture is slow on Linux, run `VK_LOADER_DEBUG=driver dashtext capture` from a terminal with Dashtext closed. Look for a driver that repeatedly fails to load. On an AMD-only machine with an unused NVIDIA manifest, compare a fresh launch with `VK_LOADER_DRIVERS_DISABLE=nvidia_icd.json dashtext capture`. This affects just that launch. Skip this check if you use an NVIDIA GPU.
- Debug builds are much slower than `cargo build --release`.

### Dashtext ignores both typing and clicks on Wayland

A compositor can advertise multiple groups of input devices, called seats. If the keyboard and pointer work in other apps, check whether the compositor added a virtual seat. The Omarchy package prefers the session’s `XDG_SEAT`, then `seat0`, then the first compatible seat. Adding a virtual seat later leaves the keyboard on the selected seat. If that seat disappears, restart Dashtext.

For the same behavior in a local Linux build, run `tools/build-primary-seat --profile release-fast`, then `just test-seats`. This builds `target/primary-seat/release-fast/dashtext` using a temporary copy of GPUI. A plain Cargo build still uses upstream seat selection.

### Building runs out of memory

The release profile uses thin LTO with a single codegen unit. On small machines, build with `cargo build --profile release-fast` instead: it is still optimized, but it compiles in parallel without LTO.

## Project scope

Dashtext helps you capture text quickly, work through your Inbox and send drafts where they belong. Drafts inspired the capture workflow. Our focus is fast, keyboard-driven Markdown editing with optional AI assistance. You choose the text and instruction, review the suggestion and decide where it goes. Capture, search and built-in transformations work without a model.

- **Dashtext** owns editing, local tags, search, actions, history, recovery and how draft changes merge.
- **Heddly** owns system tags, the shared picker, recommendations and provider consent. Local tags work without it.
- **Tailscale** authenticates devices and encrypts traffic. **[tailnet-sync](https://github.com/phren0logy/tailnet-sync)** discovers eligible peers, checks connections and enforces each app’s policy. Dashtext schedules exchanges and retries.
- **Omarchy** sets desktop conventions. The optional integration connects shortcuts, menus, themes and the bar to existing Dashtext commands. The editor works on its own.

## Roadmap

The next priority is everyday Markdown writing. Lists, checkboxes, indentation and undo should behave predictably. Switching between editing and preview should preserve your place. We’ll measure typing, scrolling, preview and autosave on short notes and long drafts, along with Quick Capture startup and first-keystroke reliability.

Inline change controls, additional code highlighting and language-server diagnostics are exploratory ideas only. Dashtext’s scope is writing and processing text. Full code-editor tooling is outside that scope.

Distribution work covers AUR packaging, standalone Flatpak upgrades, Flathub and signed browser extensions.

The CLI and portable skill cover local agent workflows. We’ll consider MCP if an agent needs a connection without shell access.

## Draft sync

On native Linux, macOS and Windows, **sync is on by default** while Dashtext is running. Open Dashtext on two untagged devices you own on the same tailnet. Both must use the same Tailscale account. Shared devices, tagged devices and other users’ devices are excluded.

Tailscale authenticates the device. Any process on an eligible device can claim to be Dashtext, so only use sync with devices you trust.

To keep a first launch offline, run `DASHTEXT_SYNC_OFF=1 dashtext inbox` before opening any other Dashtext window. This affects that process only. Flatpak has no network access.

The number beside **Review** counts drafts awaiting a sync decision. Affected drafts also show a **Review** button in the toolbar. The current draft appears first when it needs attention. Choose **Review collections…** to inspect collection proposals instead. When there are no pending sync decisions, **Review** opens collections directly.

If a move is blocked by a sync conflict, choose **Review** in the notification or go to **Settings → Draft sync… → Review**. The edited draft stays in Inbox while you decide. **Copy** copies the displayed text without resolving anything. Choose **Keep in Inbox** or **Move to Trash** to resolve the conflict. Drafts in Trash are deleted after 30 days. **Review later** or Escape leaves the decision open.

In **Settings → Draft sync…**, turn sync off, exclude a device, refresh the last sync time or review a conflict. Exclusion stops direct exchange. Other devices can still relay copies. If an excluded device re-registers with a new Tailscale ID, exclude it again. A tailnet change pauses sync. Dashtext and Heddly have separate sync switches and exclusions.

The panel lists each device’s connection status separately from its last successful sync. **Not currently visible** means Dashtext remembers a device but can’t confirm its presence. **Offline** means Tailscale sees the device and reports it offline. If sync pauses, check the message for a Tailscale, settings or listening port problem.

Before upgrading from 0.13.1 or earlier, back up `sync.json` from your library directory if present. Keep it with your pre-upgrade database backup. Older builds may reject remembered device names. If you need to restore your previous policy, quit Dashtext and check the backup’s tailnet and exclusions before restarting.

The last sync time advances only when both devices confirm a complete exchange. If the connection drops, saved changes stay in place. Dashtext retries automatically.

Text, local tags, flags, Archive and Trash sync. The active Scratchpad, unsaved captures, Heddly bindings, settings and local revision lists stay on each device. Synced documents include Automerge edit history. When a draft is edited and trashed offline, both choices keep the edited text. Trash empties after 30 days. Permanent deletion syncs too. If another device edited a deleted draft offline, its changed version returns to the Inbox as a new draft. Unrelated versions of the same draft also get separate copies.

The old test library stays in `sync-preview/`. Dashtext carries over its sync preferences without importing test drafts or device timestamps.

See the [limits and two-machine tests](tools/sync-pilot/README.md).

## Contributing

For a new feature, describe the draft workflow it improves and why an existing action or integration falls short. Prefer a small change to an existing command. If several apps need the same behavior, work with the project that owns it. Track work in [Beads](https://github.com/steveyegge/beads).

The `omarchy` branch carries this distribution. Keep general fixes in focused commits. For a contribution to [upstream](https://github.com/joshuadavidthomas/dashtext), start a branch from the latest upstream main and cherry-pick only the relevant commits. Keep desktop-specific integration optional.

`just release-arch` builds a clean committed revision, source archive, checksums and both AUR recipes under `target/release-arch`. The Arch workflow prepares a draft release on a matching version tag. Manual runs build artifacts only. AUR publishing is opt-in and disabled by default. See [release instructions](resources/arch/README.md).

### Desktop acceptance criteria

Apply the shared criteria and the relevant platform criteria to every desktop change. These are design and review requirements. The macOS and Windows ports still need native verification.

- Keep one Rust and GPUI app. Use Drafts as a reference for quick capture. Keep capture, editing, search, tags, history, sync and agent commands consistent across platforms. Follow the host desktop for shortcuts, menus and window behavior.
- Keep the same keys across platforms. Map Ctrl to Command and Alt to Option on Mac. Document any exception and the platform convention it follows.
- Make every action reachable by keyboard. Show active shortcuts beside actions and update hints as focus changes. Expose names and shortcuts to accessibility tools. Check global bindings for conflicts and preserve user overrides.
- Quick Capture must accept the first keystroke. Enter adds a line, Command+Enter on Mac or Ctrl+Enter elsewhere saves, and Esc keeps unfinished text, tags and flags for reopening. A failed save leaves the text available for retry.
- Follow live appearance, language, font, scale and motion preferences. Preserve focus, text and selection when they change. Check long translations, right-to-left layouts, input methods and large text. Translate complete labels and leave user content unchanged.
- Keep desktop integrations optional, event-driven and reversible. Preserve the library, settings and shortcut choices through upgrades.

Verify affected flows on each affected OS with a disposable library. Capture, dismiss, reopen, save, find the draft in the Inbox and reopen it after restart. Check focus return, idle activity and recovery after a failed write. Report the OS, checks run and any gaps. A successful build alone leaves desktop behavior unverified.

#### Omarchy acceptance criteria

Keep the native Rust and GPUI app usable without Omarchy. Follow Drafts for familiar workflows and give Omarchy conventions priority on its desktop.

- Check `omarchy menu keybindings --print` before adding a global shortcut. Keep Super+D for Quick Capture where available. Change existing bindings only with consent.
- Match the Omarchy palette, typography, rounding, scale, motion and language. Preserve Quickshell widget placement and menu customizations.
- Exercise standalone Wayland too. Capture, editing and retrieval must work without Omarchy or Quickshell.

Run `just test-omarchy` for integration changes. Use `just test-wayland`, `just test-themes` and `just test-widget` for the affected surfaces with a built binary. For packaging, run `just test-release` and `just test-upgrade CANDIDATE PREVIOUS` with trusted packages.

#### macOS acceptance criteria

- Use a sidebar with standard window controls, a readable draft list and a quiet editor. Use system typography, accent color, light and dark appearances and Reduce Motion.
- Put commands in native menus with Command shortcuts. Offer menu bar access to capture, search and clipboard capture. Keep Command+Shift+P for the action picker.
- Open Quick Capture as a floating panel and return focus to the previous app on dismissal. Closing the last window keeps the app available. Reopening from the Dock restores the drafts window. Command+Q saves pending work before quitting.

#### Windows acceptance criteria

- Follow Fluent conventions for sidebar selection, the command bar and window controls. Support snapping, keyboard navigation, Segoe UI, system accent, contrast themes and reduced motion.
- Use Ctrl shortcuts, including Ctrl+Shift+P for the action picker. Make global capture configurable. Raise one compact capture window and return focus to the previous app when done.
- Quit on last close by default. In **Stay ready** mode, provide tray access to capture, reopen and quit. Verify that repeated launches reuse the running instance.

### Development

The code is a Cargo workspace:

- `crates/dashtext-core` — the draft model and SQLite storage, with no UI dependencies
- `crates/dashtext` — the desktop app (GPUI and GPUI Component)

The toolchains and tools come from [devenv](https://devenv.sh/), so you need [Nix](https://nixos.org/download/) and devenv. [direnv](https://direnv.net/) is optional: with it, `direnv allow` loads the environment whenever you `cd` into the repository. Without it, run `devenv shell`.

Run `just` to see the development commands (`just test`, `just clippy`, `just fmt`), and `devenv test` to run everything CI checks.

With `heddly` on PATH, run the optional integration tests against a new temporary library. These check concurrent tag changes and the keyboard flow from Quick Capture to a saved draft.

```bash
sandbox=$(mktemp -d) || exit 1
HEDDLY_DB="$sandbox/library.db" HEDDLY_TEST_BIN="$(command -v heddly)" \
  cargo test -p dashtext -- --ignored disposable_library system_tag_editor_round_trip
```

To test suggestions, use a Heddly build with draft review and select its local model. The test creates a temporary library and substitutes a recording shell for the live desktop.

```bash
HEDDLY_TEST_BIN="$(command -v heddly)" cargo test -p dashtext -- --ignored shared_review_round_trip
```

### Desktop verification

Run `dashtext --self-test` for six offline checks using temporary data. The JSON report lists passed checks and remaining gaps. Use the console executable on Windows. Test native keyboard input, preview behavior and window controls separately.

`tools/desktop-ci target/release-fast/dashtext` runs the desktop checks with Docker in a disposable Arch environment. It tests the installer, widget, real Wayland interactions and live theme changes at four display scales. `just benchmark-desktop` measures time to Quick Capture focus, checks the first keystroke on each launch, and records windowless memory (RSS and PSS) and five seconds of idle CPU. The virtual keyboard connects before launch and types as soon as Sway reports focus. Set `DASHTEXT_BENCH_KEY_DELAY_MS=150` to test delayed input. The delay is excluded from focus timings. On a connected Tailscale device, use `DASHTEXT_BENCH_SYNC=1 just benchmark-desktop` to include discovery. The benchmark hides all peers so it cannot exchange drafts. Add `DASHTEXT_BENCH_WRITER=1` to hold a database write lock until Quick Capture receives focus on subsequent launches.

Look for GPUI’s **Selected GPU** line in each run. A headless compositor can fall back to software even when a hardware adapter is listed. Unset `RUST_LOG` to use the benchmark’s default diagnostics. To try a GPU-backed headless compositor, use `DASHTEXT_BENCH_DRM_DEVICE=/dev/dri/renderD128 just benchmark-desktop` with the render node for your GPU.

If cold launches are slow and an unused GPU driver is installed, compare startup with and without its Vulkan manifest. For example, on an AMD-only machine with an unused NVIDIA driver, run `DASHTEXT_BENCH_DRM_DEVICE=/dev/dri/renderD128 tools/benchmark-vulkan nvidia_icd.json`. Use your own render node and an exact filename from `/usr/share/vulkan/icd.d/`. The tool checks that GPUI selected the same Vulkan adapter throughout both runs. If the filtered run is consistently faster, try `env VK_LOADER_DRIVERS_DISABLE=nvidia_icd.json dashtext capture` with Dashtext fully quit. This setting applies to the launched process and its children. Avoid setting it globally or hiding a driver your machine needs.

To refresh the two desktop screenshots from synthetic drafts, run `DASHTEXT_SCREENSHOTS="$PWD/assets" just test-wayland` with a built binary and Omarchy’s Tokyo Night theme installed. This mode writes the screenshots and skips the interaction tests.

Use `cargo test --profile release-fast --locked --all-features -p dashtext markdown_reopen_benchmark -- --ignored --nocapture` to compare reopening a hidden preview after appending text against a fresh parse. It checks rendered text for equality on short and long notes. The optimization applies to appends on drafts over 32 KiB without possible reference definitions.

Run `cargo test --profile release-fast --locked --all-features -p dashtext markdown_editor_benchmark -- --ignored --nocapture` to compare editing short and long Markdown notes. The test separates edits in the middle of a document from appends, which GPUI can parse incrementally. It measures simulated input and layout, opening preview, Page Up, and two different save timings. `settled` includes background preview parsing after the autosave timer fires. `save` measures the synchronous save call on a separate edit. Neither measures physical screen presentation.

Run `python3 tools/test-library-load.py target/release-fast/dashtext` to test 10,000 and 100,000 synthetic drafts. It times common commands and checks concurrent saves, interrupted writes and backup recovery. Add `--baseline PATH` to alternate runs with another binary and compare medians. By default the comparison warns when a slowdown exceeds both 30% and 5 ms. Pass `--tolerance-percent 30 --floor-ms 5` to fail the check on those thresholds. Repeat on an idle machine before drawing conclusions. Run `cargo test -p dashtext narrowing_search_benchmark -- --ignored --nocapture` to compare full and incremental filtering for broad and selective queries in a synthetic 10,001-draft Inbox. This measures list filtering only.

### Headless Wayland test

On Linux, build with `just build --profile release-fast --locked` and run `just test-wayland`. Run `just test-agent` to check the bundled skill, concurrent edits and interrupted input in a disposable library. To check a packaged build, pass its extracted binary as the argument to `just test-wayland`. The test needs Sway, wtype, the SQLite CLI and a Vulkan driver. Mesa lavapipe works on machines without a GPU.

The test creates its own headless compositor, home directory, library and runtime sockets. It checks keyboard search in a narrow tile, forces database write failures, retries a save, recovers erased text from Trash and verifies that a flagged capture with a keyboard-completed tag survives a restart. The temporary directory is removed when the test exits.

### Check AI editing with a local model

To exercise the real action picker with synthetic drafts, start a trusted, offline OpenAI-compatible server and substitute its loopback port and model name below. The last argument is the number of seconds to wait for each reply. Allow enough time for the first request to load the model.

```sh
tools/test-wayland target/release-fast/dashtext --local-ai 11434 my-model 30
```

The test uses a private Wayland clipboard and disposable library. It checks that Copy leaves the original untouched and looks for key details in each edit. Read the printed replies too. Check that dictation keeps the corrected day, the summary distinguishes resolved questions from open ones, and the shorter Markdown keeps completed tasks in the past tense. A loopback server can still forward requests, so check its configuration before running the test.

## License

Dashtext is licensed under the Apache License, Version 2.0. See the [`LICENSE`](LICENSE) file for more information. Each package includes the licences of the [libraries built into it](resources/licenses/THIRD-PARTY.txt).
