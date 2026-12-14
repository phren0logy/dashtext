"""Per-user integration for Omarchy's Lua desktop. No third-party modules."""
import argparse
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

BIN = os.environ.get("DASHTEXT_BIN", "dashtext")
ASSETS = Path(__file__).resolve().parent
# Omarchy's bootstrap and theme renderer use these locations directly.
HOME = Path.home()
CONFIG = HOME / ".config"
MAIN = CONFIG / "hypr/hyprland.lua"
MODULE = MAIN.with_name("dashtext.lua")
THEME = CONFIG / "omarchy/themed/dashtext.json.tpl"
ICON = "app.dashtext.Dashtext.svg"
ICON_TEMPLATES = {name: CONFIG / "omarchy/icons" / name / (ICON + ".tpl")
                  for name in ("papercraft", "arcade")}
ICON_ROOT = Path(os.environ.get("XDG_DATA_HOME") or HOME / ".local/share") / "icons"
ICON_LINK = ICON_ROOT / "hicolor/scalable/apps" / ICON
STOCK_ICON = "2aed8ab6347e8d196bc8bf14b32b33caf5c9d8568a4420a6c29ebdcb228f67cf"
PALETTE = HOME / ".local/state/omarchy/current/theme/dashtext.json"
STATE = HOME / ".local/state/dashtext/omarchy.json"
BAR = Path(os.environ.get("XDG_CONFIG_HOME") or CONFIG) / "waybar"
LOAD = '\nrequire("hypr.dashtext") -- Managed by Dashtext\n'
LUA = (ASSETS / MODULE.name).read_text()
BINDINGS = dict(re.findall(r'^[ \t]*(?:shortcut|bind)\("([^"]+)", "([^"]+)"', LUA, re.M))
SCRATCHPAD = "SUPER + SHIFT + W"
DEFAULTS = {
    "capture": "SUPER + D", "inbox": "SUPER + ALT + D", "scratchpad": SCRATCHPAD,
    "search": "SUPER + ALT + SHIFT + D", "clipboard": "SUPER + SHIFT + V",
    "selection": "SUPER + ALT + SHIFT + V",
}
MODIFIERS = {"SUPER": 64, "ALT": 8, "CTRL": 4, "SHIFT": 1}
WAYBAR = {
    "exec": "dashtext omarchy waybar", "return-type": "json", "interval": 30,
    "on-click": "dashtext inbox", "on-click-right": "dashtext capture",
    "on-click-middle": "dashtext omarchy search",
}
BAR_MODULE = '\n  "custom/dashtext": ' + json.dumps(WAYBAR) + ',\n'
BAR_ITEM = '"custom/dashtext", '


def run(*args):
    return subprocess.run(args, text=True, capture_output=True, check=True, timeout=30).stdout


def chord(value):
    if not isinstance(value, str):
        raise ValueError("Shortcuts must be strings")
    if not value.strip():
        return ""
    *mods, key = [part.strip().upper() for part in value.split("+")]
    if (not mods or len(set(mods)) != len(mods) or not set(mods) <= MODIFIERS.keys()
            or not re.fullmatch(r"[A-Z0-9]|F(?:[1-9]|1[0-9]|2[0-4])|SPACE|RETURN", key)):
        raise ValueError("Use modifiers and a letter, digit, F1–F24, Space or Return, e.g. SUPER + D")
    return " + ".join([mod for mod in MODIFIERS if mod in mods] + [key])


def bindings(state):
    keys = DEFAULTS | state.get("shortcuts", {})
    if not state.get("scratchpad"):
        keys["scratchpad"] = ""
    return {name: chord(keys[name]) for name in DEFAULTS}


def conflicts(keys, previous, installing=False):
    # The menu resolves layout-dependent keycodes. Raw bindings also cover
    # commands hidden from the menu, including ones without descriptions.
    menu = run("omarchy", "menu", "keybindings", "--print")
    raw = json.loads(run("hyprctl", "-j", "binds"))
    if not isinstance(raw, list) or not raw:
        raise ValueError("Cannot check active Hyprland bindings")
    taken = {}
    for name, combo in keys.items():
        if not combo:
            continue
        *mods, key = combo.split(" + ")
        mask = sum(MODIFIERS[mod] for mod in mods)
        names = [b.get("description") or "unnamed shortcut" for b in raw
                 if b["modmask"] == mask and b["key"].upper() == key]
        for line in menu.splitlines():
            parts, arrow, label = line.partition("→")
            if arrow and {k.upper() for k in parts.replace("+", " ").split()} == {*mods, key}:
                names.append(label.strip())
        if installing and name == "scratchpad" and combo == SCRATCHPAD and set(names) == {"Omawrite"}:
            print(f"Replacing {combo} (Omawrite) with Dashtext scratchpad")
            continue
        # The scratchpad can mask stock Omawrite. Reloading without that
        # override restores the underlying key, so check it before reuse.
        if combo == SCRATCHPAD and name != "scratchpad" and previous.get(combo) == BINDINGS[SCRATCHPAD]:
            taken[combo] = "Scratchpad (disable it before reassigning this key)"
            continue
        for label in names:
            if previous.get(combo) != label:
                taken[combo] = label
                break
    return taken


def owned_bindings(state):
    if not state or not MODULE.is_file() or state.get("module") != digest(read(MODULE)):
        return {}
    return {key: BINDINGS[DEFAULTS[action]] for action, key in bindings(state).items()
            if key and key not in state.get("skipped", [])}


def configure_keys(state, scratchpad, animation, edits):
    previous = owned_bindings(state)
    if scratchpad is not None:
        state["scratchpad"] = scratchpad
    if animation is not None:
        state["scratchpad_animation"] = animation
    if edits is not None:
        if not isinstance(edits, dict) or not edits.keys() <= DEFAULTS.keys():
            raise ValueError("Expected a map of Dashtext shortcut names")
        values = state.setdefault("shortcuts", {})
        for action, value in edits.items():
            value = chord(value)
            if action == "scratchpad":
                state["scratchpad"] = bool(value)
                value = value or SCRATCHPAD
            values[action] = value

    keys = bindings(state)
    enabled = [value for value in keys.values() if value]
    if len(enabled) != len(set(enabled)):
        raise ValueError("Choose a different shortcut for each action")
    taken = conflicts(keys, previous, installing=True)
    if edits is not None:
        for name in edits:
            if keys[name] in taken:
                raise ValueError(f"{keys[name]} is in use by {taken[keys[name]]}")
    state["skipped"] = list(taken)
    for combo, owner in taken.items():
        print(f"Skipping {combo} (in use by {owner})")
    # Replace in one pass so users can swap two shortcuts without a collision.
    remap = {DEFAULTS[name]: combo for name, combo in keys.items()}
    lua = re.sub(r'^(\s*(?:shortcut|bind)\(")([^"]+)(")',
                 lambda m: m[1] + remap[m[2]] + m[3], LUA, flags=re.M)
    disabled = ", ".join(f'["{combo}"] = true' for combo in taken)
    lua = lua.replace("local skipped = {}", "local skipped = {" + disabled + "}")
    if keys["scratchpad"]:
        lua = lua.replace("local use_scratchpad = false", "local use_scratchpad = true")
    if state.get("floating_scratchpad"):
        lua = lua.replace("local floating_scratchpad = false", "local floating_scratchpad = true")
    if state.get("scratchpad_animation"):
        lua = lua.replace("local animate_scratchpad = false", "local animate_scratchpad = true")
    return lua


def shortcuts(args):
    state = json.loads(read(STATE) or "{}")
    if args.set is None:
        if args.installed and (not state or not MODULE.is_file()):
            print("{}")
            return
        keys = bindings(state)
        print(json.dumps({name: "" if key in state.get("skipped", []) else key
                          for name, key in keys.items()}))
        return
    if not state:
        raise ValueError("Run dashtext omarchy setup before changing shortcuts")
    edits = json.loads(args.set)
    if not isinstance(edits, dict):
        raise ValueError("Expected a shortcut map")
    setup(False, args.dry_run, False, None, edits=edits)


def picker(walker):
    rows = []
    for draft in json.loads(run(BIN, "list", "--json")):
        if draft["folder"] == "trash":
            continue
        title = draft["title"] or "Untitled"
        tags = " ".join("#" + tag for tag in draft["tags"])
        # Menu labels are data, never commands or tab-delimited metadata.
        label = " ".join(f"{title[:150]}  {tags[:80]}".split())
        label = "".join(ch for ch in label if ch.isprintable())
        rows.append((f"{len(rows) + 1}. {label}", draft["id"]))
    if not rows:
        print("No drafts to open.")
        return

    # omarchy-menu-select serializes options into one argv value. Page large
    # libraries so even multi-byte titles stay below Linux's argument limit.
    use_walker = walker or not shutil.which("omarchy-menu-select")
    command = ["walker", "--dmenu"] if use_walker else ["omarchy", "menu", "select", "Dashtext"]
    size = len(rows) if use_walker else 100
    start = 0
    while True:
        choices = dict(rows[start:start + size])
        if start:
            choices["← Previous drafts"] = -1
        if start + size < len(rows):
            choices["More drafts →"] = 1
        result = subprocess.run(command, text=True, input="\n".join(choices) + "\n", stdout=subprocess.PIPE)
        if result.returncode == 1 or (not result.stdout.strip() and not result.returncode):
            return
        result.check_returncode()
        selection = choices.get(result.stdout.rstrip("\r\n"))
        if isinstance(selection, int):
            start += size * selection
        elif selection:
            os.execlp(BIN, BIN, "open", selection)
        else:
            raise ValueError("Choose a draft from the list")


def waybar():
    count = int(run(BIN, "list", "--inbox-count"))
    print(json.dumps({"text": f"Inbox {count}", "class": "pending" if count else "empty",
                      "tooltip": "Open Inbox · Right click to capture · Middle click to search"}))


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def read(path):
    if path.is_symlink():
        raise ValueError(f"Refusing to replace a symlink at {path}")
    return path.read_bytes().decode() if path.exists() else None


def write(path, text):
    if text is None:
        path.unlink()
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        temp = Path(out.name)
        try:
            out.write(text.encode())
            out.flush()
            if path.exists():
                temp.chmod(stat.S_IMODE(path.stat().st_mode))
            temp.replace(path)
        finally:
            temp.unlink(missing_ok=True)


def bar_configuration(text, remove, state):
    # Keep JSONC comments, order and whitespace verbatim. Only patch a
    # single top-level bar with a literal modules-right array.
    if remove:
        item = BAR_ITEM if state["bar_nonempty"] else '"custom/dashtext"'
        plain = text.replace(BAR_MODULE, "")
        if text.count(BAR_MODULE) != 1 or plain.count(item) != 1:
            raise ValueError("Waybar integration changed. Restore the managed entries before removing.")
        if not state["bar_nonempty"] and not re.search(r'\[\s*"custom/dashtext"\s*\]', plain):
            raise ValueError("Waybar module list changed. Restore the managed entry before removing.")
        return plain.replace(item, "")

    def mask(match):
        return match[0] if match[0].startswith('"') else " " * len(match[0])

    clean = re.sub(r'"(?:[^"\\]|\\.)*"|//[^\n]*|/\*.*?\*/', mask, text, flags=re.S)
    bar = json.loads(re.sub(r',\s*([}\]])', r'\1', clean))
    arrays = list(re.finditer(r'"modules-right"\s*:\s*\[', clean))
    if not isinstance(bar, dict) or not isinstance(bar.get("modules-right"), list) or len(arrays) != 1:
        raise ValueError("Expected one Waybar object with a modules-right array")
    if '"custom/dashtext"' in clean:
        raise ValueError("A Dashtext Waybar entry already exists")
    at = arrays[0].end()
    top = clean.index("{") + 1
    state["bar_nonempty"] = bool(bar["modules-right"])
    item = BAR_ITEM if state["bar_nonempty"] else '"custom/dashtext"'
    return text[:top] + BAR_MODULE + text[top:at] + item + text[at:]


def plan_icons(plan, state, remove):
    for name, path in ICON_TEMPLATES.items():
        key = f"icon.{name}"
        static = path.with_suffix("")
        if key not in state and (remove or path.exists() or path.is_symlink()
                                 or static.exists() or static.is_symlink()):
            continue
        current = read(path)
        if current is not None and state.get(key) != digest(current):
            raise ValueError(f"Keeping edited icon template at {path}. Move it aside before retrying.")
        if remove:
            plan(path, current, None)
        else:
            content = (ASSETS / f"dashtext-{name}.svg.tpl").read_text()
            state[key] = digest(content)
            plan(path, current, content)

    # Older per-user installs put the stock SVG where Omarchy creates its
    # own symlink. Keep it in the unthemed XDG fallback location instead,
    # including after removal, for the Original set and other desktops.
    if remove or ICON_LINK.is_symlink() or not ICON_LINK.is_file():
        return
    stock = ICON_LINK.read_bytes()
    if hashlib.sha256(stock).hexdigest() != STOCK_ICON:
        return
    fallback = ICON_ROOT / ICON
    if fallback.is_symlink() or (fallback.exists() and
                                 (not fallback.is_file() or fallback.read_bytes() != stock)):
        return
    if not fallback.exists():
        plan(fallback, None, stock.decode())
    plan(ICON_LINK, stock.decode(), None)


def setup(remove, dry_run, with_bar, scratchpad, animation=None, edits=None, floating=None):
    old_state = read(STATE)
    state = json.loads(old_state or "{}")
    if remove and not old_state:
        print("No managed integration to remove.")
        return
    changes = {}

    def plan(path, old, new):
        if old != new:
            changes[path] = (old, new)

    main = read(MAIN)
    if main is None:
        raise ValueError(f"Missing Omarchy Lua configuration at {MAIN}")
    if old_state and main.count(LOAD) != 1:
        raise ValueError("Dashtext require line changed. Restore it before retrying.")
    if remove:
        plan(MAIN, main, main.replace(LOAD, ""))
    else:
        if floating is not None:
            state["floating_scratchpad"] = floating
        lua = configure_keys(state, scratchpad, animation, edits)
        if not old_state and re.search(r"""require\s*\(?\s*["']hypr\.dashtext["']""", main):
            raise ValueError("Dashtext is already loaded manually. Keep that setup or remove its require line first.")

    for key, path in (("module", MODULE), ("theme", THEME)):
        current = read(path)
        if current is not None and state.get(key) != digest(current):
            raise ValueError(f"Keeping existing or edited file at {path}. Move it aside before retrying.")
        if remove:
            plan(path, current, None)
        else:
            content = lua if path == MODULE else (ASSETS / THEME.name).read_text()
            state[key] = digest(content)
            plan(path, current, content)

    plan_icons(plan, state, remove)
    if (remove and state.get("bar")) or (with_bar and not state.get("bar")):
        choices = [BAR / "config", BAR / "config.jsonc"]
        bar = next((p for p in choices if p.exists() and (not remove or str(p) == state["bar"])), None)
        if not bar:
            raise ValueError(f"Cannot locate existing Waybar configuration in {BAR}")
        original = read(bar)
        plan(bar, original, bar_configuration(original, remove, state))
        state["bar"] = str(bar)
    if not remove and LOAD not in main:
        plan(MAIN, main, main + LOAD)
    plan(STATE, old_state, None if remove else json.dumps(state, indent=2) + "\n")
    if not changes:
        print("Already up to date.")
        return
    for path, (_, new) in changes.items():
        print("Remove" if new is None else "Update", path)
    if not dry_run:
        apply(changes)


def apply(changes):
    applied = []
    try:
        for path, (old, new) in changes.items():
            if read(path) != old:
                raise ValueError(f"{path} changed during setup")
            if old is not None and (path in (MAIN, MENU) or path.parent == BAR):
                backup = path.with_name(path.name + ".dashtext-" + digest(old)[:12] + ".bak")
                if not backup.exists():
                    write(backup, old)
            write(path, new)
            applied.append(path)
        if MAIN in changes or MODULE in changes:
            run("hyprctl", "reload")
            errors = run("hyprctl", "configerrors").strip()
            if errors:
                raise ValueError(f"Hyprland configuration error: {errors}")
        if THEME in changes or ICON_LINK in changes or any(p in changes for p in ICON_TEMPLATES.values()):
            run("omarchy", "theme", "refresh")
    except Exception:
        for path in reversed(applied):
            old, new = changes[path]
            # A partial refresh may already have claimed the hicolor path.
            # Keep the fallback in that case rather than losing the stock icon.
            if path in (ICON_LINK, ICON_ROOT / ICON) and ICON_LINK.is_symlink():
                continue
            if read(path) == new:
                write(path, old)
        if MAIN in applied or MODULE in applied:
            run("hyprctl", "reload")
        raise
    if any(path.parent == BAR for path in changes):
        print("Reload Waybar to apply the change.")


def doctor():
    healthy = True
    state = {}
    for name in ("dashtext", "omarchy", "hyprctl", "wl-paste", "notify-send", "walker", "waybar"):
        found = shutil.which(name)
        required = name in ("dashtext", "omarchy", "hyprctl")
        if required and not found:
            healthy = False
        print(f"{name}: {found or ('missing' if required else 'optional, unavailable')}")
    for path in (MAIN, MODULE, THEME, PALETTE):
        print(f"{path}: {'present' if path.is_file() else 'absent'}")
    if STATE.is_file():
        state = json.loads(read(STATE))
        for key, path in (("module", MODULE), ("theme", THEME)):
            if digest(read(path) or "") != state.get(key):
                print(f"Managed file missing or modified: {path}")
                healthy = False
        if LOAD not in (read(MAIN) or ""):
            print("Missing Dashtext require line")
            healthy = False
        if not PALETTE.is_file():
            print("No generated palette. Run omarchy theme refresh.")
            healthy = False
    if shutil.which("hyprctl") and shutil.which("omarchy"):
        errors = run("hyprctl", "configerrors").strip()
        if errors:
            print(errors)
            healthy = False
        for combo, label in conflicts(bindings(state), owned_bindings(state)).items():
            print(f"Shortcut conflict: {combo} ({label})")
            healthy = False
    return 0 if healthy else 1


def widget(action):
    """Keep the optional shell plugin independent of Hyprland and Waybar."""
    name = "phren0logy.dashtext"
    source = ASSETS / name
    folder = CONFIG / "omarchy/plugins" / name
    record = STATE.with_name("widget.json")
    original = read(record)
    previous = json.loads(original) if original else {}
    if folder.is_symlink() or (folder.exists() and not previous):
        raise ValueError(f"Keeping unmanaged plugin at {folder}")
    existing = {}
    if folder.exists():
        for file in folder.rglob("*"):
            if file.is_symlink() or not (file.is_dir() or file.is_file()):
                raise ValueError(f"Keeping unexpected file at {file}")
            if file.is_file():
                existing[str(file.relative_to(folder))] = read(file)
        if {key: digest(value) for key, value in existing.items()} != previous:
            raise ValueError(f"Keeping local edits at {folder}")
    if action == "remove":
        if not original:
            return
        if folder.exists():
            run("omarchy", "plugin", "disable", name)
            shutil.rmtree(folder)
        record.unlink()
        return
    run("omarchy", "plugin", "validate", str(source))
    files = {str(p.relative_to(source)): read(p) for p in source.rglob("*") if p.is_file()}
    if not files or "manifest.json" not in files:
        raise ValueError("Missing Dashtext plugin files")
    folder.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder.parent.parent) as temp:
        new = Path(temp) / "new"
        old = Path(temp) / "old"
        shutil.copytree(source, new)
        if folder.exists():
            folder.rename(old)
        try:
            new.rename(folder)
            write(record, json.dumps({key: digest(v) for key, v in files.items()}) + "\n")
            run("omarchy-shell", "shell", "rescanPlugins")
            run("omarchy", "plugin", "enable", name)
        except (OSError, subprocess.SubprocessError):
            if folder.exists():
                folder.rename(new)
            if old.exists():
                old.rename(folder)
            if original is not None or record.exists():
                write(record, original)
            raise
    print("Dashtext widget enabled")


MENU = CONFIG / "omarchy/extensions/omarchy-menu.jsonc"
MENU_ROWS = {
    "dashtext": {"icon": "󱉴", "label": "Dashtext"},
    "dashtext.capture": {"label": "Quick Capture", "action": "dashtext capture"},
    "dashtext.scratchpad": {"label": "Scratchpad", "action": "dashtext scratchpad"},
    "dashtext.inbox": {"label": "Inbox", "action": "dashtext inbox"},
    "dashtext.daily": {"label": "Today’s Note", "action": "dashtext daily"},
    "dashtext.search": {"label": "Search drafts", "action": "dashtext omarchy search"},
    "dashtext.review-selection": {"label": "Edit selection with AI…", "action": "dashtext capture --ai --primary"},
    "dashtext.review-clipboard": {"label": "Edit clipboard with AI…", "action": "dashtext capture --ai --clipboard"},
    "dashtext.clipboard": {"label": "Save clipboard to Inbox", "action": "dashtext clipboard"},
    "dashtext.selection": {"label": "Save selection to Inbox", "action": "dashtext clipboard --primary"},
}


def menu_entries(text):
    # Keep offsets so adding or removing a section never reformats the user's JSONC.
    def mask(match):
        return match[0] if match[0].startswith('"') else " " * len(match[0])

    clean = re.sub(r'"(?:[^"\\]|\\.)*"|//[^\n]*|/\*.*?\*/', mask, text, flags=re.S)
    data = json.loads(re.sub(r'"(?:[^"\\]|\\.)*"|,(?=\s*[}\]])', mask, clean))
    if not isinstance(data, dict):
        raise ValueError("The Omarchy menu must contain a JSONC object")
    if isinstance(data.get("items"), dict):
        items = list(re.finditer(r'"items"\s*:\s*\{', clean))
        if len(items) != 1:
            raise ValueError("Cannot identify the menu items object")
        return data["items"], items[0].end()
    return data, clean.index("{") + 1


def menu(action):
    record = STATE.with_name("menu.json")
    previous = read(record)
    current = read(MENU)
    text = "{}\n" if current is None else current
    state = json.loads(previous or "{}")
    if previous:
        block = state["block"]
        if text.count(block) != 1:
            raise ValueError(f"Keeping local changes to Dashtext's menu at {MENU}")
        text = text.replace(block, "", 1)
    elif action == "remove":
        return
    entries, insertion = menu_entries(text)
    if action == "install":
        if any(key == "dashtext" or key.startswith("dashtext.") for key in entries):
            raise ValueError("Keeping an existing Dashtext menu")
        lines = [f'  "{key}": {json.dumps(row, ensure_ascii=False)}' for key, row in MENU_ROWS.items()]
        block = "\n  // Managed by Dashtext\n" + ",\n".join(lines) + ",\n"
        text = text[:insertion] + block + text[insertion:]
        menu_entries(text)
        updated = json.dumps({"block": block, "created": state.get("created", current is None)})
    else:
        updated = None
        if state["created"] and text == "{}\n":
            text = None
    if text != current or previous != updated:
        apply({MENU: (current, text), record: (previous, updated)})
    print("Dashtext menu installed" if updated else "Dashtext menu removed")


def history(token):
    # Follow the stock clipboard history format. Never read image files or
    # shell out with clipboard previews, payloads or their hashes as arguments.
    path = HOME / ".local/state/omarchy/clipboard-history.json"
    if not path.exists() and token is None:
        print("[]")
        return
    if not stat.S_ISREG(path.lstat().st_mode):
        raise ValueError("Expected a regular clipboard history file")
    with path.open("rb") as stream:
        info = os.fstat(stream.fileno())
        limit = 16 * 1024 * 1024
        raw = stream.read(limit + 1)
    if len(raw) > limit:
        raise ValueError("Clipboard history is too large")
    items = json.loads(raw)
    if not isinstance(items, list):
        raise ValueError("Unsupported clipboard history")
    rows = []
    for index, item in enumerate(items):
        text = item
        if isinstance(item, dict):
            if item.get("type", item.get("kind")) != "text" or item.get("sensitive"):
                continue
            text = item.get("text")
        if not isinstance(text, str) or not text.strip() or "\0" in text or len(text.encode()) > 1048576:
            continue
        # A changed history must never cause the same index to save a different entry.
        identifier = digest(f"{info.st_dev}:{info.st_ino}:{info.st_mtime_ns}:{info.st_size}:{index}")
        if token == identifier:
            subprocess.run([BIN, "new", "--verbatim"], input=text.encode(), check=True,
                           stdout=subprocess.DEVNULL, timeout=30)
            return
        preview = " ".join(text[:256].split())[:100]
        rows.append({"token": identifier, "title": preview})
        if len(rows) == 10:
            break
    if token is not None:
        raise ValueError("Clipboard history changed. Select an entry again.")
    print(json.dumps(rows))


def main():
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="command", required=True)
    install = commands.add_parser("setup")
    install.add_argument("--waybar", action="store_true")
    install.add_argument("--scratchpad", action=argparse.BooleanOptionalAction,
                         help="Use Super+Shift+W for the scratchpad in place of Omawrite")
    install.add_argument("--floating-scratchpad", action=argparse.BooleanOptionalAction,
                         help="Toggle the compact editor with the managed Scratchpad shortcut")
    install.add_argument("--scratchpad-animation", action=argparse.BooleanOptionalAction,
                         help="Give a newly launched scratchpad a subtle Hyprland pop-in")
    bindings_cli = commands.add_parser("shortcuts")
    bindings_cli.add_argument("--installed", action="store_true", help="Only report managed shortcuts after setup")
    bindings_cli.add_argument("--set", metavar="JSON", help="Update one or more shortcut mappings")
    bindings_cli.add_argument("--dry-run", action="store_true")
    for command in (install, commands.add_parser("remove")):
        command.add_argument("--dry-run", action="store_true")
    commands.add_parser("search").add_argument("--walker", action="store_true")
    commands.add_parser("widget").add_argument("action", choices=["install", "remove"])
    commands.add_parser("menu").add_argument("action", choices=["install", "remove"])
    history_cli = commands.add_parser("history")
    mode = history_cli.add_mutually_exclusive_group(required=True)
    mode.add_argument("--json", action="store_true", help="Print up to ten clipboard text previews")
    mode.add_argument("--save", metavar="TOKEN", help="Save one of those entries to Inbox")
    commands.add_parser("waybar")
    commands.add_parser("doctor")
    args = parser.parse_args()
    if args.command == "menu":
        return menu(args.action)
    if args.command == "history":
        return history(args.save)
    if args.command == "shortcuts":
        return shortcuts(args)
    if args.command == "widget":
        return widget(args.action)
    if args.command == "doctor":
        return doctor()
    if args.command == "waybar":
        return waybar()
    if args.command == "search":
        return picker(args.walker)
    setup(args.command == "remove", args.dry_run, getattr(args, "waybar", False),
          getattr(args, "scratchpad", None), getattr(args, "scratchpad_animation", None),
          floating=getattr(args, "floating_scratchpad", None))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        print(f"Dashtext integration: {error}", file=sys.stderr)
        sys.exit(1)
