# AGENTS.md

This file provides guidance to AI coding assistants when working with code in this repository.

## Project Overview

Dashtext is an open-source quick-capture window and Markdown inbox inspired by [Drafts](https://getdrafts.com/). Its editing workflow includes optional AI assistance. It is a native Rust desktop app built with GPUI and GPUI Component (the `gpui-kit` crate from Longbridge). Linux is the primary target; macOS and Windows should keep compiling.

## Scope review

Use the [project boundaries](README.md#project-scope) when proposing, implementing or reviewing a change. Name the capture, editing, retrieval or action workflow it improves. Use Drafts as a reference for familiar capture workflows. Prioritize everyday Markdown editing and responsiveness. Keep Quick Capture lightweight. Measure changes to typing, scrolling, preview and autosave on short notes and large drafts. Treat inline review controls, additional code grammars and language servers as research only unless explicitly requested. Keep full code-editor tooling out of scope. For action workflows, prioritize AI-assisted text processing over expanding the visual action editor. Explain the concrete benefit for local data ownership, keyboard use or desktop integration. Defer speculative features.

Prefer an existing command, action or public integration API. Keep system tag UI and inference in Heddly, shared transport and peer checks in tailnet-sync, and desktop wiring in the optional integration. Change shared behavior in its owning repository and update the tested dependency here. Add a new abstraction only for a demonstrated need.

Use a maintained SDK or an installed CLI for model requests. Keep provider selection on the device and out of saved actions. Keep provider routing, authentication and inference outside Dashtext. For AI editing, show the input scope and destination before sending anything. Send only the requested text and instruction on an explicit command. Treat replies as text, let users review them and require a choice before changing a draft. Keep capture and editing usable offline without a model.

## Interaction conventions

Follow [Drafts](https://docs.getdrafts.com/) for familiar capture terminology and workflows. Follow each host desktop for interaction conventions. **On Omarchy, Omarchy conventions take precedence.** Check existing bindings with `omarchy menu keybindings --print` before choosing an Omarchy shortcut. Preserve user bindings and keep Omarchy wiring in the optional integration.

Keep the same key and modifier pattern for each in-app command across platforms. Use GPUI’s `secondary` modifier for Ctrl on Linux and Windows and Command on Mac. Label Alt as Option on Mac. Document exceptions only for specific platform conventions.

For example, keep `Ctrl+Shift+P` for the action picker on Linux, matching the [Drafts command palette](https://docs.getdrafts.com/docs/drafts/command-palette) with the platform modifier. Keep `Super+D` for [quick capture](https://docs.getdrafts.com/docs/extensions/capture-window) on Omarchy because `Super+Shift+2` moves a window to workspace 2.

## Tagging

Favor reusing and composing existing tags over creating new ones. Let people combine several tags from the keyboard. Use the shared Heddly picker for system tags when available. Respect the draft suggestions setting and send an excerpt only when the user opens system tagging. Heddly controls its provider and any separate consent to send excerpts to a server. Never apply a recommendation without confirmation.

## Desktop acceptance

Apply the [shared desktop criteria](README.md#desktop-acceptance-criteria) and the relevant [Omarchy and standalone Linux](README.md#omarchy-acceptance-criteria), [macOS](README.md#macos-acceptance-criteria) and [Windows](README.md#windows-acceptance-criteria) criteria when designing, implementing and reviewing desktop changes. Keep one Rust and GPUI app. Report native checks and unverified behavior per affected OS.

Keep existing Dashtext installations on the latest validated build without a separate preview track. Back up each library first, preserve local settings and report any skipped devices. Use disposable libraries for network tests and set `DASHTEXT_SYNC_OFF=1` in unrelated desktop tests.

## Agent workflows

See the [agent guide](resources/agents.md) for local access and the [bundled skill](skills/dashtext/SKILL.md) for command examples. The skill is embedded at build time. When changing the CLI, check both guides and run `just test-agent /path/to/freshly-built/dashtext`. The test creates its own library and skill directory. Keep real draft contents out of tests and logs.

## Development Commands

```bash
just            # list recipes
just build      # cargo build
just test       # cargo test --workspace
just clippy     # clippy with -D warnings (pedantic + restriction lints from Cargo.toml)
just fmt        # rustfmt on the pinned nightly (tools/rustfmt)
just hawk       # cargo-hawk production-panic checks (tools/hawk)
devenv test     # everything CI checks
```

Run `just fmt`, `just clippy` and `just test` before considering work done. After changing dependencies, run `just licenses` and commit the result.

The toolchains and tools come from devenv (`devenv.nix`); direnv loads them on `cd`. If `cargo fmt` or `cargo hawk` isn't found, your shell skipped direnv: prefix the command with `devenv shell --`.

## ⚠️ Never Start the App in the Foreground

`cargo run` / `dashtext` start a GUI event loop that blocks the terminal. Do not run them directly. To try the app, either tell the user the command to run, or (in an Amp orb with the Desktop running) start it as a supervised service, for example:

```bash
amp orb service start dashtext --command "env XDG_DATA_HOME=/tmp/dashtext-test target/debug/dashtext"
```

Use a throwaway `XDG_DATA_HOME` so tests never touch real drafts. `grim` takes Wayland screenshots and `wtype` sends key presses.

## Architecture

```text
crates/
├── dashtext-core/   # Domain model + SQLite storage. No UI dependencies.
│   ├── draft.rs     #   Draft, DraftId (UUIDv7), Folder, Timestamp, title/preview/stats
│   ├── query.rs     #   Scope (Inbox/Flagged/Archive/All/Trash), Sort, SearchQuery
│   ├── workspace.rs #   Workspace: a saved view (scope, sort; filters later)
│   └── store.rs     #   Store: rusqlite, WAL, `user_version` migrations
└── dashtext/        # The desktop app (binary).
    ├── main.rs      #   Bootstrap: CLI, single instance, trash purge, GPUI app
    ├── cli.rs       #   clap commands and headless dispatch
    ├── cli/          # Search, guarded edits, local tags and skill installation
    ├── instance.rs  #   Single-instance Unix socket or Windows named pipe (`dashtext capture` → running app)
    ├── paths.rs     #   XDG locations via `directories`
    ├── library.rs   #   Library entity: the only writer; emits LibraryEvent::{Saved, Deleted, Reloaded}
    ├── app.rs       #   Window management (one drafts window, one capture window)
    ├── commands.rs  #   GPUI actions and default key bindings
    ├── menus.rs     #   App menus (native on macOS, AppMenuBar in the title bar elsewhere)
    ├── drafts.rs    #   Drafts window: sidebar, list pane, toolbar, status bar
    ├── drafts/      #   DraftList (ListDelegate) and DraftEditor (autosaving Textarea)
    └── capture.rs   #   Quick capture window
```

Key decisions:

- **Storage**: SQLite in `$XDG_DATA_HOME/dashtext/library.db`. Content is the source of truth; titles and previews are derived. Schema changes are appended to `MIGRATIONS` in `store.rs`; never edit a released migration. Evolvable view settings (workspaces) are JSON so they can grow without migrations.
- **Single writer in the UI**: every mutation goes through `Library`, which emits a `LibraryEvent` naming what changed: `Saved(draft)` and `Deleted(id)` let the drafts window patch one list row (this runs on every autosave, so it must not re-read the library), and `Reloaded` means re-read the scope. Library events are delivered after the current update, so code that moves or flags a draft and then acts on it in the same update must hand the new state to the editor itself (see `move_on_if_gone`). External writers (`dashtext new`) send `Request::Reload` over the instance socket.
- **Commands are actions**: buttons, menus and key bindings dispatch the same actions from `commands.rs`, handled by the view that owns them.
- **Core boundary**: keep draft data and storage rules in `dashtext-core`. Keep GPUI, desktop commands and integration adapters in `dashtext`.

## GPUI and GPUI Component

Applications depend only on `gpui-kit` (pinned exactly; it pins the matching GPUI). GPUI is `use gpui_kit::*`; components are under `gpui_kit::component`, icons under `gpui_kit::assets`. Use official GPUI through the `gpui-pre` feature. GPUI Fast is an alternative in the same crate. In a December 2026 comparison it was no faster here.

GPUI needs Rust 1.100 or later. Hawk runs only on the version in `tools/hawk/rust-toolchain.toml`, so update both together. Linux packages build through `tools/build-primary-seat`, which patches the pinned `gpui_platform_linux`. After upgrading `gpui-kit`, update its version there, recheck the patch and run `just test-seats`.

Windows open asynchronously. Code that needs a new window must run once it has opened (see `open_drafts_then` in `app.rs`). Open dialogs with `show_dialog` or `show_alert` from `dialogs.rs`, so Enter confirms instead of pressing the first button.

Call `cx.notify()` when something `render` reads changes. Notify only on real changes, never from prepaint or paint.

The upstream skill docs are the reference: <https://gpui-kit.com/docs/coding-guides.md> and <https://gpui-kit.com/docs/design-guides.md> (append `.md` to any page on gpui-kit.com; component pages are at `https://gpui-kit.com/component/{name}.md`). In particular:

- Never invent an API — check the source of the pinned version in `~/.cargo/registry/src/*/gpui-component-1.1.0` and `gpui-base-1.1.0`.
- Colors come from `cx.theme()`; spacing and sizes use rem helpers (`p_4()`, `text_sm()`), not raw `px()` or hex.
- Repeated elements need stable domain ids (`ElementId::Uuid(draft.id().as_uuid())`), never list indexes.
- Keep `render` side-effect free; mutate in named methods and `cx.notify()` once.
- Bind keys before calling `cx.set_menus`.
- Extra Lucide icons must be added to `icon_assets!` in `assets.rs`, or they render blank.

## Issue Tracking with bd (beads)

**IMPORTANT**: This project uses **bd (beads)** for ALL issue tracking. Do NOT use markdown TODOs, task lists, or other tracking methods.

### Why bd?

- Dependency-aware: Track blockers and relationships between issues
- Git-friendly: Auto-syncs to JSONL for version control
- Agent-optimized: JSON output, ready work detection, discovered-from links
- Prevents duplicate tracking systems and confusion

### Quick Start

**Check for ready work:**
```bash
bd ready --json
```

**Create new issues:**
```bash
bd create "Issue title" -t bug|feature|task -p 0-4 --json
bd create "Issue title" -p 1 --deps discovered-from:bd-123 --json
bd create "Subtask" --parent <epic-id> --json  # Hierarchical subtask (gets ID like epic-id.1)
```

**Claim and update:**
```bash
bd update bd-42 --status in_progress --json
bd update bd-42 --priority 1 --json
```

**Complete work:**
```bash
bd close bd-42 --reason "Completed" --json
```

### Issue Types

- `bug` - Something broken
- `feature` - New functionality
- `task` - Work item (tests, docs, refactoring)
- `epic` - Large feature with subtasks
- `chore` - Maintenance (dependencies, tooling)

### Priorities

- `0` - Critical (security, data loss, broken builds)
- `1` - High (major features, important bugs)
- `2` - Medium (default, nice-to-have)
- `3` - Low (polish, optimization)
- `4` - Backlog (future ideas)

### Workflow for AI Agents

1. **Check ready work**: `bd ready` shows unblocked issues
2. **Claim your task**: `bd update <id> --status in_progress`
3. **Work on it**: Implement, test, document
4. **Discover new work?** Create linked issue:
   - `bd create "Found bug" -p 1 --deps discovered-from:<parent-id>`
5. **Complete**: `bd close <id> --reason "Done"`
6. **Commit together**: Always commit the `.beads/issues.jsonl` file together with the code changes so issue state stays in sync with code state

### Auto-Sync

bd automatically syncs with git:
- Exports to `.beads/issues.jsonl` after changes (5s debounce)
- Imports from JSONL when newer (e.g., after `git pull`)
- No manual export/import needed!

### GitHub Copilot Integration

If using GitHub Copilot, also create `.github/copilot-instructions.md` for automatic instruction loading.
Run `bd onboard` to get the content, or see step 2 of the onboard instructions.

### Managing AI-Generated Planning Documents

AI assistants often create planning and design documents during development:
- PLAN.md, IMPLEMENTATION.md, ARCHITECTURE.md
- DESIGN.md, CODEBASE_SUMMARY.md, INTEGRATION_PLAN.md
- TESTING_GUIDE.md, TECHNICAL_DESIGN.md, and similar files

**Best Practice: Use a dedicated directory for these ephemeral files**

**Recommended approach:**
- Create a `history/` directory in the project root
- Store ALL AI-generated planning/design docs in `history/`
- Keep the repository root clean and focused on permanent project files
- Only access `history/` when explicitly asked to review past planning

**Example .gitignore entry (optional):**
```
# AI planning documents (ephemeral)
history/
```

**Benefits:**
- ✅ Clean repository root
- ✅ Clear separation between ephemeral and permanent documentation
- ✅ Easy to exclude from version control if desired
- ✅ Preserves planning history for archeological research
- ✅ Reduces noise when browsing the project

### CLI Help

Run `bd <command> --help` to see all available flags for any command.
For example: `bd create --help` shows `--parent`, `--deps`, `--assignee`, etc.

### Important Rules

- ✅ Use bd for ALL task tracking
- ✅ Always use `--json` flag for programmatic use
- ✅ Link discovered work with `discovered-from` dependencies
- ✅ Check `bd ready` before asking "what should I work on?"
- ✅ Store AI planning docs in `history/` directory
- ✅ Run `bd <cmd> --help` to discover available flags
- ❌ Do NOT create markdown TODO lists
- ❌ Do NOT use external issue trackers
- ❌ Do NOT duplicate tracking systems
- ❌ Do NOT clutter repo root with planning documents
