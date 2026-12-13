"""Exercise real CLI reads, concurrent writers and crash recovery in private XDG roots."""
import argparse
import concurrent.futures
import contextlib
import json
import math
import os
from pathlib import Path
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time


def prepare(binary, size, home):
    env = {"PATH": os.environ["PATH"], "HOME": str(home),
           "XDG_DATA_HOME": str(home / "data"), "XDG_RUNTIME_DIR": str(home / "run")}
    db = home / "data/dashtext/library.db"

    def run(*args, discard=False):
        out = subprocess.DEVNULL if discard else subprocess.PIPE
        # A pipe lets communicate() wake on EOF instead of polling wait(timeout)
        # with exponential backoff when timed stdout goes to /dev/null.
        proc = subprocess.run([binary, *args], env=env, timeout=120, stdout=out,
                              stderr=subprocess.PIPE if discard else None)
        if proc.stderr:
            sys.stderr.buffer.write(proc.stderr)
        proc.check_returncode()
        return proc.stdout

    run("list", "--widget-state")
    with contextlib.closing(sqlite3.connect(db)) as conn, conn:
        conn.executemany(
            """INSERT INTO drafts(id,content,created_at,modified_at,accessed_at)
               VALUES(?,?,?,?,?)""",
            ((f"01895ac0-0000-7000-8000-{i:012x}", f"Note {i}\n" + "Plain text ✓ " * 15,
              i, i, i) for i in range(size)))
    assert json.loads(run("list", "--widget-state"))["count"] == size
    assert json.loads(run("list", "--panel"))[0]["title"] == f"Note {size - 1}"

    return run, env, db


def measure(runners):
    metrics = {name: {} for name in runners}
    commands = (
        ("counter", 7, ("list", "--widget-state")),
        ("recent", 7, ("list", "--panel")),
        ("all", 3, ("list", "--json")),
        ("capture", 7, ("new", "Timed capture")),
    )
    for key, count, args in commands:
        samples = {name: [] for name in runners}
        for index in range(count):
            # Keep pairs close in time and alternate who gets the warmer cache.
            for name in reversed(runners) if index % 2 else runners:
                start = time.perf_counter()
                runners[name](*args, discard=True)
                samples[name].append((time.perf_counter() - start) * 1000)
        for name, times in samples.items():
            metrics[name][key] = round(statistics.median(times), 2)
    return metrics


def check_recovery(size, home, run, env, db):
    # Interrupt a real transaction after dirty pages have spilled into the WAL.
    writer = subprocess.run([sys.executable, "-c", """
import os, sqlite3, sys
c = sqlite3.connect(sys.argv[1])
c.execute("PRAGMA cache_size = 5")
c.execute("BEGIN IMMEDIATE")
c.execute("UPDATE drafts SET flagged=1")
os._exit(42)
""", db], env=env, timeout=30)
    assert writer.returncode == 42
    texts = [f"Concurrent {n}" for n in range(64)]
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        ids = list(pool.map(lambda text: run("new", text).decode().strip(), texts))
    assert len(set(ids)) == len(texts)
    backup = home / "snapshot.db"
    recovered = home / "recovered.db"
    run("backup", backup)
    run("verify", backup)
    run("restore", backup, "--to", recovered)
    for path in (db, recovered):
        with contextlib.closing(sqlite3.connect(path)) as conn:
            assert conn.execute("PRAGMA integrity_check").fetchone() == ("ok",)
            assert conn.execute("SELECT count(*), sum(flagged) FROM drafts").fetchone() == (size + 71, 0)
            assert dict(conn.execute("SELECT id,content FROM drafts WHERE content LIKE 'Concurrent %'")) == dict(zip(ids, texts))


def exercise(binaries, size):
    with tempfile.TemporaryDirectory() as tmp:
        libraries = {}
        for name, binary in binaries.items():
            home = Path(tmp) / name
            home.mkdir()
            libraries[name] = prepare(binary.resolve(), size, home)
        result = measure({name: library[0] for name, library in libraries.items()})
        for name, library in libraries.items():
            check_recovery(size, Path(tmp) / name, *library)
        return result


def regressed(previous, current, tolerance_percent, floor_ms):
    limit = previous + max(previous * tolerance_percent / 100, floor_ms)
    return current > limit and not math.isclose(current, limit, rel_tol=1e-14)


def nonnegative(value):
    number = float(value)
    if not math.isfinite(number) or number < 0:
        raise argparse.ArgumentTypeError("expected a finite nonnegative number")
    return number


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--baseline", type=Path, help="Prior binary to sample alongside the candidate")
    parser.add_argument("--sizes", type=int, nargs="+", default=[10_000, 100_000],
                        help="Synthetic draft counts (default 10000 100000)")
    parser.add_argument("--tolerance-percent", type=nonnegative,
                        help="Exit 1 when a median exceeds both this slowdown and the floor "
                             "(omit to warn only at 30%%)")
    parser.add_argument("--floor-ms", type=nonnegative,
                        help="Minimum absolute slowdown in milliseconds (default 5)")
    parser.add_argument("--json", type=Path)
    args = parser.parse_args(argv)
    if any(size <= 0 for size in args.sizes):
        parser.error("draft counts must be positive")
    enforce = args.tolerance_percent is not None
    binaries = {}
    if args.baseline:
        binaries["baseline"] = args.baseline
    elif enforce or args.floor_ms is not None:
        parser.error("comparison thresholds require --baseline")
    binaries["current"] = args.binary
    tolerance = args.tolerance_percent if enforce else 30
    floor_ms = args.floor_ms if args.floor_ms is not None else 5
    report = {}
    failed = False
    for size in args.sizes:
        result = exercise(binaries, size)
        report[size] = result
        for key, current in result["current"].items():
            line = f"{size:,} drafts · {key} · {current:.2f} ms"
            if args.baseline:
                previous = result["baseline"][key]
                line += f" (baseline {previous:.2f} ms, {current - previous:+.2f} ms)"
                if regressed(previous, current, tolerance, floor_ms):
                    failed = enforce
                    level = "error" if enforce else "warning"
                    line = f"::{level}::Possible regression — " + line
            print(line, flush=True)
    if args.json:
        args.json.write_text(json.dumps(report, indent=2) + "\n")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
