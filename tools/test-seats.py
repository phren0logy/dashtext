#!/usr/bin/env python3
"""Add and remove Wayland seats while Dashtext runs.

tools/test-wayland starts this inside its disposable Sway session. Sway can't
remove a configured seat, but it creates and destroys real ones through
ext-transient-seat-v1. This speaks that protocol and the virtual keyboard and
pointer ones directly, because wtype can't choose a seat.
"""

import json
import os
from pathlib import Path
import socket
import sqlite3
import struct
import subprocess
import sys
import tempfile
import time

KEYMAP = b"""xkb_keymap {
xkb_keycodes { include "evdev+aliases(qwerty)" };
xkb_types { include "complete" };
xkb_compat { include "complete" };
xkb_symbols { include "pc+us+inet(evdev)" };
};\0"""
# Linux input event codes.
KEYS = {c: code + i for code, row in ((16, "qwertyuiop"), (30, "asdfghjkl"), (44, "zxcvbnm"))
        for i, c in enumerate(row)}
CTRL, LEFT_BUTTON = 29, 0x110
# Beside the first line of the editor, left and right of its text.
LINE_START, LINE_END = (600, 145), (1000, 145)


class Seats:
    """A small Wayland client that owns transient seats and virtual input devices."""

    def __init__(self):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))
        self.last_id, self.buffer = 2, b""
        self.globals, self.names, self.bound = {}, {}, {}
        self.transient, self.keyboards, self.pointers, self.ready = {}, {}, {}, {}
        self.request(1, 1, struct.pack("=I", 2))
        self.sync()
        self.seat_manager = self.bind_one("ext_transient_seat_manager_v1")
        self.keyboard_manager = self.bind_one("zwp_virtual_keyboard_manager_v1")
        self.pointer_manager = self.bind_one("zwlr_virtual_pointer_manager_v1")
        self.sync()

    def new_id(self):
        self.last_id += 1
        return self.last_id

    def request(self, target, opcode, body=b"", fds=()):
        message = struct.pack("=II", target, (len(body) + 8) << 16 | opcode) + body
        socket.send_fds(self.socket, [message], fds)

    def bind(self, name, interface):
        text = interface.encode() + b"\0"
        text += b"\0" * (-len(text) % 4)
        new = self.new_id()
        version = 2 if interface == "wl_seat" else 1
        self.request(2, 0, struct.pack("=II", name, len(interface) + 1) + text + struct.pack("=II", version, new))
        return new

    def bind_one(self, interface):
        return self.bind(next(n for n, i in self.globals.items() if i == interface), interface)

    def sync(self):
        """Handle every event the compositor sends before it answers."""
        callback = self.new_id()
        self.request(1, 0, struct.pack("=I", callback))
        while True:
            while len(self.buffer) >= 8:
                target, header = struct.unpack_from("=II", self.buffer)
                size, opcode = header >> 16, header & 0xffff
                if len(self.buffer) < size:
                    break
                body, self.buffer = self.buffer[8:size], self.buffer[size:]
                if target == callback:
                    return
                self.event(target, opcode, body)
            data = self.socket.recv(65536)
            if not data:
                sys.exit("Sway closed the test connection")
            self.buffer += data

    def event(self, target, opcode, body):
        def text(at):
            size, = struct.unpack_from("=I", body, at)
            return body[at + 4:at + 3 + size].decode()

        if target == 1 and opcode == 0:
            sys.exit(f"Wayland error: {text(8)}")
        elif target == 2 and opcode == 0:
            name, = struct.unpack_from("=I", body)
            self.globals[name] = text(4)
            if text(4) == "wl_seat":
                self.bound[self.bind(name, "wl_seat")] = name
        elif target == 2 and opcode == 1:
            self.globals.pop(struct.unpack("=I", body)[0], None)
        elif target in self.bound and opcode == 1:
            self.names[text(0)] = target
        elif target in self.ready:
            if opcode != 0:
                sys.exit("Sway denied a transient seat")
            self.ready[target] = struct.unpack("=I", body)[0]

    def add(self, expected):
        """Create a seat. Sway numbers their names from transient-0."""
        new = self.new_id()
        self.ready[new] = None
        self.request(self.seat_manager, 0, struct.pack("=I", new))
        self.sync()
        self.sync()
        name = next(n for n, seat in self.names.items() if self.bound[seat] == self.ready[new])
        assert name == expected, name
        self.transient[name] = new

    def remove(self, name):
        """Destroy a seat, then check that the compositor withdrew it."""
        # Sway 1.12 crashes on exit if a pointer outlives its seat. Unplugging it
        # sends no button release, and the seat keeps its keyboard until it goes.
        self.destroy(self.pointers, name, 8)
        seat_global = self.bound[self.names.pop(name)]
        self.request(self.transient.pop(name), 0)
        self.sync()
        assert seat_global not in self.globals, f"{name} is still advertised"
        self.destroy(self.keyboards, name, 3)

    def destroy(self, devices, name, opcode):
        if name in devices:
            self.request(devices.pop(name), opcode)
            self.sync()

    def close(self):
        for name in self.names:
            self.destroy(self.keyboards, name, 3)
            self.destroy(self.pointers, name, 8)
        self.socket.close()

    def plug(self, name):
        new = self.new_id()
        self.request(self.keyboard_manager, 0, struct.pack("=II", self.names[name], new))
        with tempfile.TemporaryFile() as keymap:
            keymap.write(KEYMAP)
            keymap.flush()
            self.request(new, 0, struct.pack("=II", 1, len(KEYMAP)), [keymap.fileno()])
        self.keyboards[name] = new
        self.sync()
        time.sleep(.3)

    def unplug(self, name):
        self.request(self.keyboards.pop(name), 3)
        self.sync()
        time.sleep(.3)

    def key(self, name, key, down):
        milliseconds = time.monotonic_ns() // 1_000_000 & 0xffffffff
        self.request(self.keyboards[name], 1, struct.pack("=III", milliseconds, key, down))

    def type(self, name, text):
        for character in text:
            for down in (1, 0):
                self.key(name, KEYS[character], down)
                time.sleep(.02)
        self.sync()

    def save(self, name):
        self.key(name, CTRL, 1)
        self.request(self.keyboards[name], 2, struct.pack("=IIII", 4, 0, 0, 0))
        time.sleep(.05)
        self.type(name, "s")
        self.key(name, CTRL, 0)
        self.request(self.keyboards[name], 2, struct.pack("=IIII", 0, 0, 0, 0))
        self.sync()
        time.sleep(.7)

    def move(self, name, x, y):
        """Point at a position in the 1100 by 720 output."""
        if name not in self.pointers:
            self.pointers[name] = self.new_id()
            self.request(self.pointer_manager, 0, struct.pack("=II", self.names[name], self.pointers[name]))
            self.sync()
            time.sleep(.3)
        # The second motion follows the first one's enter.
        for offset in (1, 0):
            self.request(self.pointers[name], 1, struct.pack("=IIIII", 0, x + offset, y, 1100, 720))
            self.request(self.pointers[name], 4)
            time.sleep(.1)
        self.sync()

    def button(self, name, down):
        self.request(self.pointers[name], 2, struct.pack("=III", 0, LEFT_BUTTON, down))
        self.request(self.pointers[name], 4)
        self.sync()
        time.sleep(.1)


class App:
    def __init__(self, binary, session_seat):
        log = open(Path(os.environ["HOME"]) / "app.log", "ab")
        self.process = subprocess.Popen([binary, "open"], stdout=log, stderr=log,
                                        env={**os.environ, "XDG_SEAT": session_seat})
        for _ in range(100):
            assert self.process.poll() is None, "Dashtext exited"
            tree = subprocess.check_output(["swaymsg", "-t", "get_tree", "-r"], text=True)
            if '"app.dashtext.Dashtext"' in tree:
                break
            time.sleep(.1)
        else:
            sys.exit("Drafts window did not appear")
        time.sleep(1)

    def text(self):
        assert self.process.poll() is None, "Dashtext exited"
        database = Path(os.environ["XDG_DATA_HOME"]) / "dashtext/library.db"
        with sqlite3.connect(f"file:{database}?mode=ro", uri=True, timeout=3) as library:
            rows = library.execute("SELECT content FROM drafts").fetchall()
        assert len(rows) <= 1, rows
        return rows[0][0] if rows else ""

    def expect(self, expected):
        actual = self.text()
        assert actual == expected, f"expected {expected!r}, got {actual!r}"


def removed(seats, binary):
    """The selected seat goes away with a key and a button held down."""
    seats.plug("seat0")
    seats.add("transient-0")
    seats.plug("transient-0")
    app = App(binary, "transient-0")
    seats.type("transient-0", "one")
    seats.save("transient-0")
    app.expect("one")
    # Hold a button and a key until it repeats, then take their seat away.
    # Neither is ever released.
    seats.move("transient-0", *LINE_END)
    seats.button("transient-0", 1)
    seats.key("transient-0", KEYS["k"], 1)
    time.sleep(1.2)
    seats.remove("transient-0")
    time.sleep(1.5)
    held = app.text()
    assert held.startswith("onekk") and set(held[3:]) == {"k"}, held
    time.sleep(1)
    app.expect(held)
    # Moving the other pointer must not extend a selection, or this replaces it.
    seats.move("seat0", *LINE_START)
    seats.type("seat0", "two")
    seats.save("seat0")
    app.expect(held + "two")
    seats.button("seat0", 1)
    seats.button("seat0", 0)
    seats.type("seat0", "zero")
    seats.save("seat0")
    app.expect("zero" + held + "two")
    return app


def preferred_added(seats, binary):
    """The session's seat arrives late, loses its keyboard, gets it back and goes away."""
    seats.plug("seat0")
    app = App(binary, "transient-1")
    seats.type("seat0", "a")
    # An unrelated seat changes nothing.
    seats.add("transient-0")
    seats.plug("transient-0")
    seats.type("transient-0", "x")
    seats.type("seat0", "b")
    seats.save("seat0")
    app.expect("ab")
    # Switch away from a seat that is still there, while its key repeats.
    seats.add("transient-1")
    seats.key("seat0", KEYS["k"], 1)
    time.sleep(1.2)
    seats.plug("transient-1")
    time.sleep(1)
    held = app.text()
    assert held.startswith("abkk") and set(held[2:]) == {"k"}, held
    time.sleep(1)
    app.expect(held)
    seats.key("seat0", KEYS["k"], 0)
    seats.type("transient-1", "c")
    seats.type("seat0", "x")
    seats.save("transient-1")
    app.expect(held + "c")
    seats.unplug("transient-1")
    seats.type("seat0", "d")
    seats.save("seat0")
    app.expect(held + "cd")
    seats.plug("transient-1")
    seats.type("transient-1", "e")
    seats.type("seat0", "x")
    seats.save("transient-1")
    app.expect(held + "cde")
    seats.remove("transient-1")
    time.sleep(.3)
    seats.remove("transient-0")
    time.sleep(.3)
    seats.type("seat0", "f")
    seats.save("seat0")
    app.expect(held + "cdef")
    return app


def main():
    scenario = {"--seat-removed": removed, "--seat-returns": preferred_added}[sys.argv[2]]
    seats = Seats()
    try:
        app = scenario(seats, sys.argv[1])
    finally:
        seats.close()
    app.process.terminate()
    app.process.wait(10)
    print(f"Input followed the seats ({sys.argv[2]})")


if __name__ == "__main__":
    main()
