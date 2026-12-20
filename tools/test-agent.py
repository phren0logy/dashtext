"""Run the local-agent workflow against a packaged binary and a private library."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from uuid import UUID

binary = Path(sys.argv[1]).resolve()
guide = (Path(__file__).resolve().parents[1] / "skills/dashtext/SKILL.md").read_bytes()

# macOS keeps the instance socket under HOME and limits its path to 103 bytes.
with tempfile.TemporaryDirectory(dir="/tmp" if sys.platform == "darwin" else None) as tmp:
    home = Path(tmp)
    env = dict(HOME=tmp, PATH=os.defpath, DASHTEXT_SYNC_OFF="1", XDG_RUNTIME_DIR=tmp)
    install_args = []
    if os.name == "nt":
        env.update(SystemRoot=os.environ["SystemRoot"], TEMP=tmp, TMP=tmp,
                   DASHTEXT_TEST_HOME=str(home / "library"))
        install_args = ["--dir", str(home / ".agents/skills")]
    for key in ("DATA", "STATE", "CONFIG", "CACHE"):
        env[f"XDG_{key}_HOME"] = str(home / key.lower())

    def run(*args, data=b"", fail=False):
        result = subprocess.run([binary, *args], input=data, env=env, cwd=tmp,
                                capture_output=True, timeout=10)
        if fail:
            assert result.returncode > 0 and not result.stdout and result.stderr, result
        else:
            assert result.returncode == 0, result.stderr
        return result.stdout

    def read(*args, **kwargs):
        return json.loads(run(*args, "--json", **kwargs))

    assert b"skill" in run("--help")
    assert b"stdin" in run("append", "--help")
    # A self-test runs before the user's library or instance directories exist.
    report = json.loads(run("--self-test"))
    assert report["ok"] and report["error"] is None
    assert "blank_draft_review" in report["passed"]
    assert "live_backup_restore" in report["passed"]
    assert "markdown_file_recovery" in report["passed"]
    assert "desktop_ui" in report["not_tested"]
    run("--self-test", "new", "unexpected draft", fail=True)
    # Filters must also work before the first library or instance directory exists.
    assert run("filter", "sort-lines", data=b"z\r\na\r\n\r\nc\nb") == b"a\r\nz\r\n\r\nb\nc"
    lines = "β\na  \nβ\n\na  \na  ".encode()
    unique = run("filter", "unique-lines", data=lines)
    assert unique == "β\na  \n\na  ".encode()
    assert run("filter", "sort-lines", data=unique) == "a  \nβ\n\na  ".encode()
    code = b"```md\r\n- [ ] example\r\n```\r\n"
    tasks = b"- [ ] test\r\n" + code + b"  1. [X] ship"
    assert run("filter", "toggle-tasks", data=tasks) == b"- [x] test\r\n" + code + b"  1. [ ] ship"
    assert run("filter", "sort-lines") == b""
    run("filter", "script", fail=True)
    run("filter", "sort-lines", data=b"line\n\xff", fail=True)
    run("filter", "unique-lines", data=b"a" * (8 * 1024 * 1024 + 1), fail=True)
    assert not list(home.rglob("library.db"))
    assert run("skill") == guide
    if os.name == "nt" and not (home / "library").is_dir():
        raise SystemExit("This binary does not honor DASHTEXT_TEST_HOME")
    inbox = home / "offline inbox"
    okf = ["okf", "--folder", str(inbox)]
    body = "β **text**  \r\n".encode()
    run(*okf, "capture", "--tag", "one,two", data=body, fail=True)
    pending = run(*okf, "pending")
    name = pending.decode().strip()
    assert UUID(name.removesuffix(".md")).version == 7 and not inbox.exists()
    assert not run("okf", "--folder", str(home), "pending")
    inbox.mkdir()
    assert run(*okf, "retry") == pending
    assert not run(*okf, "retry")
    assert (inbox / name).read_bytes() == b'---\ntype: Note\ntags: ["one,two"]\n---\n' + body
    assert run(*okf, "capture", "--offline", data=body).startswith(b"pending ")
    assert len(list(inbox.iterdir())) == 1
    run(*okf, "retry")
    assert len(list(inbox.iterdir())) == 2
    assert not list(home.rglob("library.db"))
    assert b"open" in run("markdown", "--help")
    run("markdown", "open", "--", str(home / "missing.md"), fail=True)
    note = home / "external.md"
    prefix = b"---\r\nunknown: true\r\n---\r\n# Same\r\nfirst\r\n"
    note.write_bytes(prefix + b"# Same\r\nsecond\r\n")
    outline = json.loads(run("markdown", "outline", str(note)))
    assert [s["line"] for s in outline["sections"]] == [4, 6]
    selection = [str(note), "--line", "6", "--revision", outline["revision"]]
    assert run("markdown", "read", *selection) == b"# Same\r\nsecond\r\n"
    change = ["markdown", "replace", *selection]
    preview = json.loads(run(*change, data=b"# Revised\nnew\n"))
    assert preview == {"applied": False, "before": "# Same\r\nsecond\r\n", "after": "# Revised\r\nnew\r\n"}
    assert note.read_bytes() == prefix + b"# Same\r\nsecond\r\n"
    result = json.loads(run(*change, "--apply", data=b"# Revised\nnew\n"))
    assert Path(result["snapshot"]).read_bytes() == prefix + b"# Same\r\nsecond\r\n"
    run(*change, "--apply", data=b"# stale", fail=True)
    assert note.read_bytes() == prefix + b"# Revised\r\nnew\r\n"
    assert not list(home.rglob("library.db"))
    path = home / ".agents/skills/dashtext/SKILL.md"
    for _ in range(2):
        run("skill", "install", *install_args)
        assert path.read_bytes() == guide
    path.write_bytes(b"custom")
    run("skill", "install", *install_args, fail=True)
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
    read("tags", "add", uid, "later", "RELEASE")
    read("tags", "remove", uid, "later")
    assert set(read("tags", "list")) == {"work/notes", "release"}
    run("append", f"dashtext://open/{uid}", data=b"other edit")
    run("edit", uid, "--if-hash", old["content_hash"], data=b"stale", fail=True)
    current = read("get", uid)
    assert current["content"].endswith("other edit")
    revised = b"updated  \n\n"
    saved = read("edit", uid, "--if-hash", current["content_hash"], data=revised)
    assert set(saved["tags"]) == {"work/notes", "release"}
    assert run("get", uid) == revised
    assert any(r["content"] == current["content"] for r in read("history", uid))

    # Race two independent writers using the same revision. Only one can commit.
    def replace(text):
        return subprocess.run(
            [binary, "edit", uid, "--if-hash", saved["content_hash"], "--json"],
            input=text, env=env, cwd=tmp, capture_output=True, timeout=10,
        )

    with ThreadPoolExecutor(max_workers=8) as pool:
        writes = list(pool.map(replace, (b"human", b"agent")))
        winner, = [i for i, result in enumerate(writes) if result.returncode == 0]
        loser = writes[1 - winner]
        assert loser.returncode == 1 and not loser.stdout and b"hash differs" in loser.stderr
        assert run("get", uid) == (b"human", b"agent")[winner]
        # All appenders should build on the latest committed text.
        lines = [f"line {i}".encode() for i in range(8)]
        list(pool.map(lambda line: run("append", uid, data=line), lines))
        assert sorted(run("get", uid).splitlines()[1:]) == lines

    # Kill a client halfway through supplying a replacement. Nothing is committed.
    before = read("get", uid)
    history = read("history", uid)
    with subprocess.Popen(
        [binary, "edit", uid, "--if-hash", before["content_hash"]],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        env=env, cwd=tmp,
    ) as proc:
        proc.stdin.write(b"partial draft" * 16384)
        proc.stdin.flush()
        proc.kill()
        proc.wait(timeout=10)
    assert read("get", uid) == before
    assert read("history", uid) == history
    # Plain export stays byte-exact. The sidecar removes only Dashtext's header.
    run("export", "plain", "--id", uid)
    run("export", "yaml", "--id", uid, "--frontmatter")
    plain = (home / "plain" / f"{uid}.md").read_bytes()
    annotated = home / "yaml" / f"{uid}.md"
    assert plain == before["content"].encode()
    assert annotated.read_bytes().startswith(b"---\n")
    assert annotated.read_bytes().endswith(b"---\n" + plain)
    env["XDG_DATA_HOME"] = str(home / "restored")
    if os.name == "nt":
        env["DASHTEXT_TEST_HOME"] = str(home / "restored")
    if sys.platform == "darwin":
        # ProjectDirs uses Application Support on macOS, ignoring XDG_DATA_HOME.
        (home / "restored").mkdir()
        env["HOME"] = str(home / "restored")
    run("import", "yaml")
    assert read("get", uid) == before
    annotated.write_bytes(annotated.read_bytes().replace(b"tags:", b"edited:", 1))
    run("import", "yaml", fail=True)
    assert read("get", uid) == before
    print("Agent workflow passed")
