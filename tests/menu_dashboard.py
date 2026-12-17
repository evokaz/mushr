"""Unix PTY regression test for the F2 dashboard. Run after cargo build."""

import fcntl
import os
import pty
import re
import select
import struct
import subprocess
import tempfile
import termios
import time


def wait_for(*labels):
    output = bytearray()
    plain = b""
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        if select.select([master], [], [], 0.1)[0]:
            output.extend(os.read(master, 65536))
        # Terminal rendering intersperses styling and cursor positioning.
        plain = re.sub(rb"\x1b\[[0-?]*[ -/]*[@-~]", b"", output)
        if all(label in plain for label in labels):
            return
    raise AssertionError((labels, plain[-1500:]))


def key(data):
    os.write(master, data)


with tempfile.TemporaryDirectory() as home:
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
    proc = subprocess.Popen(
        ["target/debug/mushr"],
        stdin=slave, stdout=slave, stderr=slave,
        env=dict(os.environ, HOME=home, XDG_CONFIG_HOME=home, TERM="xterm-256color"),
    )
    try:
        wait_for(b"Worlds", b"Connections", b"Panes", b"Automation", b"Settings", b"Help", b"Quit", b"Quick connect")
        key(b"\x1bOQ")  # F2
        time.sleep(0.15)  # The retained screen may have no changed rows.
        key(b"\x1b[B")  # Sidebar: Connections
        time.sleep(0.15)
        key(b"\x1b[B")  # Sidebar: Panes
        wait_for(b"Split pane")
        key(b"\x1b[B")  # Sidebar: Automation
        wait_for(b"List aliases")
        key(b"\x1b[C")  # Move to the action list
        time.sleep(0.15)
        key(b"\x1b[D")  # Return to sidebar
        time.sleep(0.15)
        key(b"\x1b[B")  # Settings
        wait_for(b"Bind shortcut")
        key(b"\x1b[C")  # First action in Settings
        time.sleep(0.15)
        key(b"\x1b[B\x1b[B\x1b[B\r")
        wait_for(b"Bind shortcut")
        key(b"\x1b")  # Return from form
        time.sleep(0.2)
        key(b"\x1b")  # Close dashboard
        time.sleep(0.2)
        key(b'/world add "Test Town" mud.example 4201 tls\r')
        wait_for(b"world added: test-town")
        key(b"/world edit\r")
        wait_for(b"Select world", b"Test Town")
        key(b"\r")
        wait_for(b"mud.example", b"4201", b"tls")
        key(b" II\x1b[A\r")
        wait_for(b"world updated: test-town")
        key(b"/world delete\r")
        wait_for(b"Select world", b"Test Town II")
        key(b"\r")
        wait_for(b"Delete Test Town II?", b"Cancel", b"Confirm delete")
        key(b"\r")
        wait_for(b"Select world")
        key(b"\x03")
        deadline = time.monotonic() + 5
        while proc.poll() is None and time.monotonic() < deadline:
            if select.select([master], [], [], 0.1)[0]:
                os.read(master, 65536)
        assert proc.poll() == 0, proc.poll()
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        os.close(master)
        os.close(slave)

print("menu dashboard passed")
