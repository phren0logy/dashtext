"""Measure Quick Capture focus and idle costs, then verify input under test-wayland."""
import json
import os
from pathlib import Path
import sqlite3
import statistics
import subprocess
import sys
import time

home = Path.home()
if not home.name.startswith("dashtext-test.") or Path(os.environ["XDG_DATA_HOME"]) != home / "data":
    raise SystemExit("Use just benchmark-desktop for a disposable home")
binary = Path(sys.argv[1]).resolve()
library = home / "data/dashtext/library.db"
with sqlite3.connect(library) as db:
    db.execute("INSERT OR REPLACE INTO settings(key, value) VALUES('preferences', ?)",
               (json.dumps({"resident": True, "disable_backups": True}),))
db.close()


def captures(node):
    if node.get("app_id") == "app.dashtext.Dashtext.capture":
        yield node
    for child in node.get("nodes", []) + node.get("floating_nodes", []):
        yield from captures(child)


def wait_for_window(app, visible):
    until = time.monotonic() + 12
    while time.monotonic() < until:
        if app.poll() is not None:
            raise RuntimeError("Dashtext exited early")
        tree = subprocess.check_output(["swaymsg", "-t", "get_tree", "-r"], timeout=3)
        windows = list(captures(json.loads(tree)))
        if len(windows) > 1:
            raise RuntimeError("More than one Quick Capture window")
        if (visible and windows and windows[0]["focused"]) or (not visible and not windows):
            return
        time.sleep(0.005)
    raise RuntimeError(f"Focused capture visibility did not become {visible}")


def check_keystrokes(count):
    # Reading after dismissal keeps database work out of the timed path.
    db = sqlite3.connect(f"{library.as_uri()}?mode=ro", uri=True)
    try:
        saved = db.execute("SELECT value FROM settings WHERE key='capture.buffer'").fetchone()
        if saved != ("x" * count,):
            raise RuntimeError(f"Lost or misdirected typing on Quick Capture launch {count}")
    finally:
        db.close()


def ticks(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


delay = int(os.environ.get("DASHTEXT_BENCH_KEY_DELAY_MS", "150"))
if not 0 <= delay <= 1000:
    raise SystemExit("Expected a keystroke delay of 0 to 1000 milliseconds")
print(f"Virtual keyboard delay after focus: {delay} ms", flush=True)
cold, warm = [], []
for cycle in range(5):
    start = time.perf_counter()
    app = subprocess.Popen([binary, "capture"])
    try:
        wait_for_window(app, True)
        cold.append(time.perf_counter() - start)
        for _ in range(3):
            # Let Sway register wtype's virtual keyboard before sending the first key.
            # This delay is outside every launch measurement.
            subprocess.run(["wtype", "-s", str(delay), "x", "-k", "Escape"], check=True, timeout=3)
            wait_for_window(app, False)
            check_keystrokes(len(cold) + len(warm))
            if cycle == 4 and len(warm) == 14:
                time.sleep(1)
                rss = next(line for line in Path(f"/proc/{app.pid}/status").read_text().splitlines()
                           if line.startswith("VmRSS:"))
                pss = next(line for line in Path(f"/proc/{app.pid}/smaps_rollup").read_text().splitlines()
                           if line.startswith("Pss:"))
                baseline = ticks(app.pid)
                stamp = time.perf_counter()
                time.sleep(5)
                cpu = 100 * (ticks(app.pid) - baseline) / os.sysconf("SC_CLK_TCK") / (time.perf_counter() - stamp)
                print(f"Windowless resident RSS {int(rss.split()[1]) / 1024:.1f} MiB, "
                      f"PSS {int(pss.split()[1]) / 1024:.1f} MiB, idle CPU {cpu:.2f}% of one core (5 s)")
            start = time.perf_counter()
            subprocess.run([binary, "capture"], check=True, timeout=8)
            wait_for_window(app, True)
            warm.append(time.perf_counter() - start)
        subprocess.run(["wtype", "-s", str(delay), "x", "-M", "ctrl", "-k", "q", "-m", "ctrl"],
                       check=True, timeout=3)
        if app.wait(timeout=5):
            raise RuntimeError("Unexpected exit")
        check_keystrokes(len(cold) + len(warm))
    finally:
        if app.poll() is None:
            app.kill()
            app.wait()
print(f"First keystroke preserved on {len(cold) + len(warm)} launches")
for name, values in (("New process", cold), ("Resident", warm)):
    print(f"{name} median to focused Quick Capture {1000 * statistics.median(values):.1f} ms ({len(values)} launches)")
