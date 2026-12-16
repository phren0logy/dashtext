# Dashtext for iPhone

This is an offline SwiftUI prototype for iPhone. It uses the same Rust draft model,
UUIDs, SQLite schema and revision history as desktop Dashtext. Its library lives in
the app’s own Application Support directory. It has no sync or AI connection.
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
a signing team in the generated project. Regeneration replaces project edits.

## Verification

Run the UI test on a **fresh, disposable simulator** in English. It writes
a synthetic note and relaunches the app twice. Set `UDID` to that simulator’s ID.

```sh
xcodebuild test -project Dashtext.xcodeproj -scheme Dashtext \
  -destination "platform=iOS Simulator,id=$UDID" -parallel-testing-enabled NO
```

The bridge has its own Cargo workspace so desktop builds do not link mobile
code. Run these checks separately on Linux or macOS.

```sh
cargo test --locked --manifest-path ffi/Cargo.toml
cargo clippy --locked --manifest-path ffi/Cargo.toml --all-targets -- -D warnings
```

Swift queues requests serially off the main thread. Each operation opens the
sandbox database through `dashtext-core`. Only the selected draft crosses into
Swift in full, alongside the unfinished capture when loading the Inbox. The
prototype still reads the entire Inbox in Rust to build summaries.
