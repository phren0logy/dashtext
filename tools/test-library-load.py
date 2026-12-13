"""Exercise real CLI reads, concurrent writers and crash recovery in private XDG roots."""
import argparse
import concurrent.futures
import contextlib
import json
import os
from pathlib import Path
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time


def exercise(binary, size, home):
    env = {"PATH": os.environ["PATH"], "HOME": str(home),
           "XDG_DATA_HOME": str(home / "data"), "XDG_RUNTIME_DIR": str(home / "run")}
    db = home / "data/dashtext/library.db"

    def run(*args, discard=False):
        out = subprocess.DEVNULL if discard else subprocess.PIPE
        return subprocess.run([binary, *args], env=env, check=True, timeout=120, stdout=out).stdout

    run("list", "--widget-state")
    with contextlib.closing(sqlite3.connect(db)) as conn, conn:
        conn.executemany(
            """INSERT INTO drafts(id,content,created_at,modified_at,accessed_at)
               VALUES(?,?,?,?,?)""",
            ((f"01895ac0-0000-7000-8000-{i:012x}", f"Note {i}\n" + "Plain text ✓ " * 15,
              i, i, i) for i in range(size)))
    assert json.loads(run("list", "--widget-state"))["count"] == size
    assert json.loads(run("list", "--panel"))[0]["title"] == f"Note {size - 1}"

    def median_ms(count, *args):
        samples = []
        for _ in range(count):
            start = time.perf_counter()
            run(*args, discard=True)
            samples.append((time.perf_counter() - start) * 1000)
        return round(statistics.median(samples), 2)

    metrics = {"counter": median_ms(7, "list", "--widget-state"),
               "recent": median_ms(7, "list", "--panel"),
               "all": median_ms(3, "list", "--json"),
               "capture": median_ms(7, "new", "Timed capture")}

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
    return metrics


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--baseline", type=Path, help="Optional prior binary tested on the same machine")
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    report = {}
    for size in (10_000, 100_000):
        result = {}
        for name, binary in (("baseline", args.baseline), ("current", args.binary)):
            if binary is not None:
                with tempfile.TemporaryDirectory() as tmp:
                    result[name] = exercise(binary.resolve(), size, Path(tmp))
        report[size] = result
        for key, current in result["current"].items():
            line = f"{size:,} drafts · {key} · {current:.2f} ms"
            if args.baseline:
                previous = result["baseline"][key]
                line += f" (baseline {previous:.2f} ms)"
                if current > max(previous * 1.3, previous + 5):
                    line = "::warning::Possible regression — " + line
            print(line, flush=True)
    if args.json:
        args.json.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
