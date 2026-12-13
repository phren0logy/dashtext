"""Run the local-agent workflow against a packaged binary and a private library."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from uuid import UUID

binary = Path(sys.argv[1]).resolve()
guide = (Path(__file__).resolve().parents[1] / "skills/dashtext/SKILL.md").read_bytes()

with tempfile.TemporaryDirectory() as tmp:
    home = Path(tmp)
    env = dict(HOME=tmp, PATH=os.defpath, DASHTEXT_SYNC_OFF="1", XDG_RUNTIME_DIR=tmp)
    for key in ("DATA", "STATE", "CONFIG", "CACHE"):
        env[f"XDG_{key}_HOME"] = str(home / key.lower())

    def run(*args, data=b"", fail=False):
        result = subprocess.run([binary, *args], input=data, env=env, cwd=tmp,
                                capture_output=True, timeout=10)
        if fail:
            assert result.returncode > 0 and not result.stdout and result.stderr, result
        else:
            result.check_returncode()
        return result.stdout

    def read(*args, **kwargs):
        return json.loads(run(*args, "--json", **kwargs))

    assert run("skill") == guide
    path = home / ".agents/skills/dashtext/SKILL.md"
    for _ in range(2):
        run("skill", "install")
        assert path.read_bytes() == guide
    path.write_bytes(b"custom")
    run("skill", "install", fail=True)
    assert path.read_bytes() == b"custom"
    run("skill", "install", "--dir", "custom")
    assert (home / "custom/dashtext/SKILL.md").read_bytes() == guide

    original = "Résumé\n\noffline edits  \n\n".encode()
    uid = run("new", "--verbatim", "--tags", "work/notes", data=original).decode().strip()
    UUID(uid)
    assert run("get", f"dashtext://open/{uid}") == original
    row, = read("search", '"offline edits" tag:work -tag:later', "--limit", "1")
    assert row["id"] == uid and "content" not in row and "content_hash" not in row
    assert read("search", "Résumé", "--scope", "trash") == []
    assert json.loads(run("search", "--json", "--", "-tag:later")) == [row]
    run("search", "work", "--limit", "101", fail=True)
    run("get", "018d3ea5-0000-7000-8000-000000000001", "--json", fail=True)
    old = read("get", uid)
    assert old["content"].encode() == original
    read("tags", "add", uid, "later", "release")
    read("tags", "remove", uid, "later")
    assert set(read("tags", "list")) == {"work/notes", "release"}
    run("append", uid, data=b"other edit")
    run("edit", uid, "--if-hash", old["content_hash"], data=b"stale", fail=True)
    current = read("get", uid)
    assert current["content"].endswith("other edit")
    revised = b"updated  \n\n"
    saved = read("edit", uid, "--if-hash", current["content_hash"], data=revised)
    assert set(saved["tags"]) == {"work/notes", "release"}
    assert run("get", uid) == revised
    assert any(r["content"] == current["content"] for r in read("history", uid))
    print("Agent workflow passed")
