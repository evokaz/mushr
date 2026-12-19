"""Manual Unix smoke test. Run `python3 tests/terminal_smoke.py` after cargo build.

Uses a local mock server and a pseudo-terminal, so it requires loopback access.
"""
import errno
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
import threading
import time

server = socket.socket()
server.bind(("127.0.0.1", 0))
server.listen(1)
port = server.getsockname()[1]
received = []

def serve():
    conn, _ = server.accept()
    conn.settimeout(4)
    conn.sendall(b"\xff\xfb\x03\x1b[31mWelcome adventurer\x1b[0m\r\nPrompt> ")
    while b"secret\r\n" not in b"".join(received):
        chunk = conn.recv(4096)
        if not chunk:
            break
        received.append(chunk)
    conn.close()

thread = threading.Thread(target=serve, daemon=True)
thread.start()
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
with tempfile.TemporaryDirectory() as home:
    env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=home, TERM="xterm-256color")
    proc = subprocess.Popen(["target/debug/mushr", f"127.0.0.1:{port}"], stdin=slave, stdout=slave, stderr=slave, env=env)
    os.close(slave)
    output = bytearray()
    deadline = time.monotonic() + 5
    while b"Prompt>" not in output and time.monotonic() < deadline:
        ready, _, _ = select.select([master], [], [], 0.1)
        if ready:
            output.extend(os.read(master, 65536))
    assert b"Welcome adventurer" in re.sub(rb"\x1b\[[0-9;]*m", b"", output), output[-500:]
    assert b"\x1b[31m" in output
    assert b"\x1b[24;3H" in output, "cursor is not in the command editor"
    os.write(master, b"discard this draft\x1b\x1b")
    time.sleep(0.2)
    os.write(master, b"lok\x1b[Do\r")
    os.write(master, b"\x1b[23~secret\r")
    deadline = time.monotonic() + 5
    while thread.is_alive() and time.monotonic() < deadline:
        ready, _, _ = select.select([master], [], [], 0.1)
        if ready:
            output.extend(os.read(master, 65536))
    thread.join(timeout=1)
    assert b"discard" not in b"".join(received), received
    assert b"look\r\n" in b"".join(received), received
    assert b"secret\r\n" in b"".join(received), received
    assert b"secret" not in output, "hidden input appeared on screen"
    assert b"\xff\xfd\x03" in b"".join(received), received
    os.write(master, b"\x03\x1b[B\r")  # Ctrl+C, select Confirm, accept
    deadline = time.monotonic() + 5
    while proc.poll() is None and time.monotonic() < deadline:
        ready, _, _ = select.select([master], [], [], 0.1)
        if ready:
            try:
                if not os.read(master, 65536):  # macOS EOF
                    break
            except OSError as exc:
                if exc.errno != errno.EIO:  # Linux PTY hangup
                    raise
                break
    # The PTY can close before the child's exit status is available.
    try:
        proc.wait(timeout=max(0, deadline - time.monotonic()))
    except subprocess.TimeoutExpired as exc:
        proc.kill()
        proc.wait()
        raise AssertionError("client did not exit") from exc
    assert proc.returncode == 0, proc.returncode
os.close(master)
server.close()
print("terminal smoke test passed")
