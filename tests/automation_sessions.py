"""PTY and socket regression for automation dashboard rules. Run after cargo build."""
import fcntl
import os
import pty
import re
import select
import socket
import struct
import subprocess
import tempfile
import termios
import time


def wait_for(*labels):
    output = bytearray()
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        if select.select([master], [], [], .1)[0]:
            output.extend(os.read(master, 65536))
        plain = re.sub(rb"\x1b\[[0-?]*[ -/]*[@-~]", b"", output)
        if all(label in plain for label in labels):
            return
    raise AssertionError((labels, plain[-1500:]))


def receive_command(connection):
    # Rendering can fill the PTY buffer while the test waits on the socket.
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        ready, _, _ = select.select([master, connection], [], [], .1)
        if master in ready:
            os.read(master, 65536)
        if connection in ready:
            return connection.recv(256)
    raise AssertionError("Timed out waiting for command")

def key(data):
    os.write(master, data)


def open_automation():
    key(b"\x1bOQ")
    wait_for(b"Automation")
    key(b"\x1b[B\x1b[B\x1b[B")
    wait_for(b"List aliases")
    key(b"\x1b[C")


def select_action(down_count):
    time.sleep(.15)
    key(b"\x1b[B" * down_count + b"\r")


def start(home, address):
    global master, slave
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 32, 110, 0, 0))
    return subprocess.Popen(
        ["target/debug/mushr", address], stdin=slave, stdout=slave, stderr=slave,
        env=dict(os.environ, HOME=home, XDG_CONFIG_HOME=home, TERM="xterm-256color"),
    )


def stop(proc):
    if proc.poll() is None:
        proc.kill()
        proc.wait()
    os.close(master)
    os.close(slave)


with tempfile.TemporaryDirectory() as home, socket.socket() as listener:
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    listener.settimeout(6)
    address = f"127.0.0.1:{listener.getsockname()[1]}"
    proc = start(home, address)
    try:
        with listener.accept()[0] as connection:
            connection.settimeout(6)
            connection.sendall(b"Connected for automation\r\n")
            wait_for(b"Connected for automation")
            open_automation()
            select_action(1)  # Add alias
            wait_for(b"Add alias", b"Choose rule scope")
            key(b"\r")
            wait_for(b"Add alias", b"Name", b"Template")
            key(b"at\tattack $*\t\r")
            wait_for(b"alias at saved")
            select_action(1)  # Preview alias from the saved action list
            wait_for(b"Preview alias", b"Choose rule scope")
            key(b"\r")
            wait_for(b"Preview alias", b"Command")
            key(b"at goblin\t\r")
            wait_for(b"attack goblin")
            key(b"\x1b")
            wait_for(b"Automation")
            key(b"\x1b")
            wait_for(b"Connected for automation")
            time.sleep(.15)
            key(b"at goblin\r")
            actual = receive_command(connection)
            assert actual == b"attack goblin\r\n", actual
            # Edit another character while this socket stays open.
            key(b"/world add beta Beta localhost 1\r")
            wait_for(b"world added")
            key(b"/character add beta mage Mage mage\r")
            wait_for(b"character added")
            open_automation()
            select_action(0)  # List aliases
            wait_for(b"List aliases", b"Choose rule scope", b"Beta", "└─ Mage".encode())
            select_action(2)  # Beta / Mage, after the quick connection and world
            wait_for(b"Aliases for this scope", b"Beta / Mage")
            key(b"\x1b")
            wait_for(b"List aliases", b"Choose rule scope")
            key(b"\x1b")
            wait_for(b"Automation")
            # Open Add alias from the dashboard's action list.
            select_action(1)
            wait_for(b"Add alias", b"Choose rule scope", b"Beta")
            select_action(2)
            wait_for(b"Add alias", b"Template", b"Beta / Mage")
            key(b"at\tassault $*\t\r")
            wait_for(b"alias at saved")
            key(b"\x1b")
            wait_for(b"Connected for automation")
            key(b"at guard\r")
            assert receive_command(connection) == b"attack guard\r\n"
            open_automation()
            select_action(4)  # Add trigger
            wait_for(b"Add trigger", b"Choose rule scope")
            key(b"\r")
            wait_for(b"Add trigger", b"Pattern", b"Actions")
            key(b"page\t\tpage\t\r")
            wait_for(b"Trigger actions", b"Move to pane", b"Highlight match")
            key(b"\r")
            wait_for(b"Pane name")
            key(b"Pages\r")
            wait_for(b"Trigger actions")
            down = b"\x1b[B"
            key(down * 2 + b"\r")
            wait_for(b"foreground color")
            key(down * 2 + b"\r")
            wait_for(b"background color")
            key(b"\r")  # Keep the default background.
            wait_for(b"Trigger actions")
            key(down * 3 + b"\r")  # Bell
            key(down * 6 + b"\r")
            wait_for(b"Text alignment")
            key(down + b"\r")  # Center
            wait_for(b"Trigger actions")
            key(down * 7 + b"\r")  # Border
            key(down * 9 + b"\r\t\r")  # Done, then confirm
            wait_for(b"trigger page saved")
            key(b"\x1b")
            time.sleep(.25)
            key(b"\x1b")
            time.sleep(.25)
            connection.sendall(b"Someone sent a page\r\n")
            wait_for(b"Pages", "│ Someone sent a page │".encode(), b"\x07", "┌─".encode(), "└─".encode())
    finally:
        stop(proc)

    # Reconnect with the same configuration to exercise disk persistence.
    proc = start(home, address)
    try:
        with listener.accept()[0] as connection:
            connection.settimeout(6)
            connection.sendall(b"Reconnected for automation\r\n")
            wait_for(b"Reconnected for automation")
            key(b"at dragon\r")
            assert receive_command(connection) == b"attack dragon\r\n"
            connection.sendall(b"Another page\r\n")
            wait_for(b"Pages", "│ Another page │".encode(), b"\x07", "┌─".encode(), "└─".encode())
            # Transfer the live session's trigger using the same profile tree.
            key(b"/trigger list\r")
            wait_for(b"Triggers for this scope", b"c Copy", b"m Move")
            key(b"c")
            wait_for(b"Copy trigger", b"Beta", "└─ Mage".encode(), b"Global")
            select_action(0)
            wait_for(b"page copied", b"Beta")
            key(b"m")
            wait_for(b"Move trigger", b"Beta", b"Mage")
            select_action(0)
            wait_for(b"already exists")
            select_action(1)
            wait_for(b"page moved", b"Beta / Mage", b"No triggers yet")
            key(b"\x1b")
            wait_for(b"Reconnected for automation")
            key(b"at guard\r")
            assert receive_command(connection) == b"attack guard\r\n"
    finally:
        stop(proc)

print("automation sessions passed")
