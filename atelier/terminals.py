"""Real terminals inside the Atelier's window: Claude Code, or a shell.

Each one runs in a Windows pseudo-console (pywinpty, kept in vendor/), and
the page draws it with xterm.js over a WebSocket. Output is kept in a
rolling buffer so a page that (re)connects sees the screen so far.
"""

import base64
import hashlib
import json
import os
import shutil
import struct
import sys
import threading
import time
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, os.path.join(ROOT, "vendor"))

REPLAY_LIMIT = 400_000  # characters of past output a new viewer gets

# A session "waits for you" when it worked for a while and then went quiet:
# Claude Code animates while it works and stops when it asks or has finished.
QUIET = 3.0       # seconds without output: no longer working
WORKED = 4.0      # seconds of output since your last keystroke, to count as work


def clean_env():
    """The environment for a terminal, without the markers a Claude Code
    session leaves for its children (a nested session would not save its
    conversations)."""
    return {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE_CODE_") and k != "CLAUDECODE"}


def git_bash():
    """Git Bash's bash.exe, or None (WSL's bash in system32 is not it)."""
    for bash in [r"C:\Program Files\Git\bin\bash.exe", shutil.which("bash") or ""]:
        if bash and os.path.isfile(bash) and "system32" not in bash.lower():
            return bash
    return None


def shell_command():
    """Git Bash when it is installed (the player's shell), else PowerShell."""
    bash = git_bash()
    return [bash, "--login", "-i"] if bash else ["powershell.exe", "-NoLogo"]


class Terminal:
    def __init__(self, title, argv, cwd, spawn=None, cols=120, rows=32):
        self.id = uuid.uuid4().hex[:8]
        self.title = title
        self.argv = argv
        self.cwd = cwd
        self.buffer = ""
        self.listeners = []
        self.lock = threading.Lock()
        self.alive = True
        self.kind = "shell"
        self.model = self.effort = ""  # Claude Code's, as it was started
        self.task = None  # the task it works on, if any
        self.last_output = self.last_input = self.seen = self.ended = 0.0
        self.burst = None  # when output started again after your last keystroke
        self.worked = 0.0  # seconds spent working, all bursts together
        self.started = time.time()
        self.live_model = ""  # the model Claude Code really runs, from its conversation
        if spawn is None:
            from winpty import PtyProcess
            spawn = PtyProcess.spawn
        self.process = spawn(argv, cwd=cwd, env=clean_env(), dimensions=(rows, cols))
        threading.Thread(target=self._pump, daemon=True).start()

    def _pump(self):
        while True:
            try:
                data = self.process.read(65536)
            except (EOFError, OSError):
                break
            if not data:
                if not self.process.isalive():
                    break
                time.sleep(0.01)
                continue
            self._emit(data)
        self.alive = False
        self.ended = time.time()
        self._emit("\r\n\x1b[2m[terminal closed]\x1b[0m\r\n")

    def _emit(self, data):
        now = time.time()
        if self.burst is None:
            self.burst = now
        if now - self.last_output < QUIET:
            self.worked += now - self.last_output
        self.last_output = now
        with self.lock:
            self.buffer = (self.buffer + data)[-REPLAY_LIMIT:]
            listeners = list(self.listeners)
        for listener in listeners:
            listener(data)

    def attach(self, listener):
        """Start sending output to a viewer; returns the screen so far."""
        with self.lock:
            self.listeners.append(listener)
            return self.buffer

    def detach(self, listener):
        with self.lock:
            if listener in self.listeners:
                self.listeners.remove(listener)

    def write(self, data):
        self.last_input = self.seen = time.time()
        self.burst = None
        if self.alive:
            try:
                self.process.write(data)
            except (EOFError, OSError):  # keys typed as the session closes
                pass

    def resize(self, cols, rows):
        if self.alive and cols > 0 and rows > 0:
            self.process.setwinsize(int(rows), int(cols))

    def close(self):
        if self.process.isalive():
            try:
                self.process.terminate(force=True)
            except Exception:
                pass
        self.alive = False

    def acknowledge(self):
        self.seen = time.time()

    def activity(self, now=None):
        """(working, waiting for you)."""
        now = time.time() if now is None else now
        working = self.alive and now - self.last_output < QUIET
        worked = self.burst is not None and self.last_output - self.burst >= WORKED
        waiting = not working and self.seen < self.last_output and (worked or self.ended > self.seen)
        return working, waiting

    def view(self):
        working, waiting = self.activity()
        return {"id": self.id, "title": self.title, "alive": self.alive, "kind": self.kind,
                "model": self.model, "effort": self.effort, "task": self.task,
                "working": working, "waiting": waiting, "worked": round(self.worked),
                "live_model": self.live_model}


# --- WebSocket, the bare minimum of RFC 6455 the page needs ---------------

GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"


def accept_key(key):
    return base64.b64encode(hashlib.sha1((key + GUID).encode()).digest()).decode()


def encode_frame(text):
    payload = text.encode("utf-8")
    header = bytearray([0x81])  # final frame, text
    if len(payload) < 126:
        header.append(len(payload))
    elif len(payload) < 65536:
        header.append(126)
        header += struct.pack(">H", len(payload))
    else:
        header.append(127)
        header += struct.pack(">Q", len(payload))
    return bytes(header) + payload


def read_frame(stream):
    """One frame from the page: (opcode, text), or None when it is gone."""
    head = stream.read(2)
    if len(head) < 2:
        return None
    opcode = head[0] & 0x0F
    masked = head[1] & 0x80
    length = head[1] & 0x7F
    if length == 126:
        length = struct.unpack(">H", stream.read(2))[0]
    elif length == 127:
        length = struct.unpack(">Q", stream.read(8))[0]
    mask = stream.read(4) if masked else b"\x00\x00\x00\x00"
    data = bytearray(stream.read(length))
    for index in range(len(data)):
        data[index] ^= mask[index % 4]
    return opcode, data.decode("utf-8", errors="replace")


def serve_socket(handler, terminal):
    """Runs one viewer of a terminal on an upgraded HTTP connection."""
    key = handler.headers.get("Sec-WebSocket-Key", "")
    handler.send_response(101, "Switching Protocols")
    handler.send_header("Upgrade", "websocket")
    handler.send_header("Connection", "Upgrade")
    handler.send_header("Sec-WebSocket-Accept", accept_key(key))
    handler.end_headers()
    send_lock = threading.Lock()

    def send(data):
        try:
            with send_lock:
                handler.wfile.write(encode_frame(json.dumps({"type": "output", "data": data})))
                handler.wfile.flush()
        except OSError:
            terminal.detach(send)

    past = terminal.attach(send)
    if past:
        send(past)
    try:
        while True:
            frame = read_frame(handler.rfile)
            if frame is None or frame[0] == 0x8:  # gone, or closing
                break
            if frame[0] != 0x1:
                continue
            try:
                message = json.loads(frame[1])
            except json.JSONDecodeError:
                continue
            if message.get("type") == "input":
                terminal.write(str(message.get("data", "")))
            elif message.get("type") == "resize":
                terminal.resize(int(message.get("cols", 0)), int(message.get("rows", 0)))
    except OSError:
        pass
    finally:
        terminal.detach(send)
