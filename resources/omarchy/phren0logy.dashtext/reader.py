"""Bound one widget query before any response bytes enter Quickshell."""

import os
import signal
import subprocess
import sys

QUERIES = {
    "shortcuts": (1024, ["omarchy", "shortcuts", "--installed"]),
    "count": (128, ["list", "--widget-state"]),
    "titles": (16384, ["list", "--panel"]),
    "history": (16384, ["omarchy", "history", "--json"]),
}


def read(query):
    limit, args = QUERIES[query]
    child = None
    cancelled = False

    def stop(*_):
        # A close can arrive while Popen is still handing us the child PID.
        nonlocal cancelled
        cancelled = True
        if child is not None:
            raise TimeoutError

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGALRM, stop)
    try:
        signal.alarm(2)
        child = subprocess.Popen(["dashtext", *args], start_new_session=True,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                 stderr=subprocess.DEVNULL)
        if cancelled:
            return 124
        # Never stream a prefix of an oversized or failed response to the UI.
        data = bytearray()
        while len(data) <= limit:
            block = os.read(child.stdout.fileno(), limit + 1 - len(data))
            if not block:
                break
            data.extend(block)
        if len(data) > limit:
            return 125
        code = child.wait()
        if code:
            return code if code > 0 else 1
        line = data.removesuffix(b"\n")
        if len(line) == limit:
            return 125  # reserve the record delimiter
        if not line or b"\n" in line:
            return 1
        line.decode("utf-8")
        sys.stdout.buffer.write(line + b"\n")
        return 0
    except TimeoutError:
        return 124
    except FileNotFoundError:
        return 127
    except PermissionError:
        return 126
    except (OSError, UnicodeError):
        return 1
    finally:
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        signal.alarm(0)
        # Include the Python clipboard helper, even when Dashtext has exited
        # and its descendant is keeping the pipe open.
        if child is not None and child.returncode is None:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait()


if __name__ == "__main__":
    sys.exit(read(sys.argv[1]) if len(sys.argv) == 2 and sys.argv[1] in QUERIES else 1)
