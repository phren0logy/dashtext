# Selected text on macOS

From the repo root, build an optional standalone Cocoa service alongside the
Rust app. Use a fresh output directory and specify the final absolute path
of the app you intend to use. Packaging installs and registers nothing.

```sh
tools/package-macos target/debug/dashtext target/mac --service-app "$HOME/Applications/Dashtext.app"
```

To opt in, place the built Dashtext.app at that path and copy only
Dashtext.service into ~/Library/Services. Rebuild the service if you move the
app or upgrade to a build with stdin review. Remove the service bundle to
uninstall it. macOS may require enabling individual entries under System
Settings → Keyboard → Keyboard Shortcuts → Services.

Select text in an app that supports plain-text Services and open its Services
menu. **Save to Dashtext Inbox** runs `new --verbatim` immediately, including
trailing whitespace. **Review in Dashtext…** runs `capture --stdin` and is
included only when the packaged CLI advertises that option. Review never
falls back to saving. The helper reports early launch failures, but cannot
confirm that a long-running capture process displayed a window.

The helper reads the supplied Services pasteboard and sends UTF-8 over a
pipe. It does not use the general clipboard, a shell, or temporary text files.

## Isolated test

Run on a Mac with Command Line Tools. The test uses a unique pasteboard
and runs itself as the fake CLI. It never registers a provider.

```sh
dir=$(mktemp -d)
xcrun clang -fobjc-arc -Wall -Werror -framework Cocoa resources/share/mac/TestService.m -o "$dir/test"
DASHTEXT_SYNC_OFF=1 "$dir/test"
```
