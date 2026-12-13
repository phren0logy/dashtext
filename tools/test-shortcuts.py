"""Exercise the real portal client with a private D-Bus service and disposable socket."""
import fcntl
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile

import dbus
from dbus.mainloop.glib import DBusGMainLoop
import dbus.service
from gi.repository import GLib

PORTAL = "org.freedesktop.portal.GlobalShortcuts"
ROOT = "/org/freedesktop/portal/desktop"


class Object(dbus.service.Object):
    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {"version": dbus.UInt32(2)} if interface == PORTAL else {}


class Request(Object):
    @dbus.service.signal("org.freedesktop.portal.Request", signature="ua{sv}")
    def Response(self, code, results):
        pass


class Session(Object):
    @dbus.service.signal("org.freedesktop.portal.Session", signature="a{sv}")
    def Closed(self, data):
        pass


class Portal(Object):
    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, interface, prop):
        assert (interface, prop) == (PORTAL, "version")
        return dbus.UInt32(2)

    def answer(self, sender, options, results):
        path = f"{ROOT}/request/{sender[1:].replace('.', '_')}/{options['handle_token']}"
        request = Request(self.connection, path)
        GLib.idle_add(request.Response, 0, results)
        return path

    @dbus.service.method(PORTAL, in_signature="a{sv}", out_signature="o", sender_keyword="sender")
    def CreateSession(self, options, sender=None):
        self.path = f"{ROOT}/session/{sender[1:].replace('.', '_')}/{options['session_handle_token']}"
        self.session = Session(self.connection, self.path)
        return self.answer(sender, options, {"session_handle": self.path})

    @dbus.service.method(PORTAL, in_signature="oa(sa{sv})sa{sv}", out_signature="o", sender_keyword="sender")
    def BindShortcuts(self, session, shortcuts, parent, options, sender=None):
        assert session == self.path
        assert [name for name, _ in shortcuts] == ["capture", "inbox"]
        items = [(name, dict(props, trigger_description="Test")) for name, props in shortcuts]
        GLib.timeout_add(100, self.activate)
        return self.answer(sender, options, {"shortcuts": dbus.Array(items, signature="(sa{sv})")})

    @dbus.service.signal(PORTAL, signature="osta{sv}")
    def Activated(self, session, action, timestamp, options):
        pass

    def activate(self):
        self.Activated("/other", "capture", 1, {})
        self.Activated(self.path, "unsupported", 2, {})
        self.Activated(self.path, "capture", 3, {})
        self.Activated(self.path, "inbox", 4, {})


def test(binary, home):
    DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    name = dbus.service.BusName("org.freedesktop.portal.Desktop", bus, do_not_queue=True)
    service = Portal(name, ROOT)
    def registered():
        with (home / "dashtext/dashtext.shortcuts").open() as marker:
            try:
                fcntl.flock(marker, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                return True
            return False

    states = []
    events = []
    loop = GLib.MainLoop()
    with socket.socket(socket.AF_UNIX) as listener:
        (home / "dashtext").mkdir()
        listener.bind(str(home / "dashtext/dashtext.sock"))
        listener.listen()

        def receive(*_):
            with listener.accept()[0] as client:
                client.settimeout(1)
                events.append(client.recv(128).strip())
                client.sendall(b"ok\n")
            states.append(registered())
            if len(events) == 2:
                GLib.timeout_add(100, service.session.Closed, {})
            return True

        GLib.io_add_watch(listener, GLib.PRIORITY_DEFAULT, GLib.IO_IN, receive)
        env = {key: os.environ[key] for key in ("PATH", "DBUS_SESSION_BUS_ADDRESS")}
        env.update(DASHTEXT_SYNC_OFF="1", HOME=str(home), XDG_DATA_HOME=str(home / "data"), XDG_RUNTIME_DIR=str(home))
        process = subprocess.Popen([binary, "shortcuts"], env=env)
        GLib.timeout_add(10000, loop.quit)
        GLib.timeout_add(50, lambda: True if process.poll() is None else loop.quit())
        try:
            loop.run()
            assert process.poll() == 0 and sorted(events) == [b"capture", b"inbox"], events
            assert states == [True, True] and not registered(), states
        finally:
            if process.poll() is None:
                process.kill()
            process.wait()


if __name__ == "__main__":
    if len(sys.argv) == 2:
        os.execvp("dbus-run-session", ["dbus-run-session", "--", sys.executable, __file__, sys.argv[1], "isolated"])
    with tempfile.TemporaryDirectory() as root:
        test(Path(sys.argv[1]).resolve(), Path(root))
    print("Portal session, activation filtering and shutdown passed")
