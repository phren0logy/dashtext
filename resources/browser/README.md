# Dashtext Capture

The toolbar popup saves selected text or a page title, with an editable source URL, tags and flag. It sends only the fields you review. No background listener or automatic page capture runs in the browser.

## Install locally

Use `/usr/share/dashtext/browser` from the Arch package or `resources/browser` from this checkout.

- **Chromium** — Open `chrome://extensions`, enable Developer mode and choose **Load unpacked**. Select the folder.
- **Firefox 140 or later** — Open `about:debugging#/runtime/this-firefox`, choose **Load Temporary Add-on** and select `manifest.json`. Firefox removes unsigned temporary add-ons on restart.

## Connect

1. On Arch, run `systemctl --user start dashtext-capture.service`. For other native builds, keep `dashtext api serve` running in a terminal.
2. In **File → Capture API**, create a token for this browser and copy it. The name becomes the source. For example, name it Firefox to find its drafts with `source:firefox`.
3. Open the toolbar popup, paste the token and choose **Connect**. Allow access to the local receiver if prompted. Dashtext 0.7 checks the token without sending page content or creating a draft. Version 0.6 checks it on the first save.

## Capture

Select text and open the popup. **Add title** puts the article heading above your selection. Without a selection, the popup uses the article or tab title. If the browser blocks selection access, paste your text.

Check the URL for private details. The popup removes common tracking parameters. **Original** restores the full address. **Canonical** uses the page’s suggested link when it has the same origin. You can edit or clear the URL.

Press **Ctrl+Enter** or **⌘+Enter** to save. If confirmation fails, reopen the same tab’s popup and retry without edits to avoid duplicates. **Discard retry** clears the pending request and leaves saved drafts alone.

## Privacy and troubleshooting

- The extension uses `activeTab` and `scripting` to read the current selection on demand. It requests no browsing history, clipboard, or all-sites permission.
- The only network destination is the desktop receiver at `http://127.0.0.1:38471`. The popup checks a token with `GET /api/connection` and sends reviewed captures with `POST /api/drafts`. Redirects are rejected. If the receiver is unavailable, check the user service and the extension's site access for the loopback address.
- The token is stored in the local extension profile, outside browser sync. Anyone with access to that profile may be able to retrieve it. **Forget** removes the local copy. Revoke the token in Dashtext to disable it.
- The popup stores a pending request in browser session memory while awaiting confirmation. Closing a popup before sending loses unsent edits. A browser restart can discard an unconfirmed request.
- Each token allows up to 60 captures per minute. A request including metadata must fit in 1 MiB.

See the [privacy notice](PRIVACY.md) for storage and deletion details.

## Browser packages

From the checkout root, run `tools/package-browser target/browser` with an empty output directory. The two reproducible ZIPs are unsigned. Use the extracted `chrome` or `firefox` folder for local tests and verify with `(cd target/browser && sha256sum -c SHA256SUMS)`. The [store submission guide](https://github.com/phren0logy/dashtext/tree/omarchy/resources/browser/store) includes the signing procedure, screenshots and reviewer instructions. The GitHub workflow prepares artifacts without signing or submitting them.

Before signing, run `DASHTEXT_BROWSER_DIR=target/browser just test-release` from the matching checkout. This checks ZIP contents and checksums, unpacked files when present, browser permissions, Firefox consent metadata, listing copy and image dimensions. With no directory specified it builds fresh unsigned ZIPs in a temporary directory. The combined offline check also validates Flatpak metadata and requires Python 3.11 or later, AppStream and desktop-file-utils. To run only the browser checks, use `python3 tools/test-release.py Release.test_browser_uploads Release.test_store_materials`.

## Tests

From the checkout root, run `node --test resources/browser/tests/*.test.mjs` with Node 22.12 or newer, the SQLite CLI and a local build. The tests exercise a mocked popup and a real receiver on an ephemeral port in an isolated library. Set `DASHTEXT_BIN` to override the default `target/release-fast/dashtext`.

For real browser validation on Linux, build with `just build --profile release-fast --locked` and run `just test-browser`. Install Chromium, Firefox 140 or later, uv, Xvfb with xvfb-run, and xauth. The test needs port 38471 free and stops if the receiver cannot bind. It runs in a private X display with temporary browser profiles, tokens and databases.

The harness builds both browser packages and extracts the matching ZIP into a disposable directory. It adds a Chromium action shortcut and a popup form driver. The original capture code, permissions and receiver handle both requests. It checks the selected Unicode text, source URL, tags and flag in SQLite, then reopens the popup to verify that the token persists and a page title can be saved without its URL. The Firefox step clicks the Extensions menu in a fresh profile at a fixed scale. Toolbar layout changes may require updating the test.
