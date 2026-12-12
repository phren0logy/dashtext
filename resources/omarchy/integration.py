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
PALETTE = HOME / ".local/state/omarchy/current/theme/dashtext.json"
STATE = HOME / ".local/state/dashtext/omarchy.json"
BAR = Path(os.environ.get("XDG_CONFIG_HOME") or CONFIG) / "waybar"
LOAD = '\nrequire("hypr.dashtext") -- Managed by Dashtext\n'
LUA = (ASSETS / MODULE.name).read_text()
BINDINGS = dict(re.findall(r'^[ \t]*(?:shortcut|bind)\("([^"]+)", "([^"]+)"', LUA, re.M))
SCRATCHPAD = "SUPER + SHIFT + W"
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


def conflicts(scratchpad=False, installing=False):
    # The menu resolves layout-dependent keycodes. Raw bindings also cover
    # commands hidden from the menu, including ones without descriptions.
    menu = run("omarchy", "menu", "keybindings", "--print")
    raw = json.loads(run("hyprctl", "-j", "binds"))
    if not isinstance(raw, list) or not raw:
        raise ValueError("Cannot check active Hyprland bindings")
    owned = STATE.exists() and MODULE.exists()
    taken = {}
    for combo, name in BINDINGS.items():
        if combo == SCRATCHPAD and not scratchpad:
            continue
        *mods, key = combo.split(" + ")
        mask = sum(MODIFIERS[mod] for mod in mods)
        names = [b.get("description") or "unnamed shortcut" for b in raw
                 if b["modmask"] == mask and b["key"].upper() == key]
        for line in menu.splitlines():
            keys, arrow, label = line.partition("→")
            if arrow and set(keys.upper().replace("+", " ").split()) == {*mods, key}:
                names.append(label.strip())
        if installing and combo == SCRATCHPAD and names and set(names) == {"Omawrite"}:
            print(f"Replacing {combo} (Omawrite) with Dashtext scratchpad")
            continue
        for label in names:
            if not owned or label != name:
                taken[combo] = label
                break
    return taken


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


def setup(remove, dry_run, with_bar, scratchpad):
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
        if scratchpad is not None:
            state["scratchpad"] = scratchpad
        scratchpad = state.get("scratchpad", False)
        taken = conflicts(scratchpad, installing=True)
        for combo, owner in taken.items():
            print(f"Skipping {combo} (in use by {owner})")
        disabled = ", ".join(f'["{combo}"] = true' for combo in taken)
        lua = LUA.replace("local skipped = {}", "local skipped = {" + disabled + "}")
        if scratchpad:
            lua = lua.replace("local use_scratchpad = false", "local use_scratchpad = true")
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
            if old is not None and (path == MAIN or path.parent == BAR):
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
        if THEME in changes:
            run("omarchy", "theme", "refresh")
    except Exception:
        for path in reversed(applied):
            old, new = changes[path]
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
        for combo, label in conflicts(state.get("scratchpad", False)).items():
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


def main():
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="command", required=True)
    install = commands.add_parser("setup")
    install.add_argument("--waybar", action="store_true")
    install.add_argument("--scratchpad", action=argparse.BooleanOptionalAction,
                         help="Use Super+Shift+W for the scratchpad in place of Omawrite")
    for command in (install, commands.add_parser("remove")):
        command.add_argument("--dry-run", action="store_true")
    commands.add_parser("search").add_argument("--walker", action="store_true")
    commands.add_parser("widget").add_argument("action", choices=["install", "remove"])
    commands.add_parser("waybar")
    commands.add_parser("doctor")
    args = parser.parse_args()
    if args.command == "widget":
        return widget(args.action)
    if args.command == "doctor":
        return doctor()
    if args.command == "waybar":
        return waybar()
    if args.command == "search":
        return picker(args.walker)
    setup(args.command == "remove", args.dry_run, getattr(args, "waybar", False),
          getattr(args, "scratchpad", None))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        print(f"Dashtext integration: {error}", file=sys.stderr)
        sys.exit(1)
