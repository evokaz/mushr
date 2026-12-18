"""Unix PTY regression test for the F2 dashboard. Run after cargo build."""

import fcntl
import json
import os
from pathlib import Path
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
        wait_for(b"Keyboard shortcuts", b"History settings")
        key(b"\x1b[C")  # First action in Settings
        time.sleep(0.15)
        key(b"\x1b[B\x1b[B\r")
        wait_for(b"Primary", b"Secondary", b"Enter  Change")
        key(b"\x1b")  # Return from form
        time.sleep(0.2)
        key(b"\x1b")  # Close dashboard
        time.sleep(0.2)
        key(b"\x1bOQ")  # Open dashboard at Worlds
        time.sleep(0.15)
        key(b"\x1b[C\x1b[B\x1b[B\r")  # Add world
        wait_for(b"Add world", b"Host", b"Port", b"Auto connect")
        key(b"Menu Town\tmenu.example\t4201\t\x1b[C\t\x1b[C\t\t\t\t\t\r")
        wait_for(b"world added: menu-town")
        worlds, = Path(home).rglob("worlds.json")
        assert json.loads(worlds.read_text())["data"][0]["auto_connect"] is True
        time.sleep(0.15)
        # Return to List worlds and edit the selected tree entry.
        key(b"\x1b[A\r")
        wait_for(b"Menu Town", b"List worlds")
        key(b"e")
        wait_for(b"menu.example", b"4201", b"Auto connect", b"Logging")
        key(b" II" + b"\t" * 4 + b"\x1b[D" + b"\t" * 5 + b"\x1b[C")
        wait_for(b"Directory", b"Filename")
        key(b"\t" * 7 + b"\r")
        wait_for(b"world updated: menu-town")
        assert not json.loads(worlds.read_text())["data"][0].get("auto_connect", False)
        time.sleep(0.15)
        key(b"\r")  # Reopen List worlds
        wait_for(b"List worlds", b"Menu Town II")
        key(b"e")
        wait_for(b"Edit world", b"[ Delete ]")
        key(b"\x1b[A\x1b[C\r")  # Wrap to Confirm, then select Delete
        wait_for(b"Delete Menu Town II?", b"Cancel", b"Confirm delete")
        key(b"\x1b[B\r")  # Confirm delete
        wait_for(b"world deleted: menu-town")
        time.sleep(0.15)
        key(b"\x1b[D")  # Return to categories
        time.sleep(0.15)
        key(b"\x1b[B\x1b[B\x1b[B\x1b[B")  # Settings
        wait_for(b"Keyboard shortcuts")
        key(b"\x1b[C\x1b[B\x1b[B\r")
        wait_for(b"Primary", b"Secondary", b"Enter  Change")
        key(b"+")  # Add an alternate binding to the first action
        time.sleep(0.15)
        key(b"\x1b[24~")  # F12
        wait_for(b"F12 assigned to Keyboard shortcuts")
        time.sleep(0.15)
        key(b"\x1b")  # Return to categories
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
        key(b"/character add\r")
        wait_for(b"Select world", b"Test Town II")
        key(b"\r")
        wait_for(b"Add character", b"Test Town II", b"Username")
        key(b"Hero\tAlice\x1b[A\x1b[A\r")
        wait_for(b"character added: test-town/hero")
        key(b"/character password\r")
        wait_for(b"World", b"Character", b"Password")
        key(b"test-town\thero\tmock_secret\t\r")
        wait_for(b"Save plaintext password on disk?")
        key(b"\x1b[B\r")
        wait_for(b"password saved for test-town/hero")
        key(b"/world delete\r")
        wait_for(b"Select world", b"Test Town II")
        key(b"\r")
        wait_for(b"Delete Test Town II?", b"Cancel", b"Confirm delete")
        key(b"\r")
        wait_for(b"Select world")
        key(b"\x03")
        wait_for(b"Cancel", b"Confirm")
        key(b"\r")  # Cancel by default and resume the picker.
        wait_for(b"Select world", b"Test Town II")
        key(b"\x03")
        wait_for(b"Cancel", b"Confirm")
        key(b"\x1b[B\r")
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
