# Dashtext Capture store submission

## Listing copy

**Dashtext Capture**

Save selected text, article titles and links to your local Dashtext Inbox. Requires the Dashtext desktop capture service.

Select a passage and open the toolbar popup. Add the article title, check the source link and type a few tags. Press Ctrl+Enter or ⌘+Enter to save it. With no selection, start from the article title. You can remove the URL entirely, restore the original address or use a same-origin canonical link when available.

Dashtext Capture works with the optional receiver in [Dashtext for Omarchy](https://github.com/phren0logy/dashtext). Install the desktop app and start the receiver on the same computer before connecting. Version 0.7 and later check your token during setup. Version 0.6 checks it on the first capture.

The extension only reads the active page when you open it. No account, browser history access, background monitoring or cloud sync is required.

## Store materials

- [Screenshot](capture.png) shows the actual Chromium popup with a fictional local article and disposable profile. It is a 1280 × 800 RGB PNG.
- [Small promotional tile](promo.png) is a 440 × 280 RGB PNG. The [128 px store icon](../icon-128.png) is included in both uploads.
- [Public privacy notice](https://github.com/phren0logy/dashtext/blob/omarchy/resources/browser/PRIVACY.md). Check the link after publishing the branch and use the same notice for both stores.
- [Source and support instructions](https://github.com/phren0logy/dashtext/tree/omarchy/resources/browser). Prepare an owner-controlled support contact in the store account before submitting.

## Reviewer notes

The single purpose is to capture a user-reviewed draft in the local Dashtext library. The extension uses `activeTab` for the current tab and `scripting` to read the selected passage and article metadata. It uses `storage` for a profile-local token and session-only retries. The loopback host permission lets the popup contact the receiver. Its content security policy limits connections to HTTP port 38471 on 127.0.0.1. There is no remote code or background script.

Declare authentication information, browsing activity and website content for the local transfer. This includes a user-supplied bearer token, optional page address and reviewed text. The extension does not send information to an external server. Review the store’s current questions before attesting to any disclosure.

1. Install Dashtext for Omarchy on a desktop test machine. Use a disposable user profile. Start `dashtext api serve` in a terminal.
2. Create a write-only token with `dashtext api create Browser` in another terminal. Paste it into the popup and choose **Connect**. No test draft should appear.
3. Select a sentence on an ordinary HTTP or HTTPS page, open the popup, add tags and save. Confirm the saved text and link in Dashtext.
4. Reopen without a selection, clear the link and save again. Check the title and absent source in the Inbox. Forget the token and revoke it in the desktop app.

The upload contains the readable JavaScript, HTML and CSS shipped to users. There is no transpilation or minification. The packager removes Firefox-only settings from the Chrome manifest and includes only runtime files and the license. Do not upload the whole artifact, development checkout or test profiles.

## Verify the 0.11.0 handoff

Use the two unsigned ZIPs from the complete staged release. From the matching checkout, verify them against the source, store materials and combined release checksums before sending either file to a store.

```sh
release=target/release-arch/dashtext-omarchy-0.11.0
DASHTEXT_BROWSER_DIR="$release" python3 tools/test-release.py Release.test_browser_uploads Release.test_store_materials
```

| Upload | SHA-256 |
| --- | --- |
| `dashtext-capture-0.11.0-firefox.zip` | `c705920dd4e62783a8b38b2344c43d0f6524a8adbaff60eb373d6dd999000f2a` |
| `dashtext-capture-0.11.0-chrome.zip` | `7ce8e6388be5be5e6c041e29a2f882e596983fdbdf30caf0a70864d519d8c9be` |

Keep the unsigned files and checksums unchanged. For a returned XPI, use this same release directory as `DASHTEXT_BROWSER_DIR` in the comparison below. A signed package and store listing each require separate owner action.

## Firefox desktop signing

Run `tools/package-browser target/browser` in a clean checkout with an empty output directory. Review the Firefox ZIP and check its digest. The ZIP is unsigned. Choose one distribution channel after owner approval.

For an unlisted signed XPI, submit the Firefox ZIP to [Mozilla’s developer hub](https://addons.mozilla.org/developers/) for self-distribution. Alternatively, with a reviewed installation of [web-ext](https://extensionworkshop.com/documentation/develop/web-ext-command-reference/#web-ext-sign) and the owner's AMO credentials in `WEB_EXT_API_KEY` and `WEB_EXT_API_SECRET`, the following command **uploads the extension to Mozilla**.

```sh
web-ext sign --channel unlisted --source-dir target/browser/firefox --artifacts-dir target/browser-signed
```

Keep credentials out of shell history and build artifacts. Verify the returned signed XPI in a fresh Firefox profile before distributing it. For a public listing, use the listed submission flow in the developer hub with the materials above. Desktop Firefox 140 supports the declared consent metadata. Android is outside this extension’s scope. The Mozilla linter may warn that Android introduced the same key in version 142.

Before distributing the returned XPI, compare it with the original upload ZIP. Keep both files unchanged.

```sh
DASHTEXT_BROWSER_DIR=target/browser DASHTEXT_FIREFOX_XPI=/path/to/returned.xpi just test-release
```

This checks that only signing metadata was added. Firefox still needs to verify the signature during normal installation in a fresh profile.

## Chrome Web Store

Upload the Chrome ZIP through the [developer dashboard](https://chrome.google.com/webstore/devconsole/) after owner approval. Supply the listing copy, screenshots, permissions explanations, privacy details and reviewer steps above. Confirm the public support contact, publisher identity and distribution settings. Save as a draft for review before submitting.
