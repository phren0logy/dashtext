# Dashtext for iPhone

This is a SwiftUI prototype for iPhone. It uses the same Rust draft model,
UUIDs, SQLite schema and revision history as desktop Dashtext. Its library lives in
the app’s own Application Support directory. The default build works offline. There is no AI connection.
Deleting the app or erasing its simulator removes that local library. Use sample
text while testing.

## Try it

Open **Quick Capture**, type Markdown and tap **Save**. The first line becomes
the title in the Inbox. Tap a draft to edit it. A hardware keyboard can use
Command-N in the Inbox and Command-S in the editor.

**Close** keeps an unfinished capture for later. Tap **Resume capture** to return
to it. Clear the text and close to discard it. A pause of 350 ms also schedules
a local recovery write. Abrupt termination may interrupt that write.

Existing drafts require **Save**. **Cancel** asks before discarding edits.
If another writer has changed the text, saving fails and keeps your edit open.
Copy the text before leaving the editor in that case.

## Write and organize

Use the writing bar to format selected text, or tap **Bold** or **Italic** before
typing. **Heading** toggles a heading on the selected lines. **Toggle Task**
adds a checkbox or switches it between checked and unchecked. With a hardware
keyboard use Command-B, Command-I, Option-Command-H and Shift-Command-X.

Swipe right to flag a draft. Swipe left for tags and archive, or touch and
hold for all commands. Choose existing tags or enter comma-separated names.
The folder menu switches between Inbox, Flagged, Archive and All Drafts.
Search the current view using text, a tag such as `tag:work`, or both.

## Shortcuts

Search for Dashtext in Apple's Shortcuts app. The three actions require
authentication. Pass text directly from a previous action.

- **Save to Dashtext** creates an Inbox draft and returns it to Shortcuts.
  It leaves unfinished Quick Capture text alone.
- **Review in Dashtext** queues the text locally and opens the app. Close any
  open editor to review it. If a capture is unfinished, choose whether to
  append. Tap **Save** when ready.
- **Append to Draft** adds text on a new line. Pick a draft by searching or
  pass the draft returned by Save. The suffix distinguishes duplicate titles.
  Finish editing that draft before appending to avoid a stale save.

Shortcuts work offline. Saved changes can sync through **Sync All** or, if you enable automatic sync, while Dashtext is open.

## Dictate in the editor

Tap the microphone in Quick Capture or a saved draft. Allow microphone and
speech recognition access when asked. Speak, then tap **Done** to finish or
**Cancel** to discard the recording. The final text replaces the selection
or appears at the caret. Use the editor's **Save** to commit it.

Dashtext uses Apple's on-device speech recognition for the current locale
and does not store recordings. Unsupported languages or missing on-device
recognition can prevent dictation. The keyboard remains available.

## Wispr Flow through Shortcuts

For a voice capture shortcut without switching keyboards each time, complete
[Wispr's iPhone setup](https://docs.wisprflow.ai/articles/1986921789-how-to-set-up-flow-shortcuts-for-iphone)
and enable Live Activities. Create a shortcut called **Dictate to Dashtext**.

1. Add Wispr Flow's **Quick Dictation to Clipboard** action.
2. Add **If** and check that the action result **has any value**.
3. Inside the condition, add **Save to Dashtext** or **Review in Dashtext**.
   Set **Text** to the dictation result variable. Avoid reading the system
   clipboard, which might contain unrelated text after cancellation.
4. Run the shortcut from outside a text field. Optionally assign it to the
   iPhone Action Button.

Wispr can insert directly into a focused field when its keyboard is active.
Cancellation, silence or a timeout can also leave the shortcut without text.
Wispr handles audio under its own settings. The editor microphone uses Apple
speech recognition independently.

## Paste and share

The Inbox Paste button opens clipboard text for review. To capture directly
from another app, open Dashtext once after installation, then use **Share →
Dashtext**. The full app and its Share Extension need matching App Group
profiles. A host-only Smoke build can share out but cannot receive shares.

- Share a passage, a web page or one image. When the sender supplies a URL,
  Dashtext formats a Markdown link and quotes any accompanying passage. It
  uses the supplied title or the host name without requesting the page.
- Photos and screenshots produce editable text only. On-device Vision reads
  the image. Dashtext uses spacing and indentation to separate paragraphs
  and join likely wrapped lines, converts bullets and checkboxes to Markdown,
  and preserves numbered list markers. It formats recognized HTTP, HTTPS
  and www addresses as links without visiting them. Check the preview before
  saving, especially for columns, small type and links split across lines.
  Dashtext saves no image or attachment.
- Edit the text and tap **Save** to create an Inbox draft with optional
  comma-separated tags and a flag. An unfinished Quick Capture stays intact.
- Choose **Destination → Append to draft…** to search the latest 30 matches
  by title, text or tag. The ID suffix distinguishes identical titles. If
  the draft changes during the write, review and retry.
- Choose **Review later** to queue text. Open Dashtext and tap the incoming
  tray button. If you have unfinished writing, **Save as Separate Draft** opens a new Inbox draft and preserves the unfinished capture. **Append and Review** combines the two texts. Cancel keeps the incoming share queued.

In the editor, use **Share** for current text, just the selection, or a
**Markdown File**. A long press on a draft row shares the saved version.
The temporary file is named `Draft.md` and contains only Markdown text.
Sharing does not save, move or archive the original. Cancelling the sheet
cannot recall a copy already delivered to another app.

The full app initializes the App Group database. On first use it copies
any existing private library with SQLite’s backup API, including committed
WAL changes, retaining the original for rollback. Later changes live in the
group database. Back up that database before changing builds. A host-only
build reads the private database and cannot see later group writes. The
extension uses an offline Rust build. Tailscale credentials stay in the
main app’s private Application Support directory.

### Try a round trip with T3

Use a fictional note for the first test. Shared text can persist in T3 and
in the model provider’s history. Save the original before leaving Dashtext.

1. In Dashtext, choose **Share Selection** for an excerpt or **Share Text**
   for the whole note. Choose T3 if it appears in the system share sheet.
2. Inspect the destination and the entire T3 composer. Shared text may join
   an unfinished request. Remove unrelated text and choose the intended
   project and agent. For example, ask for a two-line invitation based on
   a seed exchange on March 6 at 10 AM in the Cedar Room. Send explicitly.
3. Use **Share response** on the individual reply. Check for private commentary
   or extra text before sharing. Choose Dashtext, then **Review later**.
4. In **Inbox**, tap the incoming tray. If Quick Capture is occupied, choose **Save as Separate Draft**. Otherwise review the new capture and save it. Confirm the original and any unfinished writing remain intact.
5. To compare a reply against a Markdown original, use **Share → Save OKF Note… → Choose Saved Destination**. Select the folder containing the original, tap its filename, check the preview and choose **Save Current Draft as Separate Proposal**. Open **Review** in the same collection and check the source.

This is a manual handoff through the [T3 composer](https://github.com/pingdotgg/t3code/blob/f8bb70f05e99ebe10e4c8548f7be11e2237e4fb5/apps/mobile/src/features/sharing/IncomingShareProvider.tsx).
The [reply share action](https://github.com/pingdotgg/t3code/blob/f8bb70f05e99ebe10e4c8548f7be11e2237e4fb5/apps/mobile/src/features/threads/ThreadFeed.tsx#L664-L683)
sends text without a Dashtext draft ID. Confirm the original yourself.
If either app is missing in the share sheet, copy the selected text and
paste it into a new request or capture. Check T3 for a pending request before retrying.

## Build on Apple Silicon

Use Xcode with an iOS simulator runtime, XcodeGen and a rustup toolchain meeting
the workspace Rust version. The deployment target is iOS 17. Run from this directory.

```sh
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
export RUSTUP_TOOLCHAIN=stable
rustup target add aarch64-apple-ios-sim
xcodegen generate
open Dashtext.xcodeproj
```

Choose the Dashtext scheme and an iPhone simulator, then Run.
For a physical iPhone, add the Rust target `aarch64-apple-ios` and choose
the same signing team for Dashtext and DashtextShare. Both profiles need the
App Group `group.io.github.phren0logy.Dashtext.phone`. Regenerating the
project replaces signing edits. A simulator build does not need provisioning.

Use the permanent bundle IDs `io.github.phren0logy.Dashtext.phone` for the app
and `io.github.phren0logy.Dashtext.phone.Share` for the extension. If automatic
signing creates profiles with empty App Group lists, open **Signing & Capabilities**
in Xcode for each target and confirm the same group is checked. Rebuild and
verify that both the signed entitlements and the embedded development profiles
include that group.

The original Smoke app has a different bundle ID. Its private library is
outside the permanent app’s container. Back up Smoke separately and verify
the library transfer before removing it. The first-run database copy above
only handles an existing private library under the same app identity.

## Save an OKF note

In Quick Capture or the editor, open **Share → Save OKF Note… → Choose Inbox Folder…**. Select the existing **Inbox** folder in Files. This copies the entire current text into a new Markdown file with `type: Note` and leaves the original intact. Tags, history and credentials are excluded. No peer setup is required for folder capture. Existing sync settings still apply to the original draft.

Dashtext queues the copy locally before writing to the provider. The pending count covers all folders on this iPhone. A zero count does not confirm delivery to another device. If the folder goes offline or refuses safe publication, return to **Save OKF Note…** from any nonempty draft, expand **Retry Pending Notes** and tap the pending item. Choose the same folder to retry under the same filename. Starting another capture makes another file. Changing or renaming the original folder can prevent retry. Pending items are separate from the SQLite export, so keep the app and original drafts until you verify delivery.

The folder must support hard links and exact readback. Some Files providers may not offer these operations. Closing the sheet does not cancel a write. If a provider stalls, other deliveries wait until it returns. A verified local copy alone cannot establish server-side delivery.

### Inbox, Collections and Review

**Inbox** holds your drafts and incoming shares. Open **Collections** to browse a folder directly from Files. **Review** filters that same folder to drafts, overdue or unrecognized freshness dates and possible conflict copies. Tap a proposal and expand **Source** to compare it with the current linked Markdown file in the same folder when available. Browsing leaves the files and your private library unchanged.

In **Collections**, search includes stable notes and drafts pending review. An OKF note without a status defaults to stable. Only stable notes are ready. Clear the filter to browse deprecated notes and unknown status values. A deprecated note can link to a replacement in the same folder. Open it to check its status and text. Following the link never approves a draft or rewrites a file.

For a nonempty proposal with a readable source in the same folder, choose **Accept into Inbox** to open a new draft or **Revise flagged copy** to flag it for further editing. Both keep the proposal’s full Markdown. **Reject locally** records a decision without creating a draft. Neither file is rewritten. Decisions apply on this device to the exact versions compared. Select the proposal again to see the decision or **Reopen review**. Earlier copies remain in the library and follow your usual draft sync settings.

In **Collections**, filter by filename, title or tag. For example, `pilot #work #team` requires the text “pilot” and both tags. A parent tag includes descendants such as `work/design`. The search uses local metadata, never body text. Plain files and files without readable metadata remain listed by filename.

Tap a suggested tag to add it, then add another to narrow results. Counts reflect direct tag assignments on notes matching the completed filters. **Switch Collection** recalls a bookmark. **Local label** helps distinguish Personal, Project and Shared folders without changing permissions. **Forget Collection** removes only the browsing entry. **Forget Destination** in the save sheet clears its separate selection. Neither operation changes queued saves.

### Using SyncUp

For [Portable Context Pilot 01](../README.md#portable-context-pilot-01-and-syncthing), pair your devices in SyncUp and Syncthing and share a dedicated local folder with file watching enabled. Keep a separate folder per tester. Open **Collections → Add Folder…** and pick **On My iPhone → SyncUp → your folder → Inbox**. An ordinary local folder also works. This choice only grants access for browsing and explicit saves. **Forget Collection** removes the browsing bookmark. Rechoose the folder if access expires.

From a draft, open **Share → Save OKF Note…** and check the bookmarked path. **Save New Note Here** writes the entire draft. To share only an excerpt with another app, select it in the editor and choose **Share Selection**. Check the destination and text before sending. Keep any response in a separate draft. Tap an original filename in Live Inbox, review its preview and use **Save Current Draft as Separate Proposal** to write the response alongside it with a relative source link. A warning triangle marks possible conflict copies. Compare them before acting.

As on desktop, `index.md` and `log.md` are excluded. The preview retains optional PortableAI sections and shows simple status and review-date hints. A stable label does not verify a claim. Check the raw frontmatter for source history and complex YAML. No profile is attached to a share automatically.

The sheet checks direct Markdown files every three seconds while active and immediately on resume. It never imports files into your library. SyncUp controls replication. iOS may suspend it, so foreground SyncUp to let it catch up, then return to Dashtext. No continuous mode is required. Check the receiving folder before assuming delivery or retrying. Local verification gives no guarantee of background delivery. The optional Rust sync below is independent.

## Backups and recovery

Open **Settings → Backups & Recovery** to see verified copies on this iPhone.
**Back Up Now** makes a local snapshot. While active, Dashtext checks on
foreground entry and hourly for a new day. It keeps the newest copy for
each of seven days and four weeks with activity. A copy can represent both.
Deleting the app removes local copies. Before a schema upgrade, the phone
also verifies and preserves a separate original-schema database. If that
fails the migration stops.

**Set Up Encrypted Backups** creates a recovery key. Save it in a password
manager, confirm it and choose a synced or network folder in Files. Setup,
daily snapshots and **Back Up to Files Now** each write a new encrypted
file. Dashtext verifies the bytes in Files. Check delivery on another device
before relying on the provider, especially before deleting the app. Manage
old encrypted copies in Files. Turning off backups forgets the device key.
Keep the saved key for older copies.

To recover, select a local copy or enter the key and choose **Preview
Encrypted Backup…**. Check the date and counts. **Replace Library** replaces
drafts, history, tags and unfinished capture. It first verifies a safety copy
of any current library and keeps the three latest such copies. Automatic
sync stays off. Check the result before reconnecting to peers.

Full snapshots also merge pending shares, Shortcut reviews and queued
Markdown exports by ID. They fill unset punctuation preferences and missing
labels for matching collections. Folder access, Tailscale credentials and
encryption keys stay local. Choose folders again on a new device. Retry
pending exports explicitly. If the library restores but writing pending
files fails, keep the backup and retry after fixing storage access.

Use **Settings → Save Backup to Files…** to export an unencrypted library
snapshot. Choose a private location. It includes drafts, tags, history and
unfinished capture text. Tailscale credentials stay on your phone.

Use **Preview Library from Files…** for your own trusted database exports.
These older files omit pending queues and phone preferences.

## Optional foreground sync

Build for an actual iPhone with the Xcode build setting
`DASHTEXT_PHONE_SYNC=YES`. The Rust bridge pins an experimental
[tailnet-sync revision](https://github.com/phren0logy/tailnet-sync/commit/d1260d625f69e53a732709777423d47c36eb5fca).
The embedded node also requires Go 1.27.5. Set `GO` to the Go executable
if Xcode cannot find it. An older Go installation with automatic toolchain
selection can fetch the module’s required version.

Settings also lets you adjust Apple dictation punctuation, check microphone
and speech permissions, and follow the Wispr Flow setup guide for Shortcuts.
The microphone button continues to use Apple dictation.

1. Back up your libraries before connecting. Open **Draft Sync** and tap
   **Connect to Tailscale**. Follow the sign-in link. This creates a separate
   device called `dashtext-iphone`. Node state is excluded from device backups.
2. Open native Dashtext on your computers. Return to the phone and use
   **Refresh Devices** if needed. After the first connection, opening Draft
   Sync refreshes the list automatically. Discovery alone sends no drafts.
3. Tap **Sync All** and review the device names before confirming. This
   exchanges saved drafts, tags, history and deletions with the listed online
   devices. Other synced devices can relay these changes. Unfinished capture
   text stays local.
4. Keep Dashtext open while it contacts each device. If a later exchange
   changes the phone library, Dashtext revisits earlier successful devices
   once to pass those changes along. A failed connection does not block the
   next device. **Stop** cancels the remaining work and preserves saved changes.
5. Check each result. Tailscale can report a device online even when Dashtext
   is closed. Refresh and use **Sync All** again for offline devices, pending
   changes or edits made during the return pass.

For hands-free updates, turn on **Settings → Automatic Sync** after connecting.
This is off by default. Confirm once to include all eligible online devices,
including ones you add later. Dashtext checks when it opens, returns to the
foreground or saves changes. It waits while you edit. Keep the app open
to finish, and use **Sync All** to retry or see individual results.

The phone initiates each exchange. It does not listen for desktop connections
or run scheduled background sync. This pilot does not implement desktop
conflict review. Use the desktop for resolving folder conflicts. Simulator
and host builds disable node startup, even with the feature compiled in.
Use only the in-memory tests below for synthetic data.

## Verification

Check the sync order, offline skips, failed connections and bounded return
pass on macOS without starting a node or opening a library.

```sh
cd ios
out=$(mktemp -d)
cargo build --locked --manifest-path ffi/Cargo.toml
swiftc -import-objc-header ffi/dashtext.h App/Library.swift App/OKFInbox.swift Tests/OKFInboxTests.swift ffi/target/debug/libdashtext_mobile.a -o "$out/inbox"
"$out/inbox"
swiftc -import-objc-header ffi/dashtext.h App/Library.swift App/OKFInbox.swift App/OKFQueue.swift Tests/OKFQueueTests.swift ffi/target/debug/libdashtext_mobile.a -o "$out/okf"
"$out/okf"
swiftc App/OKFFolders.swift Tests/OKFFoldersTests.swift -o "$out/folders"
"$out/folders"
swiftc -target arm64-apple-macosx14.0 -import-objc-header ffi/dashtext.h App/Library.swift App/OKFInbox.swift App/OKFQueue.swift Share/SharedInbox.swift Share/ShareImport.swift Tests/HandoffTests.swift ffi/target/debug/libdashtext_mobile.a -o "$out/handoff"
"$out/handoff"
swiftc App/EncryptedBackup.swift Tests/EncryptedBackupTests.swift -o "$out/encrypted"
"$out/encrypted"
for test in BackupExtrasTests SnapshotTests; do
  swiftc -target arm64-apple-macosx14.0 -import-objc-header ffi/dashtext.h App/Library.swift App/OKFInbox.swift App/OKFQueue.swift App/OKFFolders.swift Share/SharedInbox.swift App/BackupExtras.swift App/Snapshots.swift Tests/"$test".swift ffi/target/debug/libdashtext_mobile.a -o "$out/$test"
  "$out/$test"
done
swiftc App/SyncBatch.swift Tests/SyncBatchTests.swift -o "$out/check"
"$out/check"
swiftc App/DraftExport.swift Tests/DraftExportTests.swift -o "$out/export"
"$out/export"
swiftc -target arm64-apple-macosx14.0 Share/ShareImport.swift Tests/ShareImportTests.swift -o "$out/import"
"$out/import"
```

Run the UI tests on a **fresh, disposable simulator** in English. They write
synthetic notes and relaunch the app. Set `UDID` to that simulator’s ID.

```sh
xcodebuild test -project Dashtext.xcodeproj -scheme Dashtext \
  -destination "platform=iOS Simulator,id=$UDID" -parallel-testing-enabled NO
```

Run recovery separately on a new, empty simulator named `DashPhase-*`.
The test replaces its library and checks the safety copy after relaunch.
Use the new simulator’s ID for `UDID`.

```sh
xcodebuild test -project Dashtext.xcodeproj -scheme Dashtext \
  -destination "platform=iOS Simulator,id=$UDID" -parallel-testing-enabled NO \
  -only-testing:DashtextUITests/RecoveryTests DASHTEXT_PHONE_SYNC=NO
```

The bridge has its own Cargo workspace so desktop builds do not link mobile
code. Run these checks separately on Linux or macOS.

```sh
cargo test --locked --manifest-path ffi/Cargo.toml
cargo clippy --locked --manifest-path ffi/Cargo.toml --all-targets -- -D warnings
# With the Go toolchain available, also check the shared protocol offline.
DASHTEXT_SYNC_OFF=1 cargo test --locked --manifest-path ffi/Cargo.toml --features phone-sync
```

Swift queues requests serially off the main thread. Each operation opens the
sandbox database through `dashtext-core`. Only the selected draft crosses into
Swift in full, alongside the unfinished capture when loading the Inbox. The
prototype still reads the entire Inbox in Rust to build summaries.
