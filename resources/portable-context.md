# Portable Context Pilot 01 · desktop and iPhone

Use a disposable account or simulator with fictional material. Each tester needs a private copy of the collection. Make two folders named **First** and **Second** in Files, Finder or your file manager. Put a copy of the pilot’s **examples/personal** files directly inside First, or start with a plain UTF-8 file named **workshop.md**. Keep the app, its profile and backups outside both folders.

## Opening the test build

No terminal, account, model or sync service is needed to use the prepared GUI.

| Platform | Open | Reach the folder picker |
| --- | --- | --- |
| Linux / Omarchy | Open **Dashtext Pilot 01** from its prepared folder. The local launcher uses a sibling test profile. The desktop needs a working file chooser portal. | Open **Collections** with Ctrl+6. |
| macOS | Open the test **Dashtext.app** in an isolated test account, offline and signed out of Tailscale. A normal app launch uses that account’s library. | Use Command+6. Grant access to the test folder only. |
| Windows | Extract the whole test ZIP to a writable folder. Double-click **Start.cmd** for the isolated profile. The unsigned Windows build is experimental. Running the EXE directly uses the regular library. | Use Ctrl+6. The GUI runs separately from the terminal command. |
| iPhone | Open Dashtext in the prepared iPhone Simulator. The physical phone prototype requires a separately signed build. | Open **Collections → Add Folder…** and select the test folder in Files. **Choose Inbox Folder…** instead makes a one-time save. |

The pilot covers the desktop and iPhone apps. The browser extensions, share extension, desktop Services and Omarchy widget are capture entry points. They do not run their own collection browsers. There is no separate Android or web editor.

## Local acceptance run

1. Choose **First** with an empty Inbox. Preview a file and confirm that no draft appeared. Create a fictional draft in **Inbox**. On desktop open **Send To** with Ctrl+Shift+D (Command+Shift+D on Mac), press **0**, choose **First** separately and confirm the path before pressing **1**. On iPhone open **Share → Save OKF Note… → Choose Saved Destination**, choose **First**, check the path and use **Save New Note Here**. Verify a new Markdown file with `type: Note` and the fictional text. The original stays in Dashtext. A local success message cannot confirm delivery to another device.
2. Reopen **Collections**. In a different editor, create **peer.md** and change its body while its preview is open. Allow a few seconds for each change. Switch away, change the file again, return, then quit and reopen. The folder choice should persist. Give **First** the local label **Project**. Add **Second** with **Switch collection → Add folder…** on desktop or **Add Folder…** on iPhone. First’s files should disappear. Check that **Send To** or **Save OKF Note** still points to First. Use **Switch collection** to return to First, verify the label and confirm that switching did not write any files.
3. Create **peer.sync-conflict-test.md** next to **peer.md**. Both should remain visible, with a warning on the conflict. Compare the contents. Open **Review** (Ctrl+7 or Command+7 on desktop). Confirm the conflict appears even if the original has no metadata. Dashtext must leave both copies alone. Move the original outside the folder. The old selection should be marked as no longer listed and the remaining conflict should still be available to copy. On a case-sensitive volume, create **Case.md** and **case.md**. Both should appear in Review without approval controls.
4. For an offline check, use a disposable folder only. Disconnect its storage after selecting it, attempt a save, then restore the same location. On desktop use **2** to retry pending copies. On iPhone tap the pending item and choose the original folder. If access expired, reselect the folder. **Forget Collection** clears the browsing bookmark on iPhone. It does not move queued files. Check for the original filename before retrying. A new save creates a different file. If the provider lacks safe hard-link creation, retain the pending copy.
5. In the pilot examples, Orchard says to save locally and tap Send explicitly after reconnecting. The older automatic-send policy is deprecated. The Syncthing evaluation is an overdue draft. Kit’s reminder is private. The viewer shows the original Markdown and simple status hints. It does not apply profile preferences or verify claims.
6. Copy only the agreed sentence into a test draft, add a private line, then select just the agreed sentence. Use **Send To → Clipboard** or **Share Selection** and inspect the result in a scratch document. On iPhone **Save OKF Note** uses the entire current draft. For a response, start a separate draft, choose the original file and save a separate proposal. Look for `status: draft` and a sibling `sources[].resource` link. Open the same folder in **Review**, select the proposal and compare the source (expand **Source** on iPhone). Change the proposal’s status to stable externally. It should leave Review if no other warning applies and remain visible in Collections. Verify that the original bytes and any prior citations are unchanged.

## Tag filtering

Add a note with this header to First. Add a second file that contains only the same title as body text.

```markdown
---
type: Note
title: Cedar
tags: [work/garden, "seed team"]
---
```

In Collections type `Cedar #wo`, then press Tab or tap the matching suggestion. Select the second tag as well. Only the tagged note should match. Check that `#work` alone also finds the note. Switching to Second should clear the filter and suggestions from First.

## Decide on a proposal

In **Review**, select a nonempty draft proposal with a readable source beside it. Try **Reject locally** and reopen the view. The decision should still appear when you select the proposal. Choose **Reopen review**, then **Revise flagged copy**. A new flagged Inbox draft should open for editing. **Accept into Inbox** creates an unflagged copy. Both choices keep the full Markdown and citations. Check that neither collection file changed. Decisions stay on this device, and copies follow the usual draft sync settings.

Change the source or proposal externally and inspect the new comparison. A decision only covers the exact versions you saw. Reopening never deletes earlier copies. Conflict copies, missing sources and notes flagged only for age require manual review.

## Compare sources and browse history on desktop

Add two folders next to each other, `Inbox` and `Proposals`, to **Collections**. A draft in Proposals can cite an original in Inbox using this header.

```markdown
---
type: Note
status: draft
sources:
  - resource: ../Inbox/workshop.md
---
```

Choose **Compare source** to see the cited text next to the proposal. **Stop comparing** restores the default view. Extra comparisons are read-only. Only exact names of direct Markdown files in this folder or a separately saved sibling folder are supported. The viewer skips links, ambiguous names, conflict copies and unavailable sources. Arbitrary relative paths, URLs and nested folders are unsupported.

In the same folder, open a note whose predecessor has `status: deprecated` and `superseded_by: ./current.md` targeting it. **Previous decision** opens that historical note. **Open replacement** returns to the successor. Check that the history stays intact. For plain Markdown without a header, **Open Markdown…** opens the selected file in a separate editor. Only saving explicitly changes the file.

## Optional replication

Pair only disposable folders on your own devices. Keep **Watch for Changes** and periodic scans enabled in Syncthing. On iPhone choose the local SyncUp folder in Files. Foreground SyncUp to let it catch up if iOS suspends it, then return to Dashtext. Test both directions and a save while one peer is stopped. After restart verify filenames and contents on both ends before repeating a save. There is no requirement for continuous background mode.

The open folder view checks direct Markdown children every three seconds and previews UTF-8 files up to 64 KiB. Folder replication covers every file placed in the shared folder. Keep private data outside it. Dashtext’s **Sync All** exchanges library drafts separately. Leave it and **Automatic Sync** off for this trial. Sharing a passage with an agent or person is a separate explicit action.
