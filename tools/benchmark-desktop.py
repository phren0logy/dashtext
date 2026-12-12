"""Measure time to a mapped capture window and windowless idle costs, under test-wayland."""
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
with sqlite3.connect(home / "data/dashtext/library.db") as db:
    db.execute("INSERT OR REPLACE INTO settings(key, value) VALUES('preferences', ?)",
               (json.dumps({"resident": True, "disable_backups": True}),))
db.close()


def wait_for_window(app, visible):
    until = time.monotonic() + 12
    while time.monotonic() < until:
        if app.poll() is not None:
            raise RuntimeError("Dashtext exited early")
        tree = subprocess.check_output(["swaymsg", "-t", "get_tree", "-r"], timeout=3)
        if (b'"app.dashtext.Dashtext.capture"' in tree) == visible:
            return
        time.sleep(0.005)
    raise RuntimeError(f"Capture visibility did not become {visible}")


def ticks(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


cold, warm = [], []
for cycle in range(5):
    start = time.perf_counter()
    app = subprocess.Popen([binary, "capture"])
    try:
        wait_for_window(app, True)
        cold.append(time.perf_counter() - start)
        for _ in range(3):
            subprocess.run(["wtype", "-s", "150", "-k", "Escape"], check=True, timeout=3)
            wait_for_window(app, False)
            if cycle == 4 and len(warm) == 14:
                time.sleep(1)
                rss = next(line for line in Path(f"/proc/{app.pid}/status").read_text().splitlines()
                           if line.startswith("VmRSS:"))
                baseline = ticks(app.pid)
                stamp = time.perf_counter()
                time.sleep(5)
                cpu = 100 * (ticks(app.pid) - baseline) / os.sysconf("SC_CLK_TCK") / (time.perf_counter() - stamp)
                print(f"Windowless resident RSS {int(rss.split()[1]) / 1024:.1f} MiB, idle CPU {cpu:.2f}% of one core (5 s)")
            start = time.perf_counter()
            subprocess.run([binary, "capture"], check=True, timeout=8)
            wait_for_window(app, True)
            warm.append(time.perf_counter() - start)
        subprocess.run(["wtype", "-s", "150", "-M", "ctrl", "-k", "q", "-m", "ctrl"],
                       check=True, timeout=3)
        if app.wait(timeout=5):
            raise RuntimeError("Unexpected exit")
    finally:
        if app.poll() is None:
            app.kill()
            app.wait()
for name, values in (("New process", cold), ("Resident", warm)):
    print(f"{name} median to mapped Quick Capture {1000 * statistics.median(values):.1f} ms ({len(values)} launches)")
