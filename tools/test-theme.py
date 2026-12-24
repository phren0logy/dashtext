"""Run only inside the disposable test-wayland home and compositor."""

import json
import os
import re
import shutil
import sqlite3
import subprocess
import time
from pathlib import Path

root = Path.home()
if root != Path(os.environ["DASHTEXT_TEST_HOME"]) or not root.name.startswith(
    "dashtext-test."
):
    raise RuntimeError("Run this check through just test-themes")
current = root / ".local/state/omarchy/current"
template = root / ".config/omarchy/themed/dashtext.json.tpl"
template.parent.mkdir(parents=True)
shutil.copyfile("resources/omarchy/dashtext.json.tpl", template)
stock = Path(os.environ.get("OMARCHY_PATH", "/usr/share/omarchy")) / "themes"
next_theme = current / "next-theme"
theme = current / "theme"
total = 0


def settle():
    """Wait until the app and compositor have finished their work.

    Fixed pauses are too short when the computer is busy.
    """
    last = None
    for _ in range(150):
        ticks = 0
        busy = False
        for pid in os.environ["DASHTEXT_TEST_PIDS"].split():
            for stat in Path(f"/proc/{pid}/task").glob("*/stat"):
                try:
                    fields = stat.read_text().rpartition(")")[2].split()
                except OSError:
                    continue  # The thread ended.
                busy |= fields[0] in "RD"
                ticks += int(fields[11]) + int(fields[12])
        if not busy and ticks == last:
            return
        last = ticks
        time.sleep(0.04)


def set_scale(scale):
    # Keep at least 1100 logical pixels across. Fractional scales exercise
    # compositor resampling and the desktop’s own layout at the same time.
    width = int(1100 * scale)
    height = int(720 * scale)
    subprocess.run(["swaymsg", "output", "*", "mode", f"{width}x{height}",
                    "scale", str(scale)], check=True, stdout=subprocess.DEVNULL)
    time.sleep(0.3)
    settle()


def check_theme(source, scale):
    next_theme.mkdir()
    shutil.copyfile(source, next_theme / "colors.toml")
    subprocess.run(["omarchy-theme-set-templates"], check=True)
    palette = json.loads((next_theme / "dashtext.json").read_text())
    # Use the desktop renderer as a reference for both input paths.
    # At two scales Dashtext receives only the native Omarchy colors.
    if scale in (1, 1.5):
        (next_theme / "dashtext.json").unlink()
    colors = palette["colors"]
    assert palette["mode"] in ("light", "dark")
    assert all(re.fullmatch("#[0-9A-Fa-f]{6}", c) for c in colors.values()), source
    if theme.exists():
        shutil.rmtree(theme)
    next_theme.rename(theme)
    # Require both the editor and the floating capture window to repaint.
    rgb = bytes.fromhex(colors["background"][1:])
    for _ in range(70):
        time.sleep(0.15)
        ppm = subprocess.check_output(["grim", "-t", "ppm", "-"])
        _, size, _, pixels = ppm.split(b"\n", 3)
        width, height = map(int, size.split())

        def sample(x, y, width=width, pixels=pixels):
            start = 3 * (y * width + x)
            return pixels[start : start + 3]

        if (
            sample(width // 2, height // 2) == rgb
            and sample(width - int(80 * scale), height - int(120 * scale)) == rgb
        ):
            break
    else:
        raise RuntimeError(
            f"{source.parent.name} did not repaint both windows ({rgb.hex()})"
        )
    # Catch empty or collapsed windows even if both backgrounds match.
    tree = json.loads(subprocess.check_output(["swaymsg", "-r", "-t", "get_tree"]))
    outputs = json.loads(subprocess.check_output(["swaymsg", "-r", "-t", "get_outputs"]))
    assert outputs[0]["scale"] == scale, outputs
    windows = {}

    def visit(node):
        if node.get("app_id"):
            windows[node["app_id"]] = node["rect"]
        for child in node.get("nodes", []) + node.get("floating_nodes", []):
            visit(child)

    visit(tree)
    capture = windows["app.dashtext.Dashtext.capture"]
    main = windows["app.dashtext.Dashtext"]
    assert main["width"] >= 1000 and main["height"] >= 650, main
    assert 350 <= capture["width"] < main["width"], capture
    assert 220 <= capture["height"] < main["height"], capture
    assert capture["x"] >= 0 and capture["y"] >= 0, capture
    assert capture["x"] + capture["width"] <= main["width"] + 5, capture
    assert capture["y"] + capture["height"] <= main["height"] + 30, capture
    print(f"{source.parent.name} @ {scale}x OK", flush=True)


def check_language():
    # Compare a fixed sidebar region away from the caret and status clock.
    language = root / "config/omarchy/language"

    def sidebar():
        return subprocess.check_output(["grim", "-g", "10,45 145x205", "-t", "ppm", "-"])

    english = sidebar()
    for code in ("de", "es-MX", "fr", "pt-BR", "ar", None):
        before = sidebar()
        if code:
            staging = language.with_suffix(".tmp")
            staging.write_text(code + "\n")
            staging.replace(language)
        else:
            language.unlink()
        for _ in range(100):
            time.sleep(0.1)
            after = sidebar()
            if after != before and (after == english) == (code is None):
                break
        else:
            raise RuntimeError(f"Sidebar did not switch language to {code or 'English'}")
    print("Live language replacement and English fallback passed", flush=True)


def check_typography():
    shell = root / ".config/omarchy/shell.toml"
    def sidebar():
        return subprocess.check_output(["grim", "-g", "10,45 145x205", "-t", "ppm", "-"])

    original = sidebar()
    for large in (True, False):
        if large:
            shell.write_text("[font]\nbase-size = 16\n")
        else:
            shell.unlink()
        for _ in range(100):
            time.sleep(0.1)
            if (sidebar() != original) == large:
                break
        else:
            raise RuntimeError("The desktop did not apply or restore the shell font size")
    print("Live shell font size and reset passed", flush=True)


def wait_focus(capturing):
    # A dismissal must remove the panel and return focus to the editor.
    def windows(node):
        if node.get("app_id"):
            yield node
        for child in node.get("nodes", []) + node.get("floating_nodes", []):
            yield from windows(child)

    expected = "app.dashtext.Dashtext"
    panel = expected + ".capture"
    for _ in range(200):
        tree = json.loads(subprocess.check_output(["swaymsg", "-r", "-t", "get_tree"], timeout=3))
        apps = list(windows(tree))
        focused = [w["app_id"] for w in apps if w["focused"]]
        count = sum(w["app_id"] == panel for w in apps)
        if count == int(capturing) and focused == [panel if capturing else expected]:
            return
        time.sleep(.05)
    raise RuntimeError(f"Expected capture={capturing}, got {count} panels, focus={focused}")


def keys(*args):
    settle()
    subprocess.run(["wtype", "-s", "100", *args], check=True, timeout=10)
    settle()


def reopen():
    subprocess.run([root / "dashtext", "capture"], check=True, timeout=8)
    wait_focus(True)


def check_capture(scale):
    marker = f"scale {scale}"
    # Search must leave the selection intact and restore the text field
    # before the next keystroke replaces the selected x.
    keys("-k", "F1")
    keys("review")
    keys("-k", "F1")
    keys("-d", "30", str(scale), "-k", "Escape")
    wait_focus(False)
    reopen()
    keys("-M", "ctrl", "-k", "Return", "-m", "ctrl")
    wait_focus(False)
    db = sqlite3.connect(f"file:{root}/data/dashtext/library.db?mode=ro", uri=True)
    try:
        saved = db.execute("SELECT count(*) FROM drafts WHERE folder='inbox' AND content=?",
                           (marker,)).fetchone()
        if saved != (1,):
            raise RuntimeError(f"Selection, dismissal or save failed at {scale}x")
    finally:
        db.close()
    print(f"Capture selection, reopen, save and focus return @ {scale}x OK", flush=True)


check_language()
for scale in (1, 1.25, 1.5, 2):
    wait_focus(True)
    keys("scale x", "-M", "shift", "-k", "Left", "-m", "shift")
    set_scale(scale)
    check_capture(scale)
    reopen()
    for source in sorted(stock.glob("*/colors.toml")):
        check_theme(source, scale)
        total += 1
        if total == 1:
            time.sleep(0.5)
            check_typography()

assert total, f"No themes at {stock}"
print(f"{total} live Omarchy theme and scale checks passed")
log = (root / "app.log").read_text(errors="replace")
print("GPUI missing windows:", log.count("gpui::window] window not found"))
probe, selected, active = log.partition("Selected GPU adapter:")
loss = "ERROR_SURFACE_LOST_KHR"
if selected:
    print("Vulkan surface losses before adapter selection:", probe.count(loss),
          "after selection:", active.count(loss))
else:
    print("Vulkan surface losses (selection unknown):", log.count(loss))
