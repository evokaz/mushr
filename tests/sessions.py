"""Unix PTY integration test for concurrent sessions, menus, paste and cleanup."""
import os
import pty
import select
import socket
import struct
import subprocess
import tempfile
import termios
import time
import fcntl

def wait_for(text):
    output = bytearray()
    end = time.monotonic() + 6
    while text not in output and time.monotonic() < end:
        if select.select([master], [], [], .1)[0]:
            output.extend(os.read(master, 65536))
    assert text in output, (text, output[-500:])

def key(data):
    os.write(master, data)

with tempfile.TemporaryDirectory() as home, socket.socket() as listener:
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    listener.settimeout(6)
    address = f"127.0.0.1:{listener.getsockname()[1]}"
    master, slave = pty.openpty()
    attrs = termios.tcgetattr(slave)
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 90, 0, 0))
    proc = subprocess.Popen(["target/debug/mushr", address], stdin=slave, stdout=slave,
                            stderr=slave, env=dict(os.environ, HOME=home, XDG_CONFIG_HOME=home))
    try:
        with listener.accept()[0] as first:
            first.settimeout(4)
            first.sendall(b"First session\r\n")
            wait_for(b"First session")
            key(b"/unknown\r")
            wait_for(b"Try /commands")
            key(b"\x7f" * len("/unknown") + b"/pane spl\t")
            wait_for(b"/pane split")
            assert not select.select([first], [], [], .1)[0]
            key(b"\x7f" * len("/pane split ") + b"/theme green\r//who\r")
            assert first.recv(256) == b"/who\r\n"
            key(b"\x1b[23~/swi\t\r")
            assert first.recv(256) == b"/swi\r\n"
            key(b"draft\x1b[20~")
            wait_for(b"Connect")
            key(address.encode() + b"\r")
            with listener.accept()[0] as second:
                second.settimeout(4)
                second.sendall(b"Second session\r\n")
                wait_for(b"Second session")
                key(b"\x1bOQ")
                wait_for(b"Automation")
                first.sendall(b"busy line\r\n" * 25000 + b"background done\r\n")
                wait_for("●".encode())
                key(b"\x1b")
                wait_for(b"Second session")
                key(b"/swi\t")
                wait_for(b"/switch")
                key(b"1\r")
                wait_for(b"background done")
                key(b"\r")
                assert first.recv(256) == b"draft\r\n"
                key(b"\x1b[19~\x1b[200~north\nsouth\x1b[201~")
                wait_for(b"north south")
                assert not select.select([second], [], [], .1)[0]
                key(b"\r")
                assert second.recv(256) == b"north south\r\n"
                key(b"\x1b[21~")
                wait_for(b"Confirm")
                key(b"\x1b[B\r")
                assert proc.wait(timeout=4) == 0
                assert termios.tcgetattr(slave) == attrs
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        os.close(master)
        os.close(slave)
print("concurrent sessions passed")
