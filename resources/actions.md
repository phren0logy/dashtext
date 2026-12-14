# Actions in Dashtext

Open a saved draft and press **Ctrl+Shift+P** on Linux and Windows or **Cmd+Shift+P** on macOS. Type an action name, or start with `@` to search groups. For example, `@markdown` lists Markdown actions and `@drafts/prepend` finds **Prepend to Draft…**. Matching ignores case and accepts group prefixes. Use the arrow keys to choose an action, Enter to run, Ctrl+Enter (Cmd+Enter on macOS) to preview, or Esc to cancel.

## Edit with AI

AI editing is optional. You choose and connect a server or CLI on each device. Capture, search, manual editing and built-in text filters work without one.

**Tighten** asks the provider to keep completed work distinct from plans and requests. Check the wording before you replace text. For example, if “I reviewed the plan” becomes “Review the plan”, press **Space** on that change to keep the original sentence while accepting other edits. Check dates, amounts, link destinations and task boxes too.

Open a saved draft and select the passage you want to edit. Press **Ctrl+J** (**Cmd+J** on Mac). With no selection, Dashtext uses the whole draft.

In native builds you can edit unsaved captures, compare suggestions, use writing profiles and test CLI providers. Flatpak supports saving instructions but cannot generate replies.

1. Press **F6** to choose a provider. Check the destination, text scope and byte count. Dashtext remembers the provider on this device.
2. Pick a preset or type an instruction. **Generate** sends the selected text and instruction once. Dashtext never switches providers on failure. **Esc** stops waiting but cannot recall a request.
3. Use **←** and **→** to review changes. **Space** rejects or restores the current change. **Shift+Space** does the same and moves to the next change. All changes start included. The result shows how many you kept. Rewrites with more than 512 changes appear as a single edit.
4. Press **R** to refine the instruction. Each attempt starts from the original text. **Esc** during refinement returns to review. **P** and **N** cycle through the last eight suggestions, preserving your choices for each. Switching suggestions resets the destination to **Copy**.
5. The confirmation button names the selected destination. Release **Enter** after generating a suggestion, then press it again to confirm. The default is **Copy**. To choose a destination, press **1** to replace, **2** to copy, **3** to append or **4** to create an Inbox draft, then **Enter**. Quick Capture offers only Replace and Copy. **Esc** closes review and clears the alternatives.

The limit is 64 KiB each for input and reply, and 4 KiB for the instruction. Empty replies are rejected. If the source changes during review, Dashtext blocks edits and keeps the suggestion open. Press **2** then **Enter** to copy it, or **Esc** to start again with the newer text. Dashtext keeps prompts and replies out of the action log. Saved edits follow normal history and sync settings.

### Edit text from another app

Copy the text and run `dashtext capture --ai --clipboard`. On Wayland, use `dashtext capture --ai --primary` for the current selection. Both commands need `wl-clipboard` on Wayland. You can also pipe text to `dashtext capture --ai --stdin` or use `dashtext capture --ai --files note.md`.

If you have unfinished text, confirm **Append**. Check that only the incoming text is selected before pressing **Generate**. **Enter** copies the reviewed result and dismisses Quick Capture when possible. Paste it in the original app yourself. If Dashtext stays open to keep the clipboard available, switch back manually. Clipboard managers may retain copies.

Copy keeps the original input in local recovery. Replace updates the capture and leaves it open with tags and flags intact. Use the usual Save command to create an Inbox draft.

### Writing preferences

Press **F8** in the AI dialog. Enter a preference such as “Use Canadian spelling. Keep product names unchanged.” Press **Tab** to name the profile, then **Enter** to save. Leave the name blank for the default profile. A new name saves a copy. Save empty text under the current name to clear that profile.

Use **F9** to switch profiles and **Shift+F8** to include the selected profile once. Switching profiles or sending the request clears that choice. Include it again for a retry or refinement.

Profiles stay in this device’s library and backups. Saved actions omit them. Each profile can use up to 2 KiB of the 4 KiB instruction limit.

### Choose a provider

**Server** takes an OpenAI-compatible base URL and model name. For example, use `http://127.0.0.1:11434/v1` or `http://workstation:8080/v1`. Dashtext adds `/chat/completions`. Use HTTP or HTTPS on localhost or another verified Tailscale device you own. Enter its short name, full MagicDNS name or Tailscale IPv4 address. Draft sync can stay off.

With **Server** selected, press **F7** to check the connection and list models. This sends only a request for the model list. Choose with the arrow keys and **Enter**. If the server has no model list, type the model name yourself.

Dashtext uses [async-openai](https://crates.io/crates/async-openai) and ignores ambient OpenAI keys and endpoints. Redirects, public servers and credentials in URLs are blocked. Use a server that needs no API key or configure authentication in your own gateway or CLI. A server can forward or log text.

**Codex**, **Claude Code**, **LLM** and **AIChat** use an installed command (`codex`, `claude`, `llm` or `aichat`). A check mark means Dashtext found the executable. To test access, press **F7**. This runs the selected command with a fixed sample asking for “OK”. The test may use your provider account. It sends no draft, instruction from the editor or writing profile. Configure the tool first. Make sure the desktop app can find it on PATH. Leave the model blank for the tool’s default. Dashtext requests a one-off response and limits agent tools. The command runs with your account and can access files, log text or contact cloud services. Check the tool’s configuration before sending private text.

**Custom** takes an absolute path to a trusted executable (`.exe` on Windows). Dashtext runs it directly without arguments in an empty temporary folder. Standard input contains an editing instruction followed by a single JSON line with `instruction` and `source`. Return plain UTF-8 on standard output and exit successfully within two minutes. Esc stops the direct child process. A separate process it launched may continue.

### Reuse an instruction

Press **Ctrl+Shift+P** and type `@ai` to find built-in and saved instructions. Try **Clean Dictation**, **Challenge This**, **Think It Through** or **Draft a Reply**. Enter opens the instruction for review. You can change it for one run. **Shift+Enter** adds a line.

To save your own instruction, press **Ctrl+J**, type it and press **Ctrl+Shift+S**. Name the action and press **Enter**. Saving needs no model and sends nothing. In the AI dialog, **F2** updates a saved action or renames it without losing its shortcut. Use **Ctrl+Shift+S** to save a separate copy.

To assign a shortcut, find the action in the picker and press **Ctrl+3** for an unused slot. Here **F2** stars the action. Press **Esc** to close the picker. **Ctrl+Alt+3** now opens that instruction. On Mac, use **Cmd** for Ctrl and **Option** for Alt.

### Process one Inbox draft at a time

Press **Ctrl+Alt+I** to process the Inbox. Press **Ctrl+Shift+P** and type one of these searches, then **Enter** to review the instruction.

- `@ai/handoff` — **Find the Handoff** quotes each commitment and lists the owner, task, recipient and deadline. Check the details against the quote.
- `@ai/questions` — **Find Unanswered Questions** quotes questions still open in the supplied text. Use the whole draft if the answers might be elsewhere in it.
- `@ai/notes` — **Organize Rough Notes** turns notes into a Markdown draft with decisions, agreed next steps and open questions. Check that tentative ideas stayed tentative. Press **4** then **Enter** in review to save a separate Inbox draft and keep your notes.

Check the text scope, instruction, provider and model. Press **Enter** to generate. Use the arrows, Page Up, Page Down, Home or End to compare long results. The original and suggestion appear side by side when space permits and stack in narrow windows.

After copying or canceling, **J** skips and **A** archives. Accepting a suggestion leaves filing up to you. Moving to another draft never sends it to the model.

Saved instructions are plain text in local action files. Draft sync does not copy them. On Linux and Mac, exported collections include saved instructions. Check them before sharing. Each AI action stands alone and cannot run as part of a chain.

## Try a transformation without changing the original

Select a few lines, open the picker and type `@text/sort lines`. Press **Ctrl+Enter** (**Cmd+Enter** on Mac) for a preview. Press **2** for **Copy**, then press **Enter**. Paste the sorted lines into another app. The draft stays as it was.

Use **1** to replace the selection or draft, **2** to copy, **3** to append to the same draft or **4** to create an Inbox draft. **Enter** applies your choice. Long previews show an excerpt. The action uses the full result. **Esc** cancels. If the draft changes while the preview is open, preview it again before applying the result.

## Suggestions and history

Type `?` in the picker to see suggestions for the selection or draft. For example, a checklist suggests **Toggle Checklist** and an unsorted list with repeats suggests **Sort and Remove Duplicate Lines**. Suggestions use a short local sample. They leave the usual picker order unchanged and never run automatically.

Type `!` for actions used on this draft, newest first. Use `!failed` or `!done` to filter by outcome. Add a name or group, such as `!failed @text`. The picker shows each installed action once, using its latest matching attempt among the last 25. Enter opens a preview before retrying. A retry starts from the first step with the current text, selection and action definition. Previous external effects may repeat.

**Draft → Action Log…** (`Ctrl+Alt+L` on Linux and Windows, `Cmd+Option+L` on Mac) lists individual attempts, including removed actions. Search by name, filename, date or status in any order. **Clear Log** clears this draft’s history. The log stores the filename, time and outcome without saving draft text, prompts or responses.

## Favorites and shortcuts

In the picker, highlight an action and press **F2** to star or unstar it. Favorites appear first. Type `*` to see only favorites, or combine it with a search such as `* @markdown`.

Press **Ctrl+1** through **Ctrl+9** in the picker to assign a number. Close the picker and press **Ctrl+Alt+the number** to run that action on the current draft. For example, assign **Ctrl+3** to Sort Lines and run it with **Ctrl+Alt+3**. On macOS, use Cmd and Option. To release a number, highlight the action in the picker and press **Ctrl+0**.

Numbers set in an action’s JSON file must be changed there. The picker won’t replace an occupied shortcut. Favorites and picker assignments stay in your library and follow the action’s filename. They aren’t included in exported action collections.

## Built-in actions

**Append to Draft…** and **Prepend to Draft…** copy the selection, or the entire draft when there is no nonblank selection. Search for a destination by title or tag. Pinned drafts come first. The current draft and Trash are excluded. A newline separates the two texts when needed. The source stays open and the destination keeps its version history.

**Quote Draft**, **Make Checklist** and **Make Bullet List** operate on the entire draft. Preview the result first when working with complex Markdown. These transformations work line by line, including inside code blocks. They preserve indentation and line endings. List transformations keep completed checklist items checked. Use Version History to recover the earlier text.

**Toggle Checklist**, **Sort Lines**, **Remove Duplicate Lines** and **Sort and Remove Duplicate Lines** work on the selected text or the whole draft if nothing is selected. Toggle Checklist flips Markdown checkboxes and skips fenced code within the selection. Sorting is case-sensitive. Removing duplicates keeps the first occurrence of each exact line. Blank lines separate independent lists for both operations.

Use `{"type":"transform","filter":"sort_lines"}` as an action step. The filters `sort_lines`, `unique_lines` and `toggle_tasks` also work in templates such as `[[selected_or_draft|unique_lines]]`.

## Install and edit actions

Use **Draft → Text Actions…** to combine simple text filters on any desktop. Scripts and advanced JSON actions require Linux or macOS.

**Draft → Manage Actions…** creates a starter action, opens an existing definition in the default editor or reveals the actions folder. Save the file and reopen the picker to see changes. The folder is `$XDG_CONFIG_HOME/dashtext/actions` (usually `~/.config/dashtext/actions`) on Linux and `~/Library/Application Support/app.dashtext.Dashtext/actions/` on macOS.

**Review actions before installing them.** Actions can send text to websites, write files and run installed scripts with your user permissions. Importing a definition checks the structure and templates. It does not run the action or install scripts.

## Try the examples

On Arch, copy examples from `/usr/share/dashtext/actions/`. From a Linux checkout, use the commands below.

```bash
actions="${XDG_CONFIG_HOME:-$HOME/.config}/dashtext/actions"
mkdir -p "$actions"
cp -n resources/actions/* "$actions/"
# Optional Omarchy launchers
cp -n resources/omarchy/actions/* "$actions/"
```

- **Append to daily note** writes to `~/Documents/Daily/YYYY-MM-DD.md`. Set `DASHTEXT_NOTES_DIR` to choose another folder.
- **Copy to clipboard** uses `wl-copy` from `wl-clipboard`.
- **Log and archive** writes a timestamped entry to `~/Documents/Dashtext/Log.md` and archives the draft on success.
- **Search the web for selection** sends selected text to DuckDuckGo through your default browser.
- **Open copy in editor** and **Read in terminal** open a private Markdown copy under `$XDG_RUNTIME_DIR/dashtext` using Omarchy's launchers. Copies last until the runtime directory is cleared. Edits to a copy stay separate from the original.

## Build a reusable action

Install [Format project checklist](actions/project-checklist.action.json) and [Format and copy checklist](actions/copy-project.action.json) together. Open **Draft → Manage Actions… → Open Actions Folder** to find the installation directory. Copy both files into it. Write a few tasks, one per line, then choose **Writing / Format project checklist**. Enter a project name and change the proposed date if needed. Review the result before confirming.

The **Sharing** action reuses that definition by its filename without the `.action.json` suffix. It also copies the result to the clipboard. This step requires `wl-copy` on Wayland or `pbcopy` on macOS.

```json
{
  "name": "Format and copy checklist",
  "group": "Sharing",
  "steps": [
    { "type": "include", "action": "project-checklist" },
    { "type": "copy", "text": "[[result]]" }
  ]
}
```

- Define required text fields in `prompts`. Each field has a unique `key` containing ASCII letters, digits or underscores, a `label`, and an optional `default` template. Use `[[prompt:project|trim]]` to insert an answer. Answers are literal text. Prompted actions always show a preview before running.
- A `template` step renders its `text` into `[[result]]`. Other steps can reuse it. A later template, script or HTTP response replaces that value. `[[draft]]` continues to refer to the original snapshot.
- Use `markdown_quote`, `markdown_tasks` and `markdown_bullets` as filters. For example, `[[selected_or_draft|markdown_quote]]` quotes a selection or the entire draft.
- An `include` expands all steps in place. The included action’s archive flag applies to the full chain. Identical prompts are asked once. Missing files, symbolic links, cycles and conflicting prompts stop the action before execution. Limits are eight nested includes, 64 steps including references, eight fields and 8 MiB per rendered template.
- Use `{ "type": "append_draft", "text": "[[result]]", "prepend": true }` as the final step to send text to the beginning of a chosen draft. Omit `prepend` to append. Actions targeting a second draft cannot also replace or archive their source.

Dashtext asks for input and the destination before running any steps. A failure stops the chain. A replacement, archive or draft insertion applies only after the chain succeeds and the source draft is still open and unchanged. Earlier external effects such as network requests and clipboard changes may persist. Review the [action reference](#build-a-multi-step-action) before using scripts or HTTP requests.

### Reuse a template on a selection

The built-in **Sort and Remove Duplicate Lines** chains two steps. The first removes repeats. The second sorts the result and replaces just the selected text. With no selection it updates the whole draft.

```json
{
  "name": "Clean up list",
  "steps": [
    { "type": "template", "text": "[[selected_or_draft|unique_lines]]" },
    { "type": "replace_selection", "text": "[[result|sort_lines]]" }
  ]
}
```

You can move the first step into another action and reuse it with `include`. The preview shows the replacement text. Dashtext refuses a whitespace-only selection before starting the chain and rejects a blank replacement.

To copy the cleaned text without changing the draft, use this variation. Paste the result into another app. A clipboard manager may keep a copy.

```json
{
  "name": "Copy cleaned list",
  "steps": [
    { "type": "template", "text": "[[selected_or_draft|unique_lines]]" },
    { "type": "copy", "text": "[[result|sort_lines]]" }
  ]
}
```

## Share a collection

**Draft → Manage Actions… → Export All…** writes a timestamped `.actions.json` file to a folder you choose. **Import Collection…** validates the definitions and asks for confirmation. To share a single group from the terminal, run

```sh
dashtext actions export-collection sharing.actions.json --group Sharing
dashtext actions import-collection sharing.actions.json
```

Group exports include referenced definitions from other groups. Collections can contain up to 128 JSON actions and 4 MiB. They exclude standalone executables and built-ins. Existing files are preserved. Resolve any name conflicts before importing.

Only install collections you trust. Review embedded URLs, file paths, local script names, and shortcuts. Exported definitions include saved instructions and configured secrets such as HTTP headers. Remove those before sharing. Input supplied at run time stays out of the collection.

## Build a multi-step action

Save this as `meeting.action.json` in the actions folder. It copies the title, appends the complete note to a Markdown file and archives it. The optional `shortcut` field assigns `Ctrl+Alt+1` in the drafts window. Slots 1–9 are available. Conflicting assignments disable that shortcut until you resolve them.

```json
{
  "name": "File meeting notes",
  "group": "Work",
  "shortcut": 1,
  "archive": true,
  "steps": [
    { "type": "copy", "text": "[[title]]" },
    { "type": "append", "path": "~/Documents/Meetings.md", "text": "## [[date]]\n\n[[draft]]\n\n" }
  ]
}
```

| Step | Behavior |
| --- | --- |
| `template` | Render text into `[[result]]` for the next steps. |
| `include` | Run another action’s steps here. |
| `append_draft` | Add text to another draft as the last step. Set `prepend` to `true` to insert at the start. |
| `copy` | Copy `text` with `wl-copy` on Wayland or `pbcopy` on macOS. |
| `append` | Append `text` exactly, creating parent folders as needed. Use a fixed absolute or `~/` path. |
| `open_url` | Open the rendered HTTP or HTTPS `url` in the default browser. |
| `script` | Send `text` to the executable named by `script` in the actions folder. Its UTF-8 output becomes `[[result]]`. |
| `http` | GET the rendered `url`, or POST a plain-text `body` if supplied. Requires curl. Only 2xx responses succeed. The UTF-8 response becomes `[[result]]`. Requests time out after 30 seconds and have an 8 MiB response limit. |
| `replace_selection` | Stage `text` in place of the selection, or the whole draft when nothing is selected. |
| `replace` | Stage `text` as the new draft. Use `"text": "[[result]]"` after a script or HTTP step. Empty replacements are refused. |

For an HTTP step, optional `headers` override the default plain-text content type and may include template values. For example, use `"headers": {"Content-Type": "application/json"}` with `"body": "{\"note\":\"[[draft|json_escape]]\"}"`. The URL, headers and body travel to curl through standard input. Exported definitions contain every configured value, so keep secrets out of shared files.

The default `text` for copy, append and script is `[[draft]]`. Other tags include `[[title]]`, `[[first_line]]`, `[[body]]`, `[[selection]]`, `[[tags]]`, `[[uuid]]`, `[[created_at]]`, `[[updated_at]]`, `[[date]]`, `[[date|%Y-%m]]` and `[[time]]`. Chain filters as in `[[selection|trim|url_encode]]`. Other filters include `json_escape`, `html_escape`, `uppercase`, `lowercase` and `truncate:80`.

If several steps replace the draft, only the last replacement applies. Use Version History to recover previous text.

Standalone executable scripts with a shebang still receive the entire draft on standard input. Dashtext discards their output and reports the exit status. Hidden files and symlinks are skipped.

## Manage action files from the terminal

Use the filename without `.action.json` for edit and export. New files and imports never overwrite existing files. Share any referenced scripts separately.

```bash
dashtext actions new meeting
dashtext actions edit meeting
dashtext actions list
dashtext actions check ./log.action.json
dashtext actions import ./log.action.json
dashtext actions export meeting ./meeting.action.json
```
