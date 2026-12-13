#!/usr/bin/env python3
"""Exercise the widget boundary with a synthetic Dashtext and no live library."""

import os
from pathlib import Path
import subprocess
import tempfile
import time
import unittest

READER = Path(__file__).resolve().parents[1] / "resources/omarchy/phren0logy.dashtext/reader.py"
COMMANDS = {"count": "list --widget-state", "titles": "list --panel", "history": "omarchy history --json"}


class Reader(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.home = Path(directory.name)
        self.stub = self.home / "dashtext"

    def query(self, name, script, status=0):
        self.stub.write_text(f"""#!/usr/bin/python3 -IS
import os, signal, sys, time
assert sys.argv[1:] == {COMMANDS[name].split()!r}
{script}
""")
        self.stub.chmod(0o700)
        result = subprocess.run(["/usr/bin/python3", "-IS", READER, name], cwd=self.home,
                                env={"PATH": str(self.home)}, capture_output=True, timeout=5)
        self.assertEqual(result.returncode, status)
        self.assertEqual(result.stderr, b"")
        if status:
            self.assertEqual(result.stdout, b"")
        return result.stdout

    def test_exact_limit_and_overflow_without_newline_or_eof(self):
        for name, size in [("count", 128), ("titles", 16384), ("history", 16384)]:
            with self.subTest(name=name):
                data = self.query(name, f"print('a' * {size - 1})")
                self.assertEqual(data, b"a" * (size - 1) + b"\n")
                self.query(name, f"""
os.write(1, b'a' * {size + 1})
time.sleep(10)
""", 125)

    def test_no_partial_or_failed_response(self):
        self.query("count", "print('bad input')\nsys.exit(2)", 2)
        self.query("titles", "print('[]\\n[]')", 1)
        self.query("history", "os.write(1, b'\\xff')", 1)
        self.query("titles", "print('private', file=sys.stderr)\nsys.exit(1)", 1)

    def test_deadline_even_after_stdout_closed(self):
        self.query("count", "os.close(1)\ntime.sleep(10)", 124)

    def test_deadline_kills_descendant_holding_stdout(self):
        self.query("history", """
if os.fork() == 0:
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    with open("pid", "w") as f:
        f.write(str(os.getpid()))
    time.sleep(10)
""", 124)
        pid = int((self.home / "pid").read_text())
        # A terminated descendant can remain a zombie until init reaps it.
        for _ in range(50):
            try:
                if Path(f"/proc/{pid}/stat").read_text().split()[2] == "Z":
                    return
            except FileNotFoundError:
                return
            time.sleep(0.01)
        self.fail("Timed-out child still running")


if __name__ == "__main__":
    unittest.main()
