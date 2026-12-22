"""Build an unsigned Windows desktop app and matching terminal command."""
import argparse
import json
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile


def build(stage, name, subsystem, *features):
    command = ["cargo", "build", "--locked", "--profile", args.profile,
               "-p", "dashtext", "--bin", "dashtext", "--message-format=json-render-diagnostics",
               *features]
    binary = None
    with subprocess.Popen(command, stdout=subprocess.PIPE, encoding="utf-8") as cargo:
        for line in cargo.stdout:
            item = json.loads(line)
            if item["reason"] == "compiler-artifact" and item.get("executable"):
                binary = Path(item["executable"])
        if cargo.wait() or not binary:
            raise SystemExit(f"Failed to build {name}")
    # The GUI must open without a console. The CLI must retain stdin and stdout.
    with binary.open("rb") as f:
        f.seek(0x3C)
        header, = struct.unpack("<I", f.read(4))
        f.seek(header)
        if f.read(4) != b"PE\0\0":
            raise SystemExit("Expected a Windows executable")
        f.seek(header + 24 + 68)
        if struct.unpack("<H", f.read(2))[0] != subsystem:
            raise SystemExit(f"Incorrect Windows subsystem for {name}")
    shutil.copy2(binary, stage / name)


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("destination", type=Path, help="new output folder")
parser.add_argument("--profile", choices=["dev", "release-fast", "release"], default="release-fast")
args = parser.parse_args()
if sys.platform != "win32":
    parser.error("run on Windows with the MSVC Rust toolchain")
output = args.destination.resolve()
if output.exists():
    parser.error(f"{output} already exists")
output.parent.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory(dir=output.parent) as directory:
    stage = Path(directory) / "Dashtext"
    stage.mkdir()
    build(stage, "DashtextDesktop.exe", 2, "--features", "windows-gui")
    build(stage, "dashtext.exe", 3)
    shutil.copy2("resources/share/Install-SendTo.ps1", stage)
    shutil.copy2("LICENSE", stage / "LICENSE.txt")
    shutil.copy2("tools/tailnet-sync/LICENSE", stage / "tailnet-sync-LICENSE.txt")
    shutil.copy2("crates/dashtext-core/vendor/okf-index/LICENSE", stage / "okf-index-LICENSE.txt")
    shutil.copy2("resources/licenses/THIRD-PARTY.txt", stage)
    stage.rename(output)
print(output)
