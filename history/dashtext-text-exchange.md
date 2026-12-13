# Text exchange in Dashtext

The most useful question to ask when connecting an app is whether the user wants to **save now**, **review first** or **get text back**. Each choice should be obvious before the original text changes.

[Drafts on Mac](https://docs.getdrafts.com/docs/extensions/capture-window) offers immediate capture and review through Services. Its [system actions](https://docs.getdrafts.com/docs/actions/steps/system) can replace, prepend or append clipboard text. Both ideas fit Dashtext’s existing capture window and action steps.

## What works today

- **In** — Send UTF-8 to `dashtext new --verbatim`. It saves a draft and prints its UUID. Pipe text to `dashtext append "$id"` to extend a known draft. The Linux share helper can save a copy while passing the original stream to the next command. The browser extension previews selected text and its source.
- **Out** — Use `dashtext search --json` to find a draft and `dashtext get "$id"` for its full text. A draft link contains just its ID. Use Markdown export to hand off a set of drafts.
- **Through** — On Linux and Mac, an action can transform the current selection or the whole draft and send the result to the clipboard. The source stays intact. A script can do the same with standard input and output. Use `edit --if-hash` when a script needs to replace the saved text.
- **Clipboard** — Wayland’s `dashtext clipboard` saves immediately. The new Mac Dock command appends to unfinished capture text for review. The two intents need distinct names.

## Recommended first additions

**1. Make the same two commands easy to find everywhere.** Offer **Capture from Clipboard…** and **Copy Selection or Draft** in menus and command search. Show the effective target when possible, such as **Copy Draft** when there is no selection. Use live editor text. Keep ordinary Copy unchanged. Read the clipboard only on request. Do not monitor it or paste into another program automatically.

**2. Give any program a review window.** The following is a proposal.

```sh
git diff --stat | dashtext capture --stdin
```

Open the existing Quick Capture window with the text ready to edit. If it already holds text, offer Append or Cancel. Keep the user's tags, cursor, selection and destination on cancellation. A successful handoff means the window accepted the request. It cannot promise the user eventually saved. For a script that needs an ID, keep using `new`.

Accept bounded UTF-8 over the existing local instance channel. Reject oversized or invalid input without truncating it. Keep content out of URLs, process arguments, temporary files and logs. Explain that unfinished captures use local recovery and saved drafts may sync.

**3. Expose the existing text filters to pipelines.** This example is also proposed.

```sh
dashtext get "$id" | dashtext filter unique-lines |
  dashtext filter sort-lines | wl-copy
```

The same filters could serve PowerShell, Shortcuts and desktop launchers. Begin with sort, remove duplicate lines and toggle tasks. Share the existing line handling, including blank groups and line endings. Read stdin, write stdout and put errors on stderr. No draft or open database is necessary.

## Thin desktop integrations

- On Wayland, pipe selected text from `wl-paste --primary --no-newline` into reviewed capture. Preserve the existing direct-save shortcut.
- On Mac, offer **Save to Dashtext** and **Review in Dashtext…** in [Services](https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/SysServices/Articles/providing.html). Route both through the same capture commands.
- On Windows, start with **Capture from Clipboard…** in the tray and PowerShell examples. Revisit a [Share target](https://learn.microsoft.com/en-us/windows/apps/develop/windows-integration/integrate-sharesheet-receive) when there is package identity and a clear installation path.

Keep the optional HTTP receiver write-only. The local CLI already supports trusted read/write workflows. There is no need for a second background service, an arbitrary script URL or a clipboard history database.

## How to judge it

An editor should be able to send selected text for review with one command. A terminal should be able to save text and retrieve it byte-for-byte. A user should be able to copy a cleaned list into chat without changing the original draft. A cancelled handoff should leave both the current capture and the system clipboard unchanged.
