"""Run only inside the disposable test-wayland home and compositor."""

import json
import os
import re
import shutil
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


def set_scale(scale):
    # Keep at least 1100 logical pixels across. Fractional scales exercise
    # compositor resampling and the desktop’s own layout at the same time.
    width = int(1100 * scale)
    height = int(720 * scale)
    subprocess.run(["swaymsg", "output", "*", "mode", f"{width}x{height}",
                    "scale", str(scale)], check=True, stdout=subprocess.DEVNULL)
    time.sleep(0.3)


def check_theme(source, scale):
    next_theme.mkdir()
    shutil.copyfile(source, next_theme / "colors.toml")
    subprocess.run(["omarchy-theme-set-templates"], check=True)
    palette = json.loads((next_theme / "dashtext.json").read_text())
    colors = palette["colors"]
    assert palette["mode"] in ("light", "dark")
    assert all(re.fullmatch("#[0-9A-Fa-f]{6}", c) for c in colors.values()), source
    if theme.exists():
        shutil.rmtree(theme)
    next_theme.rename(theme)
    # Require both the editor and the floating capture window to repaint.
    rgb = bytes.fromhex(colors["background"][1:])
    for _ in range(20):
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
        for _ in range(30):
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
        for _ in range(40):
            time.sleep(0.1)
            if (sidebar() != original) == large:
                break
        else:
            raise RuntimeError("The desktop did not apply or restore the shell font size")
    print("Live shell font size and reset passed", flush=True)


check_language()
for scale in (1, 1.25, 1.5, 2):
    set_scale(scale)
    for source in sorted(stock.glob("*/colors.toml")):
        check_theme(source, scale)
        total += 1
        if total == 1:
            time.sleep(0.5)
            check_typography()

assert total, f"No themes at {stock}"
print(f"{total} live Omarchy theme and scale checks passed")
