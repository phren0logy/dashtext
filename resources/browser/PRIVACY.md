# Dashtext Capture privacy notice

Dashtext Capture sends drafts to the Dashtext desktop receiver on the same computer. It has no analytics, advertising, cloud account or remote capture service. The extension’s developer does not receive the contents of your drafts, browsing history, token or usage data.

## What the popup reads

When you open the toolbar popup on a web page, it reads the active tab’s title and URL. Where the browser allows it, the popup reads the current selection, the article heading or Open Graph title, and the page’s suggested canonical link. It skips selections when a text input, text area or editable region has focus. It has no clipboard permission. The extension does not monitor tabs in the background.

Review the text and source URL carefully. Selected passages, query strings and link fragments can contain private information. Edit or remove them before saving.

## What leaves the browser

Connecting sends your token to the local receiver to check it. Saving sends the token, a request identifier, draft text, optional URL, tags and flag. Both operations use HTTP on the IPv4 loopback interface at `127.0.0.1:38471`. Redirects are blocked. Only connect to a trusted Dashtext installation. A different local process listening on that port could receive the information.

The desktop app stores saved drafts in its local library and may include them in backups. Other software on your computer, including any sync or backup software you configure, may have access to those files. The extension does not sell this data or send it to third parties.

On native Linux, macOS and Windows, Dashtext syncs saved drafts by default while running. Eligible devices must be untagged, belong to you and use the same Tailscale account on the same tailnet. Shared devices are excluded. Synced data includes draft text, any links in the text, local tags, flags and synced edit history. The browser token stays on this computer. Use **Settings → Draft sync…** in Dashtext to turn sync off or exclude a device. Turning sync off leaves existing copies on other devices.

## Storage and deletion

The token remains in this browser profile’s local extension storage, outside browser sync. Someone with access to the profile might be able to read it. **Connection settings → Forget** removes the saved token from this browser. Revoke that token in **File → Capture API** in Dashtext to stop future use.

An unconfirmed capture, including its text and source, is kept in browser session storage to prevent duplicate saves. A successful confirmation or **Discard retry** clears that request. Restarting the browser clears session storage. Removing the extension clears its local storage. To remove drafts already saved, delete them in Dashtext and manage any separate backups.

Use the support contact on the extension’s store listing or contact the [project maintainer](https://github.com/phren0logy). Never post a token or private draft.
