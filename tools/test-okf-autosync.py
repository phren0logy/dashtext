"""Linux integration check using Pilot 01's isolated Syncthing v2 harness."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import time


def wait_for(check):
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.2)
    raise TimeoutError("automatic replication did not converge")


def run(pair, syncthing, dashtext):
    with TemporaryDirectory() as temp:
        root = Path(temp)
        left, right = root / "left", root / "right"
        for folder in (left, right):
            folder.mkdir()

        def command(folder, *args):
            home = root / (folder.name + "-profile")
            home.mkdir(exist_ok=True)
            env = dict(HOME=str(home), PATH=os.defpath, DASHTEXT_SYNC_OFF="1")
            return subprocess.run([dashtext, "okf", "--folder", folder, *args],
                                  env=env, check=True, capture_output=True, text=True).stdout.strip()

        def capture(folder, other, body, *args):
            name = command(folder, "capture", *args, body)
            data = (folder / name).read_bytes()
            assert data.endswith(body.encode())
            wait_for(lambda: (other / name).is_file() and (other / name).read_bytes() == data)
            return name, data

        with pair(syncthing, left, right, interval=3600, watch=True, delay=1) as (_, offline):
            name, original = capture(left, right, "Juniper rehearsal")
            reply, _ = capture(right, left, "Invitation", "--source", "./" + name)
            assert (left / name).read_bytes() == original == (right / name).read_bytes()
            print("Automatic capture and return passed", flush=True)
            with offline(0):
                saved = command(left, "capture", "Offline edit")
                assert not (right / saved).exists()
                assert not command(left, "pending")
                (left / name).write_text("Left change")
                (right / name).write_text("Right change is longer")
                time.sleep(4)
            wait_for(lambda: (right / saved).is_file() and (right / saved).read_bytes() == (left / saved).read_bytes())

            def converged():
                files = {p.name: p.read_bytes() for p in left.glob("*.md")}
                return (len(files) == 4 and {name, reply, saved} < files.keys()
                        and any(".sync-conflict-" in key for key in files)
                        and {b"Left change", b"Right change is longer"} <= set(files.values())
                        and files == {p.name: p.read_bytes() for p in right.glob("*.md")})

            wait_for(converged)
            time.sleep(3)
            assert converged()
            print("Offline save, restart, both conflict versions and exact file count passed")


if __name__ == "__main__":
    _, kit, binary, app = sys.argv
    sys.path.insert(0, str(Path(kit) / "tests/folders"))
    from loopback import pair

    run(pair, Path(binary).resolve(), Path(app).resolve())
