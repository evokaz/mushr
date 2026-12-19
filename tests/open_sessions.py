"""Unix PTY regression test for restoring open worlds after quitting.

Build with cargo build before running python3 tests/open_sessions.py.
"""
import contextlib
import fcntl
import json
from pathlib import Path
import os
import pty
import select
import socket
import struct
import subprocess
import tempfile
import termios
import time


class Client:
    def __init__(self, home, address=None):
        self.master, self.slave = pty.openpty()
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 90, 0, 0))
        self.proc = subprocess.Popen(
            ["target/debug/mushr"] + ([address] if address else []),
            stdin=self.slave, stdout=self.slave, stderr=self.slave,
            env=dict(os.environ, HOME=home, XDG_CONFIG_HOME=home),
        )
        self.output = bytearray()

    def send(self, data):
        os.write(self.master, data)

    def wait_for(self, needle):
        deadline = time.monotonic() + 6
        while needle not in self.output and time.monotonic() < deadline:
            if select.select([self.master], [], [], .1)[0]:
                self.output.extend(os.read(self.master, 65536))
        assert needle in self.output, (needle, self.output[-500:])
        self.output.clear()

    def command(self, command):
        self.send(command.encode() + b"\r")

    def quit(self):
        self.send(b"\x03\x03")
        deadline = time.monotonic() + 6
        while self.proc.poll() is None and time.monotonic() < deadline:
            if select.select([self.master], [], [], .1)[0]:
                os.read(self.master, 65536)
        assert self.proc.poll() == 0

    def close(self):
        if self.proc.poll() is None:
            self.proc.kill()
            self.proc.wait()
        os.close(self.master)
        os.close(self.slave)


def wait_for_world_setting(home, world_id, enabled):
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        for path in Path(home).rglob("worlds.json"):
            try:
                worlds = json.loads(path.read_text())["data"]
                if any(w["id"] == world_id and w.get("auto_connect", False) == enabled for w in worlds):
                    return
            except (OSError, ValueError, KeyError):
                pass
        time.sleep(.05)
    raise AssertionError(f"World {world_id} did not save auto_connect={enabled}")


@contextlib.contextmanager
def client(home, address=None):
    instance = Client(home, address)
    try:
        yield instance
    finally:
        instance.close()


def listener():
    sock = socket.socket()
    sock.bind(("127.0.0.1", 0))
    sock.listen()
    sock.settimeout(6)
    return sock


with tempfile.TemporaryDirectory() as home, listener() as first, listener() as second:
    with client(home) as app:
        app.wait_for(b"Menu")
        app.send(b"\x1b")
        app.command(f"/world add First 127.0.0.1 {first.getsockname()[1]} plain auto-connect=on")
        app.wait_for(b"world added: first")
        app.command(f"/world add Second 127.0.0.1 {second.getsockname()[1]} plain")
        app.wait_for(b"world added: second")
        app.command("/world edit first auto-connect=off")
        wait_for_world_setting(home, "first", False)
        app.command("/world edit first auto-connect=on")
        wait_for_world_setting(home, "first", True)
        app.command("/connect first")
        with first.accept()[0] as first_session:
            first_session.sendall(b"First ready\r\n")
            app.wait_for(b"First ready")
            app.command("/connect second")
            with second.accept()[0] as second_session:
                second_session.sendall(b"Second ready\r\n")
                app.wait_for(b"Second ready")
                app.quit()
    with client(home) as app:
        with first.accept()[0] as first_session:
            app.wait_for(b"Disconnected")
            assert not select.select([second], [], [], .3)[0]
            app.command("/reconnect")
            with second.accept()[0] as second_session:
                second_session.sendall(b"Second manually connected\r\n")
                app.wait_for(b"Second manually connected")
                app.command("/switch 1")
                app.command("/disconnect")
                app.quit()
    with client(home) as app:
        app.wait_for(b"Disconnected")
        assert not select.select([first, second], [], [], .5)[0]
        app.command("/reconnect")
        with first.accept()[0] as first_session:
            first_session.sendall(b"First manually reconnected\r\n")
            app.wait_for(b"First manually reconnected")
            app.command("/close")
            app.quit()

with tempfile.TemporaryDirectory() as home, listener() as quick:
    address = f"127.0.0.1:{quick.getsockname()[1]}"
    with client(home, address) as app:
        with quick.accept()[0] as session:
            session.sendall(b"Quick ready\r\n")
            app.wait_for(b"Quick ready")
            app.quit()
    with client(home) as app:
        app.wait_for(b"Disconnected")
        assert not select.select([quick], [], [], .3)[0]
        app.command("/reconnect")
        with quick.accept()[0] as session:
            session.sendall(b"Quick reconnected\r\n")
            app.wait_for(b"Quick reconnected")
            app.command("/close")
            app.quit()
    with client(home) as app:
        app.wait_for(b"Menu")
        assert not select.select([quick], [], [], .3)[0]
        app.quit()
# Independent opt-ins open missing targets and reuse them on the next launch.
with tempfile.TemporaryDirectory() as home, listener() as first, listener() as second:
    with client(home) as app:
        app.wait_for(b"Menu")
        app.send(b"\x1b")
        app.command(f"/world add First 127.0.0.1 {first.getsockname()[1]} plain startup=on")
        app.wait_for(b"world added: first")
        app.command(f"/world add Second 127.0.0.1 {second.getsockname()[1]} plain")
        app.wait_for(b"world added: second")
        app.command("/character add second Hero Hero startup=on")
        app.wait_for(b"character added: second/hero")
        app.quit()
    for _ in range(2):
        with client(home) as app, first.accept()[0], second.accept()[0]:
            app.wait_for(b"Connected")
            assert not select.select([first, second], [], [], .3)[0]
            app.quit()
# Explicit launches reuse disconnected tabs and focus the requested profile.
with tempfile.TemporaryDirectory() as home, listener() as server:
    with client(home) as app:
        app.wait_for(b"Menu")
        app.send(b"\x1b")
        app.command(f"/world add Home 127.0.0.1 {server.getsockname()[1]} plain")
        app.wait_for(b"world added: home")
        app.command("/character add home Hero Hero")
        app.wait_for(b"character added: home/hero")
        app.quit()
    for target, active, count in [("Home", 0, 1), ("home.Hero", 1, 2), ("home", 0, 2), ("home.hero", 1, 2)]:
        with client(home, target) as app, server.accept()[0] as session:
            session.sendall(b"Requested profile ready\r\n")
            app.wait_for(b"Requested profile ready")
            assert not select.select([server], [], [], .2)[0]
            state = json.loads(next(Path(home).rglob("open-sessions.json")).read_text())["data"]
            assert state["active"] == active and len(state["sessions"]) == count, state
            app.command("/disconnect")
            app.wait_for(b"Disconnected")
            app.quit()
    with client(home, "home.missing") as app:
        app.wait_for(b"Unknown world or character")
        assert not select.select([server], [], [], .2)[0]
        app.quit()
print("open sessions restored")
