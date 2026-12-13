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


delay = int(os.environ.get("DASHTEXT_BENCH_KEY_DELAY_MS", "0"))
if not 0 <= delay <= 1000:
    raise SystemExit("Expected a keystroke delay of 0 to 1000 milliseconds")
print(f"Virtual keyboard delay after focus: {delay} ms", flush=True)


def keyboard(last=False):
    # Register the keyboard before measuring. wtype blocks reading stdin
    # until we close the pipe, then sends a named key from its existing map.
    finish = ["-M", "ctrl", "-k", "q", "-m", "ctrl"] if last else ["-k", "Escape"]
    proc = subprocess.Popen(["wtype", "-", "-k", "x", "-s", "100", *finish],
                            stdin=subprocess.PIPE)
    time.sleep(0.15)
    if proc.poll() is not None:
        raise RuntimeError("Could not prepare virtual keyboard")
    return proc


def type_first(proc):
    if delay:
        time.sleep(delay / 1000)
    proc.communicate(input=b"", timeout=3)
    if proc.returncode:
        raise RuntimeError("Virtual keyboard failed")


# First launch installs the sync schema. On subsequent launches an independent
# writer can hold the WAL lock until focus, then release it before the stash.
contention = os.environ.get("DASHTEXT_BENCH_WRITER") == "1"
cold, warm = [], []
for cycle in range(5):
    keys = keyboard()
    writer = sqlite3.connect(library) if contention and cycle else None
    if writer:
        writer.execute("BEGIN IMMEDIATE")
    start = time.perf_counter()
    app = subprocess.Popen([binary, "capture"])
    try:
        wait_for_window(app, True)
        cold.append(time.perf_counter() - start)
        if writer:
            writer.rollback()
        for index in range(3):
            type_first(keys)
            wait_for_window(app, False)
            check_keystrokes(len(cold) + len(warm))
            if cycle == 4 and len(warm) == 14:
                time.sleep(1)
                rss = next(line for line in Path(f"/proc/{app.pid}/status").read_text().splitlines()
                           if line.startswith("VmRSS:"))
                pss = next(line for line in Path(f"/proc/{app.pid}/smaps_rollup").read_text().splitlines()
                           if line.startswith("Pss:"))
                if os.environ.get("DASHTEXT_BENCH_SYNC") == "1":
                    policy = json.loads(library.with_name("sync.json").read_text())
                    if not policy["enabled"] or not policy["tailnet"] or policy["last_sync"]:
                        raise RuntimeError("Expected sync discovery with no peer transfers")
                    print("Sync enabled with no visible peers")
                baseline = ticks(app.pid)
                stamp = time.perf_counter()
                time.sleep(5)
                cpu = 100 * (ticks(app.pid) - baseline) / os.sysconf("SC_CLK_TCK") / (time.perf_counter() - stamp)
                print(f"Windowless resident RSS {int(rss.split()[1]) / 1024:.1f} MiB, "
                      f"PSS {int(pss.split()[1]) / 1024:.1f} MiB, idle CPU {cpu:.2f}% of one core (5 s)")
            keys = keyboard(last=index == 2)
            start = time.perf_counter()
            subprocess.run([binary, "capture"], check=True, timeout=8)
            wait_for_window(app, True)
            warm.append(time.perf_counter() - start)
        type_first(keys)
        if app.wait(timeout=5):
            raise RuntimeError("Unexpected exit")
        check_keystrokes(len(cold) + len(warm))
    finally:
        if writer:
            writer.close()
        if keys.poll() is None:
            keys.kill()
            keys.wait()
        if app.poll() is None:
            app.kill()
            app.wait()
print(f"First keystroke preserved on {len(cold) + len(warm)} launches")
if contention:
    print("Writer lock held through focus on every new process after the first")
    cold = cold[1:]
for name, values in (("New process", cold), ("Resident", warm)):
    print(f"{name} median to focused Quick Capture {1000 * statistics.median(values):.1f} ms ({len(values)} launches)")
