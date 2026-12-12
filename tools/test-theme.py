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
for source in sorted(stock.glob("*/colors.toml")):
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
            and sample(width - 80, height - 120) == rgb
        ):
            break
    else:
        raise RuntimeError(
            f"{source.parent.name} did not repaint both windows ({rgb.hex()})"
        )
    total += 1
    print(f"{source.parent.name} OK", flush=True)
assert total, f"No themes at {stock}"
print(f"{total} live Omarchy themes passed")
