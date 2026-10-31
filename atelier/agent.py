"""One local agent: a task, its own git working copy, a few tools, and the
local model talking through an OpenAI-compatible endpoint.

The model answers in plain text and asks for one tool at a time in a fenced
block, so any local server and any chat template will do:

    ```tool
    {"name": "read_file", "args": {"path": "src/foo.luau"}}
    ```

Every file the agent touches stays inside its working copy; the only command
it may run is the repository's own test command.
"""

import json
import os
import re
import subprocess
import threading
import time
import urllib.request

TOOL_BLOCK = re.compile(r"```tool\s*(\{.*?\})\s*```", re.S)
OUTPUT_LIMIT = 6000
MAX_STEPS = 40
MAX_STRIKES = 3

SYSTEM = """You are a careful coding agent working on ONE task in a git working copy.
Every path is relative to the root of that working copy.

Answer with a short line of reasoning, then exactly ONE tool call in a fenced block:
```tool
{"name": "<tool>", "args": {...}}
```

Tools:
- list_files {"path": "."} : the files and folders in a folder
- read_file {"path": "...", "start": 1, "end": 200} : lines of a file (numbered)
- write_file {"path": "...", "content": "..."} : create a file, or replace it whole
- replace {"path": "...", "old": "exact text", "new": "text"} : change one exact passage
- search {"pattern": "text", "path": "."} : find lines containing the text
- run_tests {} : run the project's tests, see the end of their output
- finish {"summary": "what you changed and why, in plain words"}

Rules: read a file before changing it; change as little as the task needs;
run the tests before you finish and fix what they report; never invent files
the task does not need."""


class ToolError(Exception):
    pass


class Workspace:
    """A git working copy the agent may read and write, and nothing else."""

    def __init__(self, root, test_command=None, test_timeout=900):
        self.root = os.path.realpath(root)
        self.test_command = test_command
        self.test_timeout = test_timeout

    def path(self, relative):
        if not isinstance(relative, str) or relative.strip() == "":
            raise ToolError("a path is needed")
        full = os.path.realpath(os.path.join(self.root, relative))
        if full != self.root and not full.startswith(self.root + os.sep):
            raise ToolError("outside the working copy: " + relative)
        if os.sep + ".git" + os.sep in full + os.sep:
            raise ToolError("the .git folder is off limits")
        return full

    def list_files(self, path="."):
        folder = self.path(path)
        if not os.path.isdir(folder):
            raise ToolError("not a folder: " + path)
        names = []
        for name in sorted(os.listdir(folder)):
            if name == ".git":
                continue
            names.append(name + ("/" if os.path.isdir(os.path.join(folder, name)) else ""))
        return "\n".join(names) or "(empty)"

    def read_file(self, path, start=1, end=200):
        full = self.path(path)
        if not os.path.isfile(full):
            raise ToolError("no such file: " + path)
        with open(full, encoding="utf-8", errors="replace") as handle:
            lines = handle.read().split("\n")
        start, end = max(1, int(start)), min(len(lines), int(end))
        shown = [f"{n}\t{lines[n - 1]}" for n in range(start, end + 1)]
        tail = f"\n... ({len(lines)} lines in all)" if end < len(lines) else ""
        return "\n".join(shown) + tail

    def write_file(self, path, content):
        full = self.path(path)
        if not isinstance(content, str):
            raise ToolError("content must be text")
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(content)
        return f"wrote {path} ({content.count(chr(10)) + 1} lines)"

    def replace(self, path, old, new):
        full = self.path(path)
        if not os.path.isfile(full):
            raise ToolError("no such file: " + path)
        with open(full, encoding="utf-8") as handle:
            text = handle.read()
        count = text.count(old) if old else 0
        if count != 1:
            raise ToolError(f"the old text must appear exactly once, found {count} times")
        with open(full, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(text.replace(old, new))
        return f"replaced in {path}"

    def search(self, pattern, path="."):
        folder = self.path(path)
        if not pattern:
            raise ToolError("a pattern is needed")
        hits = []
        for base, dirs, files in os.walk(folder):
            dirs[:] = [d for d in dirs if d != ".git"]
            for name in files:
                full = os.path.join(base, name)
                try:
                    with open(full, encoding="utf-8") as handle:
                        for number, line in enumerate(handle, 1):
                            if pattern in line:
                                hits.append(f"{os.path.relpath(full, self.root)}:{number}: {line.rstrip()}")
                except (UnicodeDecodeError, OSError):
                    continue
                if len(hits) >= 60:
                    return "\n".join(hits) + "\n... (more)"
        return "\n".join(hits) or "(nothing found)"

    def run_tests(self):
        if not self.test_command:
            return "no test command for this project"
        try:
            done = subprocess.run(self.test_command, cwd=self.root, capture_output=True, text=True,
                                  encoding="utf-8", errors="replace", timeout=self.test_timeout,
                                  creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        except subprocess.TimeoutExpired:
            return "the tests took too long and were stopped"
        output = (done.stdout or "") + (done.stderr or "")
        return f"exit code {done.returncode}\n" + output[-4000:]


def parse_tool(text):
    """The one tool call in a reply, as (name, args), or None."""
    match = TOOL_BLOCK.search(text or "")
    if not match:
        return None
    try:
        call = json.loads(match.group(1))
    except json.JSONDecodeError:
        return None
    if not isinstance(call, dict) or not isinstance(call.get("name"), str):
        return None
    args = call.get("args") or {}
    return call["name"], args if isinstance(args, dict) else {}


class OpenAIModel:
    """Talks to a local OpenAI-compatible server (llama.cpp or Ollama)."""

    def __init__(self, base_url, model, temperature=0.6):
        self.base_url = base_url.rstrip("/")
        self.model = model
        self.temperature = temperature

    def __call__(self, messages):
        body = json.dumps({"model": self.model, "messages": messages, "temperature": self.temperature,
                           "stream": False}).encode()
        request = urllib.request.Request(self.base_url + "/v1/chat/completions", data=body,
                                         headers={"Content-Type": "application/json"})
        started = time.time()
        with urllib.request.urlopen(request, timeout=1800) as response:
            reply = json.load(response)
        seconds = time.time() - started
        text = reply["choices"][0]["message"].get("content") or ""
        tokens = (reply.get("usage") or {}).get("completion_tokens") or max(1, len(text) // 4)
        return text, tokens, seconds


class Agent:
    """Works on one task until it calls finish, fails, or is stopped."""

    def __init__(self, ident, task, workspace, model, on_change=None, max_steps=MAX_STEPS):
        self.id = ident
        self.max_steps = max_steps
        self.task = task
        self.workspace = workspace
        self.model = model
        self.on_change = on_change
        self.status = "queued"
        self.summary = ""
        self.events = []
        self.tokens = 0
        self.seconds = 0.0
        self.steps = 0
        self.started = None
        self.finished = None
        self._stop = threading.Event()
        self._lock = threading.Lock()

    def event(self, kind, text):
        with self._lock:
            self.events.append({"n": len(self.events), "kind": kind, "text": text, "at": time.time()})
        if self.on_change:
            self.on_change(self)

    def stop(self):
        self._stop.set()

    @property
    def speed(self):
        return self.tokens / self.seconds if self.seconds > 0 else 0.0

    def run_tool(self, name, args):
        tools = {
            "list_files": self.workspace.list_files,
            "read_file": self.workspace.read_file,
            "write_file": self.workspace.write_file,
            "replace": self.workspace.replace,
            "search": self.workspace.search,
            "run_tests": self.workspace.run_tests,
        }
        if name not in tools:
            raise ToolError("unknown tool: " + name)
        try:
            result = tools[name](**args)
        except TypeError as error:
            raise ToolError(f"bad arguments for {name}: {error}")
        return str(result)[:OUTPUT_LIMIT]

    def run(self):
        try:
            self._run()
        finally:
            self.finished = time.time()

    def elapsed(self):
        """Seconds from its start to its end, or to now while it runs."""
        if self.started is None:
            return 0.0
        return (self.finished or time.time()) - self.started

    def _run(self):
        self.status = "running"
        self.started = time.time()
        self.event("status", "started")
        messages = [{"role": "system", "content": SYSTEM},
                    {"role": "user", "content": "Your task:\n" + self.task}]
        strikes = 0
        try:
            while self.steps < self.max_steps:
                if self._stop.is_set():
                    self.status = "stopped"
                    self.event("status", "stopped")
                    return
                text, tokens, seconds = self.model(messages)
                self.tokens += tokens
                self.seconds += seconds
                self.steps += 1
                messages.append({"role": "assistant", "content": text})
                call = parse_tool(text)
                visible = TOOL_BLOCK.sub("", text).strip()
                if visible:
                    self.event("think", visible[-1500:])
                if call is None:
                    strikes += 1
                    if strikes >= MAX_STRIKES:
                        raise ToolError("the model stopped calling tools")
                    messages.append({"role": "user", "content":
                                     "No tool call found. Reply with exactly one ```tool block."})
                    continue
                strikes = 0
                name, args = call
                self.event("tool", f"{name} {json.dumps(args, ensure_ascii=False)[:300]}")
                if name == "finish":
                    self.summary = str(args.get("summary", "")).strip() or "(no summary)"
                    self.status = "done"
                    self.event("status", "done: " + self.summary)
                    return
                try:
                    result = self.run_tool(name, args)
                except ToolError as error:
                    result = "ERROR: " + str(error)
                self.event("result", result[:1500])
                messages.append({"role": "user", "content": f"Result of {name}:\n{result}"})
            raise ToolError(f"no finish after {self.max_steps} steps")
        except Exception as error:  # an agent's failure must never take the app down
            self.status = "failed"
            self.event("status", "failed: " + str(error))

    def summary_view(self):
        return {"id": self.id, "task": self.task, "status": self.status, "summary": self.summary,
                "steps": self.steps, "tokens": self.tokens, "speed": round(self.speed, 1),
                "events": len(self.events), "max_steps": self.max_steps, "elapsed": round(self.elapsed())}
