"""Run with 64-bit Windows Python and a fresh tools/package-windows.py output directory.

    py -3 tools/test-windows-shell.py path/to/package

Only use binaries supporting DASHTEXT_TEST_HOME. Explorer is absent, so a
private window acknowledges tray requests. Registration uses RegisterHotKey.
Tray and hotkey callbacks are posted directly, never via global input.
"""
import ctypes as c
from ctypes import wintypes as w
from contextlib import contextmanager, closing
import json
import msvcrt
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import uuid

u = c.WinDLL("user32", use_last_error=True)
k = c.WinDLL("kernel32", use_last_error=True)
u.CreateDesktopW.restype = w.HANDLE
u.GetThreadDesktop.restype = w.HANDLE
TRAY = 0x8001
CAPTURE = "Quick Capture"
INBOX = "Dashtext"


class Startup(c.Structure):
    _fields_ = [
        ("size", w.DWORD), ("reserved", w.LPWSTR), ("desktop", w.LPWSTR),
        ("title", w.LPWSTR), ("geometry", w.DWORD * 7), ("flags", w.DWORD),
        ("show", w.WORD), ("length", w.WORD), ("data", w.LPVOID),
        ("stdin", w.HANDLE), ("stdout", w.HANDLE), ("stderr", w.HANDLE),
    ]


class Process(c.Structure):
    _fields_ = [("handle", w.HANDLE), ("thread", w.HANDLE),
                ("pid", w.DWORD), ("tid", w.DWORD)]

    def wait(self, ms=10000):
        if k.WaitForSingleObject(w.HANDLE(self.handle), ms) != 0:
            raise TimeoutError("process did not exit")
        code = w.DWORD()
        check(k.GetExitCodeProcess(w.HANDLE(self.handle), c.byref(code)))
        if code.value:
            raise RuntimeError(f"exit {code.value:#x}")

    def windows(self):
        result = {}

        @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
        def visit(hwnd, _):
            pid = w.DWORD()
            h = w.HWND(hwnd)
            u.GetWindowThreadProcessId(h, c.byref(pid))
            if pid.value == self.pid:
                title, cls = c.create_unicode_buffer(256), c.create_unicode_buffer(128)
                u.GetWindowTextW(h, title, len(title))
                u.GetClassNameW(h, cls, len(cls))
                result[hwnd] = (cls.value, title.value, bool(u.IsWindowVisible(h)))
            return True

        c.set_last_error(0)
        if not u.EnumDesktopWindows(desktop, visit, 0) and c.get_last_error():
            raise c.WinError(c.get_last_error())
        return result

    def until(self, predicate):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            if k.WaitForSingleObject(w.HANDLE(self.handle), 0) == 0:
                self.wait()
                raise RuntimeError("unexpected exit")
            windows = self.windows()
            match = predicate(windows)
            if match:
                return match
            time.sleep(.05)
        raise TimeoutError(windows)

    def find(self, title=None, cls=None, visible=True):
        def match(windows):
            for hwnd, (kind, text, shown) in windows.items():
                if cls is not None and kind != cls:
                    continue
                if shown == visible and (title is None or text == title):
                    return hwnd
            return None

        return self.until(match)

    def close(self, title):
        hwnd = self.find(title)
        report_geometry(hwnd, title)
        post(hwnd, 0x10)
        self.until(lambda ws: hwnd not in ws)
        print("closed", title, flush=True)


def check(ok):
    if not ok:
        raise c.WinError(c.get_last_error())


def report_geometry(hwnd, title):
    # Record the DPI actually observed on the private desktop. The process
    # may see virtualized coordinates, so only require a nonempty client.
    handle = w.HWND(hwnd)
    rect = w.RECT()
    check(u.GetClientRect(handle, c.byref(rect)))
    dpi = u.GetDpiForWindow(handle)
    if not dpi or rect.right <= 0 or rect.bottom <= 0:
        raise RuntimeError(f"{title} has no usable client area or DPI")
    print(f"{title} client={rect.right}x{rect.bottom} dpi={dpi}", flush=True)


def post(hwnd, msg, wp=0, lp=0):
    check(u.PostMessageW(w.HWND(hwnd), msg, w.WPARAM(wp), w.LPARAM(lp)))


@contextmanager
def launch(*args):
    log = home / "output.log"
    with log.open("wb") as output, open(os.devnull, "rb") as null:
        si = Startup(c.sizeof(Startup), None, name)
        si.flags = 0x100  # STARTF_USESTDHANDLES
        si.stdin = msvcrt.get_osfhandle(null.fileno())
        si.stdout = si.stderr = msvcrt.get_osfhandle(output.fileno())
        for handle in (si.stdin, si.stdout):
            os.set_handle_inheritable(handle, True)
        proc = Process()
        cmd = c.create_unicode_buffer(subprocess.list2cmdline(args))
        check(k.CreateProcessW(str(args[0]), cmd, None, None, True, 0x08000000,
                               None, str(home), c.byref(si), c.byref(proc)))
        k.CloseHandle(w.HANDLE(proc.thread))
        handle = w.HANDLE(proc.handle)
        try:
            yield proc
        finally:
            if k.WaitForSingleObject(handle, 0) == 258:
                k.TerminateProcess(handle, 1)
                k.WaitForSingleObject(handle, 5000)
            k.CloseHandle(handle)
            print(log.read_bytes().decode("utf-8", errors="replace"))


# Explorer is absent on a private desktop. Acknowledge Shell_NotifyIcon's
# WM_COPYDATA requests there, leaving the app's popup and message loop intact.
def taskbar(ready, handles):
    check(u.SetThreadDesktop(desktop))
    callback = c.WINFUNCTYPE(w.LPARAM, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
    u.DefWindowProcW.restype = w.LPARAM
    u.DefWindowProcW.argtypes = callback._argtypes_

    @callback
    def receive(hwnd, msg, wp, lp):
        if msg == 0x4a:
            notifications.append(wp)
            return 1
        if msg == 2:  # WM_DESTROY
            u.PostQuitMessage(0)
        return u.DefWindowProcW(hwnd, msg, wp, lp)

    class Class(c.Structure):
        _fields_ = [("style", w.UINT), ("proc", callback), ("extra", c.c_int * 2),
                    ("handles", w.HANDLE * 5), ("name", w.LPCWSTR)]

    wc = Class()
    wc.proc = receive
    wc.name = "Shell_TrayWnd"
    k.GetModuleHandleW.restype = w.HANDLE
    wc.handles[0] = k.GetModuleHandleW(None)
    check(u.RegisterClassW(c.byref(wc)))
    u.CreateWindowExW.restype = w.HWND
    hwnd = u.CreateWindowExW(0, wc.name, "", 0, 0, 0, 0, 0, None, None,
                             w.HANDLE(wc.handles[0]), None)
    check(hwnd)
    handles.append(hwnd)
    ready.set()
    msg = w.MSG()
    while u.GetMessageW(c.byref(msg), None, 0, 0) > 0:
        u.DispatchMessageW(c.byref(msg))



@contextmanager
def tray_host():
    ready, handles = threading.Event(), []
    thread = threading.Thread(target=taskbar, args=(ready, handles), daemon=True)
    thread.start()
    if not ready.wait(5):
        raise TimeoutError("test taskbar")
    try:
        yield
    finally:
        post(handles[0], 0x10)
        thread.join(5)
        if thread.is_alive():
            raise TimeoutError("test taskbar shutdown")


def menu(app, shell, index):
    # Version 4 tray callback, icon ID 1, WM_CONTEXTMENU at (100,100).
    post(shell, TRAY, 0x640064, 0x1007b)
    popup = app.find(cls="#32768")
    report_geometry(popup, f"tray menu item {index}")
    # Only the isolated app's TrackPopupMenu loop gets Down and Return.
    for key in [0x28] * (index + 1) + [13]:
        post(shell, 0x100, key, 1)
    if index == 2:
        app.wait()
    else:
        app.until(lambda ws: popup not in ws or not ws[popup][2])


def available(mods, key):
    if u.RegisterHotKey(None, 1, mods, key):
        check(u.UnregisterHotKey(None, 1))
        return True
    if c.get_last_error() != 1409:  # ERROR_HOTKEY_ALREADY_REGISTERED
        raise c.WinError(c.get_last_error())
    return False


def exercise(exe, binding, collision):
    mods, key = [(3, 0x44), (6, 0x79)][binding - 1]
    print(f"binding={binding} collision={collision}", flush=True)
    with closing(sqlite3.connect(home / "library.db")) as conn:
        prefs = dict(resident=True, capture_shortcut=binding, disable_backups=True)
        conn.execute("INSERT OR REPLACE INTO settings VALUES ('preferences', ?)",
                     (json.dumps(prefs),))
        conn.commit()
    notifications.clear()
    if not available(mods, key):
        raise RuntimeError("shortcut unavailable before test")
    if collision:
        check(u.RegisterHotKey(None, 2, mods, key))
    try:
        with launch(exe) as app:
            shell = app.find(INBOX, "Static", False)
            app.close(INBOX)
            if available(mods, key):
                raise RuntimeError("expected occupied shortcut")
            if not collision:
                # Registration is real. Deliver WM_HOTKEY only to the owner.
                post(shell, 0x312, key, (key << 16) | mods)
                app.close(CAPTURE)
            for event in (0x400, 0x401):  # NIN_SELECT and NIN_KEYSELECT
                post(shell, TRAY, 0, (1 << 16) | event)
                app.close(CAPTURE)
            menu(app, shell, 0)
            app.close(CAPTURE)
            menu(app, shell, 1)
            app.close(INBOX)
            menu(app, shell, 2)
        if len(notifications) < 3:
            raise RuntimeError("missing tray requests")
        # Check the logging target because the warning itself is localized.
        warned = b"dashtext::windows_shell]" in (home / "output.log").read_bytes()
        if warned != collision:
            raise RuntimeError("unexpected shell warning state")
    finally:
        if collision:
            check(u.UnregisterHotKey(None, 2))
    if not available(mods, key):
        raise RuntimeError("shortcut still taken after Quit")


def smoke(package):
    with launch(package / "dashtext.exe", "list") as cli:
        cli.wait()
    if not (home / "library.db").exists():
        raise RuntimeError("missing disposable library")
    with tray_host():
        for binding in (1, 2):
            for collision in (False, True):
                exercise(package / "DashtextDesktop.exe", binding, collision)

    # The persisted resident preference must not strand an invisible process
    # when there is no taskbar to accept the icon.
    with launch(package / "DashtextDesktop.exe") as app:
        app.find(INBOX, "Static", False)
        post(app.find(INBOX), 0x10)
        app.wait()
    if b"dashtext::windows_shell]" not in (home / "output.log").read_bytes():
        raise RuntimeError("missing tray failure warning")
    print("Windows shell smoke passed")


notifications = []


if __name__ == "__main__":
    name = "DashtextTest" + uuid.uuid4().hex
    original = w.HANDLE(u.GetThreadDesktop(k.GetCurrentThreadId()))
    desktop = w.HANDLE(u.CreateDesktopW(name, None, None, 0, 0x1ff, None))
    check(desktop)
    try:
        check(u.SetThreadDesktop(desktop))
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            for key in ("DASHTEXT_TEST_HOME", "HOME", "USERPROFILE", "APPDATA",
                        "LOCALAPPDATA", "TEMP", "TMP"):
                os.environ[key] = str(home)
            os.environ.update(DASHTEXT_SYNC_OFF="1", RUST_LOG="warn")
            smoke(Path(sys.argv[1]).resolve())
    finally:
        check(u.SetThreadDesktop(original))
        check(u.CloseDesktop(desktop))
