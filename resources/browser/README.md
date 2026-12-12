# Dashtext Capture

The toolbar popup saves selected text or a page title, with an editable source URL, tags and flag. It sends only the fields you review. No background listener or automatic page capture runs in the browser.

## Connect

1. Start the optional local receiver with `systemctl --user start dashtext-capture.service` on the Arch package or `dashtext api serve` in a separate terminal. The extension expects the default port, 38471.
2. Create a separate named token per browser in **File → Capture API**. A name such as “Firefox” becomes the source, searchable as `source:firefox`. You can also use `dashtext api create Firefox`. Copy the token when it appears.
3. Use the installed folder `/usr/share/dashtext/browser` or the checkout folder `resources/browser`. In Chromium, open `chrome://extensions`, enable Developer mode, choose **Load unpacked**, and select the folder. In Firefox 140 or later, open `about:debugging#/runtime/this-firefox`, choose **Load Temporary Add-on** and select `manifest.json`. Firefox removes temporary add-ons on restart. This checkout does not contain a signed Firefox release.
4. Allow the extension to access the loopback host if prompted. Open its toolbar popup and paste the token into **Connect to Dashtext**. Save the token and make a test capture to verify the connection.

## Capture

Select text in the main page and click the toolbar icon. With no selection the popup uses the page title. Some protected pages, frames and editable fields restrict selection access. You can always type or paste your own draft. Review the URL, including any private query parameters or fragments, and edit or clear it before saving. Press **Ctrl+Enter** or **⌘+Enter**, or choose **Save to Inbox**.

If confirmation is interrupted, reopen the popup on the same tab and retry without changing the text or token. The receiver uses the same request key to return an existing draft if it already arrived. Editing the request or switching tokens can create another copy. **Discard retry** forgets the pending browser request and reloads the active page. It does not delete an already saved draft.

## Privacy and troubleshooting

- The extension uses `activeTab` and `scripting` to read the current selection on demand. It requests no browsing history, clipboard, or all-sites permission.
- The only network destination is `http://127.0.0.1:38471/api/drafts`. Redirects are rejected. If the receiver is unavailable, check the user service and the extension's site access for the loopback address.
- The token is stored in the local extension profile, outside browser sync. Anyone with access to that profile may be able to retrieve it. **Forget** removes the local copy. Revoke the token in Dashtext to disable it.
- The popup stores a pending request in browser session memory while awaiting confirmation. Closing a popup before sending loses unsent edits. A browser restart can discard an unconfirmed request.
- Each token allows up to 60 captures per minute. A request including metadata must fit in 1 MiB.

## Tests

From the checkout root, run `node --test resources/browser/tests/*.test.mjs` with Node 22.12 or newer, the SQLite CLI and a local build. The tests exercise a mocked popup and a real receiver on an ephemeral port in an isolated library. Set `DASHTEXT_BIN` to override the default `target/release-fast/dashtext`.

For real browser validation on Linux, build with `just build --profile release-fast --locked` and run `just test-browser`. Install Chromium, Firefox 140 or later, uv, Xvfb with xvfb-run, and xauth. The test needs port 38471 free and stops if the receiver cannot bind. It runs in a private X display with temporary browser profiles, tokens and databases.

The harness loads a disposable copy of the extension. It adds a Chromium action shortcut and a popup form driver. The original capture code, permissions and receiver handle both requests. It checks the selected Unicode text, source URL, tags and flag in SQLite, then reopens the popup to verify that the token persists and a page title can be saved without its URL. The Firefox step clicks the Extensions menu in a fresh profile at a fixed scale. Toolbar layout changes may require updating the test.
