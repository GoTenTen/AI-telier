"""One local agent: OpenCode working on one task in its own git working copy,
talking to the local model.

OpenCode does the agent's work (its tools, its prompts, summing up a long
conversation). This module starts it, turns its JSON events into the
agent's log, and watches it: a small model that goes round in circles is
paused, one short question goes to Claude, and the answer is handed back
to the same OpenCode session.

    stuck  = the same test failure twice in a row
           | the same file read three times with nothing written between
           | nothing written for QUIET seconds
           | the model itself ends with a line "HELP: <question>"
"""

import json
import os
import re
import subprocess
import threading
import time

NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)
BELOW_NORMAL = getattr(subprocess, "BELOW_NORMAL_PRIORITY_CLASS", 0)

QUIET = 7 * 60
MAX_HELPS = 3
READS_BEFORE_STUCK = 3
HELP_LINE = re.compile(r"^\s*HELP:\s*(.+)$", re.M)
# What makes two test runs the same failure: their failing lines, without
# the temporary file names that change on every run.
FAIL_LINE = re.compile(r"(\[FAIL\]|\bFAIL(ED)?\b|\berror\b|\bERROR\b)", re.I)
TEMP_PATH = re.compile(r"\S*[\\/]Temp[\\/]\S*")
TEXT_LIMIT = 1500
WRITES = {"write", "edit", "patch", "multiedit"}


def test_forms(test_command):
    """The ways an agent may write the test command: as given, and without a
    leading `bash` (the model often runs `./tools/test.sh` directly)."""
    command = " ".join(test_command.split())
    if not command:
        return set()
    forms = {command}
    if command.startswith("bash "):
        forms.add(command[len("bash "):])
    return forms


def failure_signature(output):
    """The failing lines of a test run, or "" when nothing failed."""
    lines = [TEMP_PATH.sub("<tmp>", line.strip()) for line in output.splitlines() if FAIL_LINE.search(line)]
    lines = [line for line in lines if not re.search(r"\b0 failed\b", line)]
    return "\n".join(sorted(set(lines)))


class Workspace:
    """The agent's git working copy, and the project's test command."""

    def __init__(self, root, test_command=None):
        self.root = os.path.realpath(root)
        self.test_command = test_command


class Watch:
    """Reads the agent's tool calls and says when it is going round in circles."""

    def __init__(self, test_command, quiet=QUIET, clock=time.time):
        self.test_command = test_command
        self.tests = test_forms(test_command or "")
        self.quiet = quiet
        self.clock = clock
        self.reset()

    def reset(self):
        self.reads = {}
        self.last_failure = ""
        self.last_write = self.clock()

    def is_test(self, args):
        return " ".join(str(args.get("command", "")).split()) in self.tests

    def tool(self, name, args, output):
        """A finished tool call; returns why the agent is stuck, or None."""
        if name in WRITES:
            self.reads = {}
            self.last_write = self.clock()
            return None
        if name == "read":
            path = str(args.get("filePath", ""))
            key = os.path.normcase(path)
            self.reads[key] = self.reads.get(key, 0) + 1
            if self.reads[key] >= READS_BEFORE_STUCK:
                return f"it read {os.path.basename(path)} {self.reads[key]} times without changing anything"
            return None
        if name == "bash" and self.is_test(args):
            failure = failure_signature(output)
            again = failure and failure == self.last_failure
            self.last_failure = failure
            if again:
                return "the same tests failed twice in a row"
        return None

    def idle(self):
        if self.clock() - self.last_write >= self.quiet:
            return f"it wrote nothing for {round(self.quiet / 60)} minutes"
        return None


class OpenCodeAgent:
    """Works on one task until OpenCode ends, the time runs out, or it is stopped.

    command: how to start OpenCode (its program, then any fixed arguments).
    env: the environment OpenCode runs with (its config and folders).
    helper: question -> answer, the senior who unblocks it (None: no help).
    """

    def __init__(self, ident, task, workspace, command, env, model, helper=None, on_change=None,
                 limit=30 * 60, max_helps=MAX_HELPS, quiet=QUIET):
        self.id = ident
        self.task = task
        self.workspace = workspace
        self.command = list(command)
        self.env = env
        self.model = model
        self.helper = helper
        self.on_change = on_change
        self.limit = limit
        self.max_helps = max_helps
        self.status = "queued"
        self.summary = ""
        self.events = []
        self.tokens = 0
        self.seconds = 0.0
        self.steps = 0
        self.helps = 0
        self.started = None
        self.finished = None
        self.session = None
        self.last_text = ""
        self.last_tests = ""
        self.watch = Watch(" ".join(workspace.test_command or []), quiet=quiet)
        self._process = None
        self._step_started = None
        self._stuck = None
        self._stop = threading.Event()
        self._lock = threading.Lock()

    def event(self, kind, text):
        with self._lock:
            self.events.append({"n": len(self.events), "kind": kind, "text": text, "at": time.time()})
        if self.on_change:
            self.on_change(self)

    @property
    def speed(self):
        return self.tokens / self.seconds if self.seconds > 0 else 0.0

    def elapsed(self):
        """Seconds from its start to its end, or to now while it runs."""
        if self.started is None:
            return 0.0
        return (self.finished or time.time()) - self.started

    def stop(self):
        self._stop.set()
        self._kill()

    def _kill(self):
        process = self._process
        if process is not None and process.poll() is None:
            # OpenCode starts helpers of its own: the whole tree goes.
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(process.pid)], capture_output=True,
                           creationflags=NO_WINDOW)
            if process.poll() is None:
                process.kill()

    def run(self):
        try:
            self._run()
        except Exception as error:  # an agent's failure must never take the app down
            self.status = "failed"
            self.event("status", "failed: " + str(error))
        finally:
            self._kill()
            self.finished = time.time()

    def _run(self):
        if self._stop.is_set():
            self.status = "stopped"
            self.event("status", "stopped")
            return
        self.status = "running"
        self.started = time.time()
        self.watch.reset()  # waiting in the queue is not being stuck
        self.event("status", "started")
        message = self.task
        while True:
            code = self._session(message)
            if self._stop.is_set():
                self.status = "stopped"
                self.event("status", "stopped")
                return
            if self.elapsed() >= self.limit:
                raise RuntimeError(f"no result after {round(self.limit / 60)} minutes")
            asked = HELP_LINE.findall(self.last_text) if self._stuck is None else []
            reason = self._stuck or (f"it asked: {asked[-1].strip()}" if asked else None)
            if reason is None:
                if code != 0:
                    raise RuntimeError(f"OpenCode stopped with code {code}")
                self.summary = self.last_text.strip()[-600:] or "(no summary)"
                self.status = "done"
                self.event("status", "done: " + self.summary)
                return
            if self.helps >= self.max_helps or self.helper is None:
                raise RuntimeError(f"stuck ({reason}) and no help left")
            message = self._ask(reason)
            self.watch.reset()

    def _session(self, message):
        """One OpenCode run, to its end or until it is found stuck."""
        self._stuck = None
        argv = [*self.command, "run", "--model", self.model, "--format", "json"]
        if self.session:
            argv += ["--session", self.session]
        self._process = subprocess.Popen(
            argv + [message], cwd=self.workspace.root, env=self.env, stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace",
            creationflags=NO_WINDOW | BELOW_NORMAL)
        guard = threading.Thread(target=self._guard, args=(self._process,), daemon=True)
        guard.start()
        for line in self._process.stdout:
            self._read(line)
            if self._stuck:
                self._kill()
                break
        code = self._process.wait()
        self._process.stdout.close()
        return code

    def _guard(self, process):
        """Stops a run that has gone quiet or past its time."""
        while process.poll() is None:
            if self._stop.is_set():
                return
            idle = self.watch.idle()
            if idle or self.elapsed() >= self.limit:
                if idle and self._stuck is None and self.helps < self.max_helps and self.helper is not None:
                    self._stuck = idle
                self._kill()
                return
            time.sleep(1)

    def _read(self, line):
        try:
            event = json.loads(line)
        except ValueError:
            if line.strip():
                self.event("status", line.strip()[:TEXT_LIMIT])
            return
        part = event.get("part") or {}
        self.session = self.session or event.get("sessionID")
        kind = event.get("type")
        if kind == "text":
            self.last_text = part.get("text", "")
            if self.last_text.strip():
                self.event("think", self.last_text.strip()[-TEXT_LIMIT:])
        elif kind == "tool_use":
            state = part.get("state") or {}
            name, args, output = part.get("tool", "?"), state.get("input") or {}, str(state.get("output", ""))
            self.event("tool", f"{name} {json.dumps(args, ensure_ascii=False)[:300]}")
            self.event("result", output[-TEXT_LIMIT:])
            if name == "bash" and self.watch.is_test(args):
                self.last_tests = output
            stuck = self.watch.tool(name, args, output)
            if stuck and self.helps < self.max_helps and self.helper is not None:
                self._stuck = stuck
        elif kind == "step_finish":
            tokens = part.get("tokens") or {}
            self.tokens += int(tokens.get("output") or 0) + int(tokens.get("reasoning") or 0)
            self.steps += 1
        elif kind == "step_start":
            self._step_started = event.get("timestamp")
        elif kind == "error":
            self.event("status", "error: " + json.dumps(event.get("error") or event, ensure_ascii=False)[:TEXT_LIMIT])
        if kind == "step_finish" and self._step_started is not None and event.get("timestamp") is not None:
            self.seconds += max(0, event["timestamp"] - self._step_started) / 1000

    def _ask(self, reason):
        """One question to the helper; its answer is the next message to the agent."""
        self.helps += 1
        self.event("help", f"bloqué ({reason}) : question {self.helps}/{self.max_helps} à Claude")
        question = (
            "A small local coding model is stuck on a task and you are its senior reviewer. "
            f"Why it was stopped: {reason}.\n\n"
            f"Its task:\n{self.task}\n\n"
            f"What it has changed so far (git diff):\n{self.workspace_diff()[:12000]}\n\n"
            f"Its last test run (end):\n{self.last_tests[-3000:] or '(none yet)'}\n\n"
            f"Its last words:\n{self.last_text[-1500:]}\n\n"
            "Answer in at most 10 lines: what is wrong and how to fix it. Point at the exact line when you can. "
            "Do not write the whole solution; the model does the work. It can only read, search and edit "
            f"files and run `{self.watch.test_command or 'no command'}`: never tell it to run anything else.")
        try:
            answer = self.helper(question).strip()
        except Exception as error:
            raise RuntimeError(f"stuck ({reason}) and the help failed: {error}")
        self.event("help", "Claude : " + answer[:TEXT_LIMIT])
        return ("Advice from your senior reviewer, who looked at your work:\n" + answer +
                "\n\nApply it, run the tests again, and finish the task.")

    def workspace_diff(self):
        root = self.workspace.root
        try:
            subprocess.run(["git", "add", "-A"], cwd=root, capture_output=True, creationflags=NO_WINDOW)
            done = subprocess.run(["git", "diff", "--cached"], cwd=root, capture_output=True, text=True,
                                  encoding="utf-8", errors="replace", creationflags=NO_WINDOW)
            return done.stdout or "(nothing changed yet)"
        except OSError as error:
            return f"(no diff: {error})"

    def summary_view(self):
        return {"id": self.id, "task": self.task, "status": self.status, "summary": self.summary,
                "steps": self.steps, "tokens": self.tokens, "speed": round(self.speed, 1),
                "events": len(self.events), "limit": round(self.limit / 60), "helps": self.helps,
                "max_helps": self.max_helps, "elapsed": round(self.elapsed())}
