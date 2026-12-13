"""Exercise real toolbar popups on a private Xvfb display. See Justfile."""

import contextlib
import http.server
import json
import os
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from zipfile import ZipFile

from Xlib import XK, X, display
from Xlib.ext import xtest

BIN = Path(os.environ.get("DASHTEXT_BIN", "target/release-fast/dashtext")).resolve()


def wait_for(check, description):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for {description}")


@contextlib.contextmanager
def run(env, *args):
    with subprocess.Popen(
        args,
        env=env,
        start_new_session=True,
        stderr=subprocess.PIPE if args[0] == BIN else subprocess.DEVNULL,
    ) as process:
        try:
            if (
                process.stderr
                and b"127.0.0.1:38471/api/drafts" not in process.stderr.readline()
            ):
                raise RuntimeError(
                    "Cannot start isolated receiver. Is port 38471 occupied?"
                )
            yield process
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(5)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)


class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(b"""<title>Article title | Site</title><meta property="og:title" content="  Article title  ">
        <link rel="canonical" href="/canonical"><p>Unselected</p><b>Selection &beta;</b>
        <script>getSelection().selectAllChildren(document.querySelector('b')); onkeydown = e => e.key === 'x' && getSelection().removeAllRanges()</script>""")

    def log_message(self, *args):
        pass


@contextlib.contextmanager
def install_firefox(port, extension):
    # Firefox's built-in Marionette protocol installs an unsigned temporary add-on.
    def connect():
        try:
            return socket.create_connection(("127.0.0.1", port), timeout=10)
        except ConnectionRefusedError:
            return None

    with wait_for(connect, "Marionette") as sock, sock.makefile("rb") as stream:

        def receive():
            size = b""
            while (char := stream.read(1)) != b":":
                if not char:
                    raise EOFError("Firefox disconnected")
                size += char
            return json.loads(stream.read(int(size)))

        receive()
        for number, (command, args) in enumerate(
            [
                ("WebDriver:NewSession", {"capabilities": {}}),
                ("Addon:Install", {"path": str(extension), "temporary": True}),
            ]
        ):
            data = json.dumps([0, number, command, args]).encode()
            sock.sendall(str(len(data)).encode() + b":" + data)
            reply = receive()
            if reply[2]:
                raise RuntimeError(reply[2])
        yield


def test(browser, home, url):
    print(f"Testing {browser}", flush=True)
    env = {
        "HOME": str(home),
        "PATH": os.environ["PATH"],
        "DISPLAY": os.environ["DISPLAY"],
        "XAUTHORITY": os.environ["XAUTHORITY"],
        "DASHTEXT_SYNC_OFF": "1",
        "XDG_DATA_HOME": str(home / "data"),
        "XDG_CONFIG_HOME": str(home / "config"),
        "XDG_RUNTIME_DIR": str(home / "run"),
        "MOZ_ENABLE_WAYLAND": "0",
        "GDK_SCALE": "1",
        "GDK_DPI_SCALE": "1",
    }
    (home / "run").mkdir(mode=0o700)
    token = subprocess.check_output(
        [BIN, "api", "create", browser], env=env, text=True
    ).strip()
    extension = home / "extension"
    # Exercise the actual upload payload. Only the temporary extracted copy
    # receives the test shortcut and form driver below.
    output = home / "dist"
    subprocess.run(["tools/package-browser", output], check=True)
    channel = "chrome" if browser == "chromium" else "firefox"
    package, = output.glob(f"*-{channel}.zip")
    with ZipFile(package) as archive:
        archive.extractall(extension)
    manifest = extension / "manifest.json"
    config = json.loads(manifest.read_text())
    assert ("browser_specific_settings" in config) == (browser == "firefox")
    if browser == "chromium":
        config["commands"] = {
            "_execute_action": {"suggested_key": {"default": "Alt+Shift+Y"}}
        }
        manifest.write_text(json.dumps(config))
    html = extension / "popup.html"
    html.write_text(
        html.read_text().replace("</body>", '<script src="drive.js"></script></body>')
    )
    (extension / "drive.js").write_text(
        f"const secret = {json.dumps(token)};\n"
        + Path("resources/browser/tests/drive.js").read_text()
    )
    profile = home / "profile"
    profile.mkdir()
    if browser == "chromium":
        args = [
            "chromium",
            "--ozone-platform=x11",
            f"--user-data-dir={profile}",
            f"--load-extension={extension}",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-sync",
            "--password-store=basic",
            url,
        ]
    else:
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        prefs = {
            "layout.css.devPixelsPerPx": "1.0",
            "marionette.port": port,
            "browser.shell.checkDefaultBrowser": False,
            "browser.startup.firstrunSkipsHomepage": True,
            "browser.aboutwelcome.enabled": False,
            "datareporting.policy.dataSubmissionPolicyBypassNotification": True,
        }
        (profile / "user.js").write_text(
            "".join(
                f'user_pref("{key}", {json.dumps(value)});\n'
                for key, value in prefs.items()
            )
        )
        args = ["firefox", "-no-remote", "-profile", profile, "-marionette", url]
    with (
        run(env, BIN, "api", "serve") as receiver,
        run(env, *args) as app,
        contextlib.ExitStack() as stack,
        contextlib.closing(display.Display()) as screen,
        contextlib.closing(sqlite3.connect(home / "data/dashtext/library.db")) as db,
    ):
        if browser == "firefox":
            stack.enter_context(install_firefox(port, extension))

        def window():
            if receiver.poll() is not None or app.poll() is not None:
                raise RuntimeError("Receiver or browser exited")
            for win in screen.screen().root.query_tree().children:
                if (
                    win.get_attributes().map_state == X.IsViewable
                    and "Article title"
                    in (
                        win.get_full_text_property(screen.intern_atom("_NET_WM_NAME"))
                        or ""
                    )
                ):
                    return win

        win = wait_for(window, "article")
        time.sleep(1)

        def keys(*names):
            codes = [
                screen.keysym_to_keycode(XK.string_to_keysym(name)) for name in names
            ]
            for code in codes:
                xtest.fake_input(screen, X.KeyPress, code)
            for code in reversed(codes):
                xtest.fake_input(screen, X.KeyRelease, code)
            screen.sync()

        for count in (1, 2):
            win.set_input_focus(X.RevertToParent, X.CurrentTime)
            screen.sync()
            if count == 2:
                keys("Escape")
                time.sleep(0.3)
                keys("x")
                time.sleep(0.6)
            if browser == "chromium":
                keys("Alt_L", "Shift_L", "y")
            else:
                # Firefox's Extensions menu and its only installed add-on.
                bounds = win.get_geometry()
                right = bounds.x + bounds.width
                for x, y in [
                    (right - 56, bounds.y + 64),
                    (right - 230, bounds.y + 155),
                ]:
                    xtest.fake_input(screen, X.MotionNotify, x=x, y=y)
                    xtest.fake_input(screen, X.ButtonPress, 1)
                    xtest.fake_input(screen, X.ButtonRelease, 1)
                    screen.sync()
                    time.sleep(0.45)
            time.sleep(0.5)
            wait_for(
                lambda count=count: (
                    db.execute("SELECT count(*) FROM drafts").fetchone()[0] == count
                ),
                f"{browser} capture {count}",
            )
            print(f"{browser} capture {count} saved", flush=True)
        rows = db.execute(
            "SELECT content,source,source_url,flagged FROM drafts ORDER BY rowid"
        ).fetchall()
        assert rows == [
            ("Article title\n\nSelection β", browser, url.split("&utm_source")[0], 1),
            ("Article title", browser, None, 0),
        ], rows
        assert db.execute("SELECT tag FROM draft_tags ORDER BY tag").fetchall() == [
            ("reading",),
            ("web",),
        ]


if __name__ == "__main__":
    # Direct invocations must also isolate synthetic input from the real desktop.
    if sys.argv[1:] != ["--inside-xvfb"]:
        os.execvp(
            "xvfb-run",
            [
                "xvfb-run",
                "-a",
                "-s",
                "-screen 0 1280x900x24",
                sys.executable,
                __file__,
                "--inside-xvfb",
            ],
        )
    with http.server.HTTPServer(("127.0.0.1", 0), Page) as fixture:
        threading.Thread(target=fixture.serve_forever, daemon=True).start()
        for name in ("chromium", "firefox"):
            with tempfile.TemporaryDirectory() as directory:
                test(
                    name,
                    Path(directory),
                    f"http://localhost:{fixture.server_port}/article?read=1&utm_source=example",
                )
