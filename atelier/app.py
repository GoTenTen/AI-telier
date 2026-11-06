"""The Atelier: a local page to run several model agents side by side.

Everything it keeps lives under the Atelier folder (data/), its settings
and each agent's log, and under ~/.atelier, the working copies. The only
trace it leaves in a project is one git branch per agent, atelier/<id>,
which uninstall.py removes along with the working copies.
"""

import base64
import binascii
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
import urllib.request
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import unquote

from . import claude_info, terminals
from .project import Projects
from .opencode_agent import OpenCodeAgent, Workspace, test_forms

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
DATA = os.path.join(ROOT, "data")
# Claude Code reads the instructions (CLAUDE.md) and tools (.mcp.json) of
# every folder above the one it starts in: a task's copy under the Atelier
# would make it the conductor. Tasks get their copies away from it.
# Not under AppData: started from inside the Claude app, the Atelier would see
# a private copy of AppData that the PC's other programs do not.
TASK_WORK = os.path.join(os.path.expanduser("~"), ".atelier", "work")
# Agents' copies too: OpenCode reads the instructions of the folders above.
WORK = os.path.join(os.path.expanduser("~"), ".atelier", "agents")

DEFAULTS = {
    "port": 7878,
    "projects": {
        "LaMenace": {"path": "C:/Dev/LaMenace", "test": ["bash", "./tools/test.sh"], "serve": ["rojo", "serve"]},
    },
    "ollama": {"url": "http://127.0.0.1:11434", "model": "hf.co/ornith-ai/Ornith-1.5-9B-GGUF:Q5_K_M"},
    # The local model. Bonsai's fast file needs PrismML's own llama.cpp; it
    # thinks in circles at its default effort, hence "medium". One agent at a
    # time keeps llama.cpp under 10 GB of the card. Its working memory is
    # stored in 8 bits: 80k tokens in 8.7 GB measured, where 40k in 16 bits
    # took 8.5 GB and was too small (OpenCode summed up the conversation every
    # few files and the agent read them again, never writing).
    "llama": {"server": "C:/Dev/tools-ext/llama-prism/llama-server.exe",
              "model": "C:/Dev/tools-ext/models/Ternary-Bonsai-2-27B-PTQ1_0.gguf",
              "args": ["--reasoning-effort", "medium", "-fa", "on", "-ctk", "q8_0", "-ctv", "q8_0"],
              "port": 8080, "parallel": 1, "context": 81920},
    # OpenCode runs each agent; a stuck agent asks this Claude model one question.
    "opencode": os.path.join(ROOT, "vendor", "opencode", "opencode.exe"),
    "helper_model": "opus",
    # Claude Code, the conductor: its own installer puts it here.
    "claude": os.path.join(os.path.expanduser("~"), ".local", "bin", "claude.exe"),
    # Chosen from the page's side panel; "" means Claude Code's own default,
    # and the first project for "project".
    "settings": {"claude_model": "", "claude_effort": "", "agent_effort": "medium", "project": ""},
}

# A task's Claude Code session gets the local agents through the Atelier's
# MCP server, started with --task: these tools only, allowed without asking.
MCP_SERVER = os.path.join(ROOT, "mcp_server.py")
AGENT_TOOLS = ["spawn_agent", "wait_agent", "list_agents", "agent_log", "agent_diff", "stop_agent", "discard_agent"]
DELEGATE = (
    "Local agents: the atelier tools (spawn_agent, list_agents, agent_log, agent_diff, stop_agent, "
    "discard_agent) run a local model (Bonsai 27B, through OpenCode) on the user's graphics card, for free, "
    "one at a time: the others wait their turn. The model only runs when the user starts it: if "
    "spawn_agent says it is off, do that piece yourself, and never start it. Claude subagents (the Agent tool) spend the user's paid "
    "quota: delegate to local agents first. "
    "One local agent per major feature, in single file: never two at once. Spawn the next one only once "
    "the previous one is done, reviewed and merged (or discarded), so each starts from the last result and "
    "the history reads one feature after another. Give each a title of 3 to 6 words naming its feature: "
    "the user reads it on the agent's column. Give each ONE precise piece of work: the files to read and "
    "change, the expected result, and how to check it (it can run the project's tests). Its memory is "
    "small: past about 3 files or 40 000 characters to understand, OpenCode sums up the conversation, the "
    "agent forgets the files and reads them again, round and round, without writing (a 6-group test suite "
    "over 8 files failed that way). Keep each piece to 1 or 2 files to change and few to read: split a big "
    "piece into several agents (one test group each), and paste into its instructions the few signatures, "
    "lines or values it needs instead of sending it to read long files. Write its "
    "instructions in English. Commit your own work before spawning one: it starts from your branch's last "
    "commit. Wait for an agent with wait_agent: it returns the moment the agent is done, failed or "
    "stopped (call it again while it says the agent still works); never wait for a commit on its branch, "
    "a failed agent makes none. When one is done, read agent_diff; if it is right, bring it in with "
    "`git merge --no-edit atelier/<its id>`, then discard_agent; if it is wrong, discard it and do that "
    "piece yourself. Use a Claude subagent only for a piece a local agent failed at, or one too big or too "
    "subtle for a small model. In your final report, list the local agents by title and say what each did.")
PROJECT_NAME = re.compile(r"^[\w][\w .'-]{0,39}$")


class NeedsGit(ValueError):
    """The folder is not a git repository with a commit yet: the page offers to make it one."""

# What the side panel offers. Claude Code takes these as --model / --effort.
CLAUDE_MODELS = {"": "par défaut", "opus": "Opus 5.5", "sonnet": "Sonnet 5.5", "haiku": "Haiku 5.5",
                 "claude-fable-5-1": "Fable 5.1"}
CLAUDE_EFFORTS = {"": "par défaut", "low": "bas", "medium": "moyen", "high": "haut", "xhigh": "très haut",
                  "max": "max"}
# A local agent's effort is how many minutes it may work before giving up.
AGENT_EFFORTS = {"low": 10, "medium": 30, "high": 60}
AGENT_LABELS = {"low": "bas", "medium": "moyen", "high": "haut"}


def load_config():
    os.makedirs(DATA, exist_ok=True)
    path = os.path.join(DATA, "config.json")
    if not os.path.exists(path):
        with open(path, "w", encoding="utf-8") as handle:
            json.dump(DEFAULTS, handle, indent=2)
    with open(path, encoding="utf-8") as handle:
        config = json.load(handle)
    for key, value in DEFAULTS.items():
        config.setdefault(key, json.loads(json.dumps(value)))  # a copy: the defaults stay as they are
    config["settings"] = {**DEFAULTS["settings"], **config["settings"]}
    for name, project in DEFAULTS["projects"].items():  # keys added since the config was written
        if name in config["projects"]:
            config["projects"][name] = {**project, **config["projects"][name]}
    return config


def save_config(**changes):
    """Keeps the side panel's choices and projects in data/config.json for the next start."""
    path = os.path.join(DATA, "config.json")
    try:
        with open(path, encoding="utf-8") as handle:
            stored = json.load(handle)
    except (OSError, ValueError):
        stored = dict(DEFAULTS)
    stored.update(changes)
    os.makedirs(DATA, exist_ok=True)
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(stored, handle, indent=2)


def gpu():
    """The graphics card's memory and load, or None without nvidia-smi."""
    try:
        done = subprocess.run(["nvidia-smi", "--query-gpu=name,memory.used,memory.total,utilization.gpu",
                               "--format=csv,noheader,nounits"], capture_output=True, text=True, timeout=5,
                              creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        name, used, total, load = [part.strip() for part in done.stdout.splitlines()[0].split(",")]
        return {"name": name, "used": int(used), "total": int(total), "load": int(load)}
    except (OSError, subprocess.TimeoutExpired, ValueError, IndexError):
        return None


# Started without a console (Atelier.pyw), every command-line program run
# from here would open a terminal window of its own on Windows 11.
NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)


def git(*args, cwd):
    done = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, encoding="utf-8",
                          errors="replace", creationflags=NO_WINDOW)
    if done.returncode != 0:
        raise RuntimeError(done.stderr.strip() or done.stdout.strip())
    return done.stdout


def git_value(*args, cwd):
    """git's answer, or "" when it has none (an unset config key)."""
    try:
        return git(*args, cwd=cwd).strip()
    except RuntimeError:
        return ""


class Backend:
    """The local model: llama.cpp when it is there (agents really run side
    by side), Ollama otherwise (they take turns). One model loaded, ever."""

    def __init__(self, config):
        self.config = config
        self.kind = "off"
        self.url = ""
        model = config["llama"].get("model", "")
        self.file = model if model and os.path.isfile(model) else None
        self.model = os.path.splitext(os.path.basename(self.file))[0] if self.file else config["ollama"]["model"]
        self.process = None
        self.note = "modèle arrêté"

    def _get(self, url, timeout=3):
        with urllib.request.urlopen(url, timeout=timeout) as response:
            return response.read()

    def _ollama_blob(self):
        """The model file Ollama already downloaded, so llama.cpp needs no copy."""
        try:
            done = subprocess.run(["ollama", "show", "--modelfile", self.model], capture_output=True,
                                  text=True, encoding="utf-8", errors="replace", timeout=30,
                                  creationflags=NO_WINDOW)
        except (OSError, subprocess.TimeoutExpired):
            return None
        for line in done.stdout.splitlines():
            if line.startswith("FROM ") and os.path.isfile(line[5:].strip()):
                return line[5:].strip()
        return None

    def _unload_ollama(self):
        """Frees the card if Ollama holds the model. Only then: asked to unload
        a model it does not hold, Ollama would first load it."""
        try:
            loaded = json.loads(self._get(self.config["ollama"]["url"] + "/api/ps"))
        except (OSError, ValueError):
            return
        if not any(m.get("name") == self.model or m.get("model") == self.model for m in loaded.get("models", [])):
            return
        body = json.dumps({"model": self.model, "keep_alive": 0}).encode()
        try:
            urllib.request.urlopen(urllib.request.Request(self.config["ollama"]["url"] + "/api/generate",
                                                          data=body), timeout=30).read()
        except OSError:
            pass

    @property
    def ready(self):
        return self.kind in ("llama.cpp", "ollama")

    def start(self):
        self.kind, self.note = "starting", "démarrage du modèle…"
        llama = self.config["llama"]
        # A llama.cpp already on the port (a test, an Atelier that did not
        # stop): use it. Starting another would load the model a second time,
        # and Windows would let both listen on the same port.
        try:
            self._get(f"http://127.0.0.1:{llama['port']}/health")
            self.kind, self.url = "llama.cpp", f"http://127.0.0.1:{llama['port']}"
            self.note = "llama.cpp, déjà lancé"
            print("Atelier: llama.cpp is already running; using it")
            return
        except OSError:
            pass
        blob = (self.file or self._ollama_blob()) if os.path.isfile(llama["server"]) else None
        if blob:
            print("Atelier: freeing the card from Ollama if needed")
            self._unload_ollama()
            print("Atelier: starting llama.cpp")
            flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
            self.process = subprocess.Popen(
                [llama["server"], "-m", blob, "--port", str(llama["port"]), "--host", "127.0.0.1",
                 "-ngl", "99", "--parallel", str(llama["parallel"]), "-c", str(llama["context"]), "--kv-unified",
                 "--jinja", *llama.get("args", [])],
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=flags)
            self.kind, self.url = "llama.cpp", f"http://127.0.0.1:{llama['port']}"
            for _ in range(120):
                try:
                    self._get(self.url + "/health")
                    print("Atelier: llama.cpp is ready")
                    self.note = (f"llama.cpp, {llama['parallel']} agents en même temps" if llama["parallel"] > 1
                                 else "llama.cpp, un agent à la fois")
                    return
                except OSError:
                    time.sleep(1)
            self.stop()
            self.kind, self.note = "starting", "llama.cpp ne répond pas, passage à Ollama"
        try:
            self._get(self.config["ollama"]["url"] + "/api/tags")
            self.kind, self.url = "ollama", self.config["ollama"]["url"]
            self.note = "Ollama, les agents passent un par un"
        except OSError:
            self.kind, self.note = "none", "pas de modèle local : lance Ollama"

    def stop(self):
        if self.process is not None:
            self.process.terminate()
            self.process = None
        self.kind, self.url, self.note = "off", "", "modèle arrêté"

    def view(self):
        return {"kind": self.kind, "note": self.note, "model": self.model}


class Atelier:
    def __init__(self, config, opencode=None, helper=None):
        """opencode: how to start OpenCode (tests pass a fake one).
        helper: question -> answer for a stuck agent (default: Claude Code)."""
        self.config = config
        self.backend = Backend(config)
        self.projects = Projects(config, DATA)
        self.opencode = opencode or [config["opencode"]]
        self.helper = helper or self.ask_claude
        self.agents = {}
        # As many agents work at once as llama.cpp has slots; the others wait.
        self.slots = threading.Semaphore(max(1, int(config["llama"].get("parallel", 1))))
        self.lock = threading.Lock()
        # Set from the page's stop button: the launcher then shuts everything down.
        self.quit = threading.Event()
        self.terminals = {}
        self.terminal_spawn = None  # tests swap in a fake pseudo-console
        self.tasks = self._load_tasks()
        # When the page last asked for news: it asks every second and a half
        # while its window is open, so a long silence means it was closed.
        self.last_seen = None
        self._gpu = (0.0, None)  # (when, reading): nvidia-smi is slow to ask every second
        self._models = {}  # terminal id -> when its conversation was last read
        self.account = None  # the Claude account, asked once in the background (it takes a second)
        threading.Thread(target=self._ask_account, daemon=True).start()
        self.usage = None  # the plan's limits, as /usage shows them, read every 5 minutes
        self._usage_now = threading.Event()
        threading.Thread(target=self._watch_usage, daemon=True).start()

    def start_model(self):
        """The player's choice: the model takes the graphics card, so it never
        starts by itself. Loading takes a while: in the background."""
        with self.lock:
            if self.backend.ready or self.backend.kind == "starting":
                return self.backend.view()
            self.backend.kind, self.backend.note = "starting", "démarrage du modèle…"
        threading.Thread(target=self.backend.start, daemon=True).start()
        return self.backend.view()

    def stop_model(self):
        with self.lock:
            if self.backend.kind == "starting":
                raise ValueError("le modèle est en train de démarrer : attends qu'il soit prêt")
            if any(agent.status in ("queued", "running") for agent in self.agents.values()):
                raise ValueError("un agent local travaille encore : arrête-le d'abord")
            self.backend.stop()
        return self.backend.view()

    def _ask_account(self):
        self.account = claude_info.account(self.config.get("claude", ""))

    USAGE_EVERY = 300

    def _watch_usage(self):
        while not self.quit.is_set():
            self.check_usage()
            self._usage_now.wait(self.USAGE_EVERY)
            self._usage_now.clear()

    def check_usage(self):
        # Outside the Atelier's folder: there it would read the conductor's instructions and tools.
        limits = claude_info.usage(self.config.get("claude", ""), os.path.join(os.path.dirname(TASK_WORK), "usage"),
                                   env=terminals.clean_env())
        if limits is not None:
            self.usage = {"limits": limits, "checked": time.time()}
        return self.usage

    def refresh_usage(self):
        """The page asked: read it again now, in the background."""
        self._usage_now.set()

    NOTES = os.path.join(HERE, "notes")

    def opencode_env(self, ident, project):
        """OpenCode's environment for one agent: its own config (the local model,
        what it may do, the notes it reads first) and the Atelier's folders."""
        settings = self.config["projects"][project]
        test = " ".join(settings.get("test") or [])
        bash = {"*": "deny", **{form: "allow" for form in sorted(test_forms(test))}}
        notes = [os.path.join(self.NOTES, "agent.md")]
        if settings.get("serve"):  # a Roblox project (Rojo)
            notes.append(os.path.join(self.NOTES, "luau.md"))
        llama = self.config["llama"]
        # OpenCode sums up the conversation as it nears this limit, but its
        # count runs behind llama.cpp's: told the real size, it overflowed
        # (42 482 tokens sent to a 40 960 context). Hence a fifth of margin.
        context = int(llama["context"]) // max(1, int(llama["parallel"])) * 4 // 5
        model = {"name": self.backend.model, "tool_call": True, "reasoning": True,
                 "limit": {"context": context, "output": 16384}}
        config = {
            "$schema": "https://opencode.ai/config.json", "autoupdate": False, "share": "disabled",
            "provider": {"local": {"npm": "@ai-sdk/openai-compatible", "name": "Local",
                                   "options": {"baseURL": self.backend.url + "/v1", "apiKey": "EMPTY"},
                                   "models": {"agent": model}}},
            "model": "local/agent", "small_model": "local/agent", "instructions": notes,
            "permission": {"edit": "allow", "read": "allow", "bash": bash, "webfetch": "deny",
                           "external_directory": "deny"},
        }
        home = os.path.join(DATA, "opencode")
        path = os.path.join(home, "agents", ident + ".json")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as handle:
            json.dump(config, handle, indent=1)
        env = terminals.clean_env()
        env = {k: v for k, v in env.items() if not k.startswith("CLAUDE")}
        # OpenCode runs its commands in $SHELL, else in PowerShell, where the
        # project's `bash ./tools/test.sh` does not exist. Started from the
        # Atelier's icon there is no $SHELL: hand it Git Bash.
        bash_path = terminals.git_bash()
        if bash_path:
            env.update(SHELL=bash_path, OPENCODE_GIT_BASH_PATH=bash_path)
        # OpenCode takes its folder from PWD, which a Git Bash parent sets to its own.
        env.update(OPENCODE_CONFIG=path, OPENCODE_DISABLE_AUTOUPDATE="1",
                   XDG_CONFIG_HOME=os.path.join(home, "config"), XDG_DATA_HOME=os.path.join(home, "data"),
                   XDG_CACHE_HOME=os.path.join(home, "cache"), XDG_STATE_HOME=os.path.join(home, "state"))
        return env

    def ask_claude(self, question):
        """One question from a stuck agent, answered by Claude Code without
        tools: everything it needs is in the question."""
        folder = os.path.join(os.path.dirname(TASK_WORK), "help")  # away from the conductor's CLAUDE.md
        os.makedirs(folder, exist_ok=True)
        claude = self.config.get("claude", "")
        if not os.path.isfile(claude):
            raise RuntimeError("Claude Code is not installed")
        done = subprocess.run([claude, "-p", "--model", self.config.get("helper_model") or "opus"],
                              input=question, cwd=folder, env=terminals.clean_env(), capture_output=True,
                              text=True, encoding="utf-8", errors="replace", timeout=300, creationflags=NO_WINDOW)
        if done.returncode != 0 or not done.stdout.strip():
            raise RuntimeError((done.stderr or done.stdout).strip()[:300] or "no answer")
        return done.stdout

    def worktree(self, project, ident, where=None, name=None, source=None):
        """A new copy on branch atelier/<ident>, from the project's current
        commit, or from a task's (source: its copy)."""
        repo = source or self.config["projects"][project]["path"]
        where = where or WORK
        folder = os.path.join(where, name or ident)
        os.makedirs(where, exist_ok=True)
        git("worktree", "add", "-b", f"atelier/{ident}", folder, "HEAD", cwd=repo)
        return folder

    def active_project(self):
        projects = self.config["projects"]
        chosen = self.config["settings"].get("project", "")
        return chosen if chosen in projects else next(iter(projects), None)

    TITLE_LIMIT = 60

    def spawn(self, task, project=None, parent=None, title=None):
        """A local agent. With a parent (a task's id) it works for that task:
        from its branch, and that task's session reviews and merges it. Its
        title is what its column shows; without one, the task's first line."""
        source = None
        if parent:
            if parent not in self.tasks:
                raise ValueError("unknown task: " + str(parent))
            project, source = self.tasks[parent]["project"], self.tasks[parent]["folder"]
        project = project or self.active_project()
        if project not in self.config["projects"]:
            raise ValueError("unknown project: " + str(project))
        if not task or not task.strip():
            raise ValueError("a task is needed")
        if not self.backend.ready:
            raise ValueError("le modèle local est arrêté : lance-le dans l'onglet Modèle")
        ident = time.strftime("%m%d-%H%M%S") + "-" + uuid.uuid4().hex[:4]
        folder = self.worktree(project, ident, source=source)
        settings = self.config["projects"][project]
        workspace = Workspace(folder, settings.get("test"))
        minutes = AGENT_EFFORTS[self.config["settings"]["agent_effort"]]
        env = {**self.opencode_env(ident, project), "PWD": folder}
        agent = OpenCodeAgent(ident, task.strip(), workspace, self.opencode, env, "local/agent",
                              helper=self.helper, on_change=self.save, limit=minutes * 60)
        agent.project, agent.parent = project, parent
        agent.title = (str(title or "").strip() or task.strip().splitlines()[0])[:self.TITLE_LIMIT]
        with self.lock:
            self.agents[ident] = agent
        threading.Thread(target=self._run, args=(agent,), daemon=True).start()
        return agent

    def _run(self, agent):
        with self.slots:
            agent.run()
        if agent.status == "done":
            try:
                git("add", "-A", cwd=agent.workspace.root)
                git("commit", "-m", "Atelier agent: " + agent.summary.splitlines()[0][:70],
                    "--allow-empty", cwd=agent.workspace.root)
            except RuntimeError as error:
                agent.event("status", "could not commit: " + str(error))
        self.save(agent)

    def save(self, agent):
        folder = os.path.join(DATA, "agents")
        os.makedirs(folder, exist_ok=True)
        with open(os.path.join(folder, agent.id + ".json"), "w", encoding="utf-8") as handle:
            json.dump({**self.agent_view(agent), "events": agent.events}, handle, ensure_ascii=False)

    @staticmethod
    def agent_view(agent):
        return {**agent.summary_view(), "project": getattr(agent, "project", ""),
                "parent": getattr(agent, "parent", None), "title": getattr(agent, "title", "")}

    def agent_status(self, ident):
        """How an agent stands, light enough to ask every few seconds: its view
        and the end of its log (why it stopped, when it has)."""
        agent = self.agents[ident]
        last = [f"{e['kind']}: {e['text'][-400:]}" for e in agent.events[-6:]]
        return {**self.agent_view(agent), "last": last}

    def diff(self, ident):
        agent = self.agents[ident]
        root = agent.workspace.root
        git("add", "-A", cwd=root)
        staged = git("diff", "--cached", "--stat", cwd=root) + "\n" + git("diff", "--cached", cwd=root)
        committed = git("diff", "HEAD~1", "--stat", cwd=root) if agent.status == "done" else ""
        return (committed + staged).strip() or "(no change)"

    def discard(self, ident):
        agent = self.agents.pop(ident)
        agent.stop()
        repo = self.config["projects"][agent.project]["path"]
        try:
            git("worktree", "remove", "--force", agent.workspace.root, cwd=repo)
        except RuntimeError:
            shutil.rmtree(agent.workspace.root, ignore_errors=True)
            git("worktree", "prune", cwd=repo)
        try:
            git("branch", "-D", f"atelier/{ident}", cwd=repo)
        except RuntimeError:
            pass
        log = os.path.join(DATA, "agents", ident + ".json")
        if os.path.exists(log):
            os.remove(log)

    def claude_argv(self, *extra):
        claude = self.config.get("claude", "")
        if not os.path.isfile(claude):
            raise ValueError("Claude Code is not installed at " + claude)
        argv = [claude]
        settings = self.config["settings"]
        if settings["claude_model"]:
            argv += ["--model", settings["claude_model"]]
        if settings["claude_effort"]:
            argv += ["--effort", settings["claude_effort"]]
        return argv + list(extra)

    def open_terminal(self, kind, cwd=ROOT, argv=None, title=None):
        """A terminal inside the window: Claude Code in the Atelier's folder,
        where it finds its instructions (CLAUDE.md) and its tools
        (.mcp.json), or a shell. Tasks pass their own folder and command."""
        if kind == "claude":
            title, argv = title or "Claude Code", argv or self.claude_argv()
        elif kind == "shell":
            title, argv = "Terminal", terminals.shell_command()
        else:
            raise ValueError("unknown terminal: " + str(kind))
        terminal = terminals.Terminal(title, argv, cwd, spawn=self.terminal_spawn)
        terminal.kind = kind
        if kind == "claude":
            terminal.model = self.config["settings"]["claude_model"]
            terminal.effort = self.config["settings"]["claude_effort"]
        with self.lock:
            self.terminals[terminal.id] = terminal
        return terminal

    # --- Tasks: one Claude Code session per task, side by side ------------
    #
    # Each task gets its own working copy of the project (data/work/<id>) on
    # its own branch (atelier/<id>), started from the project's current
    # branch, so sessions never step on each other. Closing a task's panel
    # pauses it; its copy and its conversation stay until it is deleted.

    def _load_tasks(self):
        try:
            with open(os.path.join(DATA, "tasks.json"), encoding="utf-8") as handle:
                stored = json.load(handle)
        except (OSError, ValueError):
            return {}
        return {t["id"]: t for t in stored if os.path.isdir(t["folder"])}

    def _save_tasks(self):
        os.makedirs(DATA, exist_ok=True)
        with open(os.path.join(DATA, "tasks.json"), "w", encoding="utf-8") as handle:
            json.dump([{k: v for k, v in t.items() if k != "terminal"} for t in self.tasks.values()],
                      handle, ensure_ascii=False, indent=1)

    # Images pasted into the new task window: kept next to the tasks' copies,
    # never inside one, so they cannot end up committed.
    IMAGE_KINDS = [(b"\x89PNG\r\n\x1a\n", "png"), (b"\xff\xd8\xff", "jpg"), (b"GIF8", "gif")]
    IMAGE_LIMIT = 10 * 1024 * 1024
    IMAGE_COUNT = 10

    @classmethod
    def decode_images(cls, images):
        """[(bytes, extension)] from the page's base64 images, or ValueError."""
        if not images:
            return []
        if not isinstance(images, list) or len(images) > cls.IMAGE_COUNT:
            raise ValueError(f"at most {cls.IMAGE_COUNT} images")
        decoded = []
        for image in images:
            data = image.get("data", "") if isinstance(image, dict) else ""
            data = data.split(",", 1)[1] if data.startswith("data:") else data
            try:
                raw = base64.b64decode(data, validate=True)
            except (binascii.Error, ValueError):
                raise ValueError("an image could not be read")
            if len(raw) > cls.IMAGE_LIMIT:
                raise ValueError("an image is over 10 MB")
            kind = next((ext for magic, ext in cls.IMAGE_KINDS if raw.startswith(magic)), None)
            if kind is None and raw[:4] == b"RIFF" and raw[8:12] == b"WEBP":
                kind = "webp"
            if kind is None:
                raise ValueError("only PNG, JPEG, GIF and WebP images")
            decoded.append((raw, kind))
        return decoded

    @staticmethod
    def images_folder(ident):
        return os.path.join(os.path.dirname(TASK_WORK), "images", ident)

    def _task_session(self, task, resume):
        brief = (f"You work on one task in your own git working copy, on branch {task['branch']}, "
                 f"started from {task['base_branch'] or task['base']}. Other sessions work on other tasks "
                 "in parallel, each on its own branch. Stay on your branch and commit your work there, "
                 "following the project's rules. Never merge into another branch and never push: the "
                 "user decides that. Speak French to the user.\n\n" + DELEGATE)
        extra = ["--continue"] if resume else []
        if task.get("images"):  # readable without asking: they belong to the task
            extra = ["--add-dir", self.images_folder(task["id"]), *extra]
        tools = ["--mcp-config", self._task_tools(task),
                 "--allowedTools", ",".join("mcp__atelier__" + name for name in AGENT_TOOLS)]
        argv = self.claude_argv("--append-system-prompt", brief, "-n", task["title"], *tools, *extra)
        if not resume:
            message = task["task"]
            if task.get("images"):
                message += "\n\nAttached images (look at each one):\n" + "\n".join("- " + i for i in task["images"])
            argv += ["--", message]  # "--add-dir" takes several folders: it would swallow the task
        terminal = self.open_terminal("claude", cwd=task["folder"], argv=argv, title=task["title"])
        terminal.task = task["id"]
        task["terminal"] = terminal.id
        return terminal

    @staticmethod
    def _task_tools_file(ident):
        return os.path.join(DATA, "mcp", ident + ".json")

    def _task_tools(self, task):
        """The MCP config that gives a task's session its local agents. The
        task's copy is outside the Atelier: it does not see .mcp.json there."""
        path = self._task_tools_file(task["id"])
        os.makedirs(os.path.dirname(path), exist_ok=True)
        python = sys.executable
        if os.path.basename(python).lower() == "pythonw.exe":  # the server speaks over its console streams
            python = os.path.join(os.path.dirname(python), "python.exe")
        with open(path, "w", encoding="utf-8") as handle:
            json.dump({"mcpServers": {"atelier": {"command": python, "args": [MCP_SERVER, "--task", task["id"]]}}},
                      handle, indent=1)
        return path

    def _free_slot(self):
        """The first of tache-1, tache-2… no task holds. Claude Code asks once
        per folder whether to trust it: reusing a few fixed folders means it
        asks once per slot, not once per task."""
        used = {os.path.normcase(t["folder"]) for t in self.tasks.values()}
        number = 1
        while True:
            name = f"tache-{number}"
            folder = os.path.join(TASK_WORK, name)
            if os.path.normcase(folder) not in used and not os.path.exists(folder):
                return name
            number += 1

    def run_task_tests(self, ident):
        task = self.tasks[ident]
        command = self.config["projects"][task["project"]].get("test")
        if not command:
            raise ValueError("no tests for " + task["project"])
        return self.projects.run_tests_at("task:" + ident, task["folder"], command)

    def start_task(self, task, project=None, images=None):
        project = project or self.active_project()
        if project not in self.config["projects"]:
            raise ValueError("unknown project: " + str(project))
        if not task or not task.strip():
            raise ValueError("a task is needed")
        pictures = self.decode_images(images)
        self.claude_argv()  # Claude Code missing: say so before making a copy
        repo = self.config["projects"][project]["path"]
        ident = time.strftime("%m%d-%H%M%S") + "-" + uuid.uuid4().hex[:4]
        base = git("rev-parse", "HEAD", cwd=repo).strip()
        base_branch = git("branch", "--show-current", cwd=repo).strip()
        folder = self.worktree(project, ident, TASK_WORK, self._free_slot())
        first = task.strip().splitlines()[0]
        entry = {"id": ident, "project": project, "task": task.strip(),
                 "title": first[:60] + ("…" if len(first) > 60 else ""), "branch": f"atelier/{ident}",
                 "base": base, "base_branch": base_branch, "folder": folder, "created": time.time()}
        if pictures:
            where = self.images_folder(ident)
            os.makedirs(where, exist_ok=True)
            entry["images"] = []
            for number, (raw, kind) in enumerate(pictures, 1):
                path = os.path.join(where, f"image-{number}.{kind}")
                with open(path, "wb") as handle:
                    handle.write(raw)
                entry["images"].append(path)
        with self.lock:
            self.tasks[ident] = entry
        self._save_tasks()
        self._task_session(entry, resume=False)
        return self.task_view(entry)

    def resume_task(self, ident):
        task = self.tasks[ident]
        terminal = self.terminals.get(task.get("terminal") or "")
        if terminal is None or not terminal.alive:
            self._task_session(task, resume=True)
        return self.task_view(task)

    def task_diff(self, ident):
        task = self.tasks[ident]
        root = task["folder"]
        git("add", "-A", "-N", cwd=root)  # new files show too, nothing is staged
        log = git("log", "--oneline", f"{task['base']}..HEAD", cwd=root).strip()
        diff = git("diff", "--stat", task["base"], cwd=root) + "\n" + git("diff", task["base"], cwd=root)
        return ((("Commits:\n" + log + "\n\n") if log else "") + diff).strip() or "(no change)"

    def discard_task(self, ident):
        task = self.tasks.pop(ident)
        terminal = self.terminals.pop(task.get("terminal") or "", None)
        if terminal is not None:
            terminal.close()
        for agent in [a for a in list(self.agents.values()) if getattr(a, "parent", None) == ident]:
            self.discard(agent.id)
        if os.path.exists(self._task_tools_file(ident)):
            os.remove(self._task_tools_file(ident))
        repo = self.config["projects"][task["project"]]["path"]
        for _ in range(10):  # the session just closed may still hold its folder for a moment
            try:
                git("worktree", "remove", "--force", task["folder"], cwd=repo)
                break
            except RuntimeError:
                time.sleep(0.3)
        else:
            shutil.rmtree(task["folder"], ignore_errors=True)
            git("worktree", "prune", cwd=repo)
        try:
            git("branch", "-D", task["branch"], cwd=repo)
        except RuntimeError:
            pass
        shutil.rmtree(self.images_folder(ident), ignore_errors=True)
        self._save_tasks()

    def task_view(self, task):
        terminal = self.terminals.get(task.get("terminal") or "")
        running = terminal is not None and terminal.alive
        status = git("status", "--porcelain", cwd=task["folder"]) if os.path.isdir(task["folder"]) else ""
        try:
            commits = int(git("rev-list", "--count", f"{task['base']}..HEAD", cwd=task["folder"]).strip())
        except (RuntimeError, ValueError, OSError):
            commits = 0
        return {"id": task["id"], "project": task["project"], "task": task["task"], "title": task["title"],
                "branch": task["branch"], "base_branch": task["base_branch"], "running": running,
                "terminal": task.get("terminal") if running else None, "commits": commits,
                "changes": len(status.splitlines()), "tests": self.projects.run_view("task:" + task["id"]),
                "worked": round(task.get("worked", 0) + (terminal.worked if terminal is not None else 0)),
                "elapsed": round(time.time() - task["created"])}

    def _bank_work(self, terminal):
        """A task's session is closing: keep the time it worked."""
        task = self.tasks.get(terminal.task or "")
        if task is not None and task.get("terminal") == terminal.id:
            task["worked"] = task.get("worked", 0) + terminal.worked
            task["terminal"] = None
            self._save_tasks()

    def close_terminal(self, ident):
        terminal = self.terminals.pop(ident)
        terminal.close()
        self._bank_work(terminal)

    def close_all(self):
        for terminal in list(self.terminals.values()):
            terminal.close()
            self._bank_work(terminal)
        self.terminals.clear()

    def change_settings(self, changes):
        settings = dict(self.config["settings"])
        for key, value in changes.items():
            allowed = {"claude_model": CLAUDE_MODELS, "claude_effort": CLAUDE_EFFORTS,
                       "agent_effort": AGENT_EFFORTS, "project": self.config["projects"]}.get(key)
            if allowed is None or value not in allowed:
                raise ValueError(f"bad setting: {key} = {value}")
            settings[key] = value
        self.config["settings"] = settings
        save_config(settings=settings)
        return settings

    # --- Projects: any folder under git --------------------------------------

    def add_project(self, name, path, test="", roblox=False, init=False):
        """Adds a folder as a project and makes it the current one. Tasks and
        agents need git (each gets its own copy and branch): a folder without
        it is only made a repository when the page asks (init), after asking."""
        name = (name or "").strip()
        if not PROJECT_NAME.match(name):
            raise ValueError("a name of 1 to 40 letters, digits, spaces, - or _")
        if name in self.config["projects"]:
            raise ValueError("there is already a project called " + name)
        raw = (path or "").strip().strip('"')
        path = os.path.normpath(os.path.expanduser(raw))
        if not raw or not os.path.isabs(path) or not os.path.isdir(path):
            raise ValueError("no such folder: " + raw)
        top = git_value("rev-parse", "--show-toplevel", cwd=path)
        path = os.path.normpath(top) if top else path  # a folder inside a repository: the repository
        for other, settings in self.config["projects"].items():
            if os.path.normcase(os.path.normpath(settings["path"])) == os.path.normcase(path):
                raise ValueError(f"this folder is already the project {other}")
        if not top:
            if not init:
                raise NeedsGit("this folder is not under git yet")
            git("init", "-q", cwd=path)
        try:
            git("rev-parse", "--verify", "HEAD", cwd=path)
        except RuntimeError:
            if not init:
                raise NeedsGit("this repository has no commit yet")
            git("add", "-A", cwd=path)
            who = [] if git_value("config", "user.name", cwd=path) else \
                ["-c", "user.name=Atelier", "-c", "user.email=atelier@localhost"]
            git(*who, "commit", "-q", "--allow-empty", "-m", "Start with the Atelier", cwd=path)
        entry = {"path": path.replace("\\", "/"), "test": (test or "").strip() or None}
        if roblox:
            entry["serve"] = ["rojo", "serve"]
        self.config["projects"][name] = entry
        self.config["settings"] = {**self.config["settings"], "project": name}
        save_config(projects=self.config["projects"], settings=self.config["settings"])
        return self.project_list()

    def remove_project(self, name):
        """Forgets a project; its folder is left as it is."""
        self.projects.settings(name)
        busy = [t for t in self.tasks.values() if t["project"] == name] + \
               [a for a in self.agents.values() if getattr(a, "project", "") == name]
        if busy:
            raise ValueError("delete its tasks and agents first")
        self.projects.stop_rojo(name)
        del self.config["projects"][name]
        if self.config["settings"].get("project") == name:
            self.config["settings"] = {**self.config["settings"], "project": ""}
        save_config(projects=self.config["projects"], settings=self.config["settings"])
        return self.project_list()

    def project_list(self):
        return {"current": self.active_project(),
                "projects": [{"name": name, "path": settings["path"], "roblox": bool(settings.get("serve")),
                              "test": " ".join(settings["test"]) if isinstance(settings.get("test"), list)
                              else settings.get("test") or ""}
                             for name, settings in self.config["projects"].items()]}

    def gpu(self):
        when, reading = self._gpu
        if time.time() - when > 5:
            reading = gpu()
            self._gpu = (time.time(), reading)
        return reading

    def _read_models(self):
        """Each Claude Code panel's real model, read from its conversation
        every 10 seconds (it may change with /model)."""
        now = time.time()
        for terminal in list(self.terminals.values()):
            if terminal.kind != "claude" or now - self._models.get(terminal.id, 0) < 10:
                continue
            self._models[terminal.id] = now
            found = claude_info.session_model(terminal.cwd, terminal.started, resumed=bool(terminal.task))
            if found:
                terminal.live_model = claude_info.model_label(found)

    def state(self):
        self._read_models()
        with self.lock:
            agents = [self.agent_view(a) for a in self.agents.values()]
        running = [a for a in self.agents.values() if a.status == "running"]
        return {"model": self.backend.view(), "agents": agents, "projects": list(self.config["projects"]),
                "project": self.active_project(), "project_list": self.project_list()["projects"],
                "terminals": [t.view() for t in list(self.terminals.values())],
                "tasks": [self.task_view(t) for t in list(self.tasks.values())],
                "speed": round(sum(a.speed for a in running), 1), "settings": self.config["settings"],
                "gpu": self.gpu(), "account": self.account, "usage": self.usage,
                "choices": {"claude_model": CLAUDE_MODELS, "claude_effort": CLAUDE_EFFORTS,
                            "agent_effort": {k: f"{AGENT_LABELS[k]} ({v} min)" for k, v in AGENT_EFFORTS.items()}}}


# The page's own files: the terminal drawing (xterm.js), served from here.
STATIC = {"xterm.js": "text/javascript", "addon-fit.js": "text/javascript", "xterm.css": "text/css"}


def handler_for(atelier):
    page = os.path.join(HERE, "page.html")

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def send(self, code, body, kind="application/json"):
            data = body if isinstance(body, bytes) else json.dumps(body, ensure_ascii=False).encode()
            self.send_response(code)
            self.send_header("Content-Type", kind + "; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def body(self):
            if not hasattr(self, "payload"):
                length = int(self.headers.get("Content-Length") or 0)
                self.payload = self.rfile.read(length)
            return json.loads(self.payload or b"{}")

        def do_GET(self):
            parts = [unquote(p) for p in self.path.split("?")[0].split("/") if p]
            try:
                if not parts:
                    with open(page, "rb") as handle:
                        return self.send(200, handle.read(), "text/html")
                if len(parts) == 3 and parts[:2] == ["ws", "terminal"]:
                    terminal = atelier.terminals[parts[2]]
                    return terminals.serve_socket(self, terminal)
                if len(parts) == 2 and parts[0] == "static" and parts[1] in STATIC:
                    with open(os.path.join(HERE, "static", parts[1]), "rb") as handle:
                        return self.send(200, handle.read(), STATIC[parts[1]])
                if parts == ["favicon.ico"]:
                    with open(os.path.join(ROOT, "atelier.ico"), "rb") as handle:
                        return self.send(200, handle.read(), "image/x-icon")
                if parts == ["api", "projects"]:
                    return self.send(200, atelier.project_list())
                if len(parts) == 3 and parts[:2] == ["api", "project"]:
                    return self.send(200, atelier.projects.view(parts[2]))
                if len(parts) == 4 and parts[:2] == ["api", "project"] and parts[3] == "tests":
                    return self.send(200, {"output": atelier.projects.test_output(parts[2])})
                if parts == ["api", "state"]:
                    atelier.last_seen = time.time()
                    return self.send(200, atelier.state())
                if len(parts) == 3 and parts[:2] == ["api", "agent"]:
                    agent = atelier.agents[parts[2]]
                    return self.send(200, {**agent.summary_view(), "events": agent.events})
                if len(parts) == 4 and parts[:2] == ["api", "task"] and parts[3] == "diff":
                    return self.send(200, {"diff": atelier.task_diff(parts[2])})
                if len(parts) == 4 and parts[:2] == ["api", "task"] and parts[3] == "tests":
                    atelier.tasks[parts[2]]
                    return self.send(200, {"output": atelier.projects.output_of("task:" + parts[2])})
                if len(parts) == 4 and parts[:2] == ["api", "agent"] and parts[3] == "status":
                    return self.send(200, atelier.agent_status(parts[2]))
                if len(parts) == 4 and parts[:2] == ["api", "agent"] and parts[3] == "diff":
                    return self.send(200, {"diff": atelier.diff(parts[2])})
            except KeyError:
                return self.send(404, {"error": "no such agent"})
            except ValueError as error:
                return self.send(400, {"error": str(error)})
            self.send(404, {"error": "not found"})

        def do_POST(self):
            parts = [unquote(p) for p in self.path.split("?")[0].split("/") if p]
            # Read what was sent even when the route needs none of it: on
            # Windows, closing with it unread resets the connection, and the
            # page sometimes got no answer (10053).
            try:
                self.body()
                if parts == ["api", "tasks"]:
                    body = self.body()
                    return self.send(200, atelier.start_task(body.get("task", ""), body.get("project"),
                                                             body.get("images")))
                if parts == ["api", "projects"]:
                    body = self.body()
                    return self.send(200, atelier.add_project(body.get("name"), body.get("path"), body.get("test"),
                                                              bool(body.get("roblox")), bool(body.get("init"))))
                if len(parts) == 4 and parts[:2] == ["api", "project"] and parts[3] == "remove":
                    return self.send(200, atelier.remove_project(parts[2]))
                if len(parts) == 4 and parts[:2] == ["api", "task"] and parts[3] in ("resume", "discard", "tests"):
                    if parts[3] == "resume":
                        return self.send(200, atelier.resume_task(parts[2]))
                    if parts[3] == "tests":
                        atelier.run_task_tests(parts[2])
                        return self.send(200, atelier.task_view(atelier.tasks[parts[2]]))
                    atelier.discard_task(parts[2])
                    return self.send(200, {"ok": True})
                if parts == ["api", "terminals"]:
                    return self.send(200, atelier.open_terminal(self.body().get("kind")).view())
                if len(parts) == 4 and parts[:2] == ["api", "terminal"] and parts[3] == "close":
                    atelier.close_terminal(parts[2])
                    return self.send(200, {"ok": True})
                if len(parts) == 4 and parts[:2] == ["api", "terminal"] and parts[3] == "seen":
                    atelier.terminals[parts[2]].acknowledge()
                    return self.send(200, {"ok": True})
                if len(parts) == 4 and parts[:2] == ["api", "project"]:
                    projects, name = atelier.projects, parts[2]
                    if parts[3] == "rojo-start":
                        projects.start_rojo(name)
                    elif parts[3] == "rojo-stop":
                        projects.stop_rojo(name)
                    elif parts[3] == "tests":
                        projects.run_tests(name)
                    else:
                        return self.send(404, {"error": "not found"})
                    return self.send(200, projects.view(name))
                if parts == ["api", "model", "start"]:
                    return self.send(200, atelier.start_model())
                if parts == ["api", "model", "stop"]:
                    return self.send(200, atelier.stop_model())
                if parts == ["api", "settings"]:
                    return self.send(200, atelier.change_settings(self.body()))
                if parts == ["api", "usage"]:
                    atelier.refresh_usage()
                    return self.send(200, {"ok": True})
                if parts == ["api", "quit"]:
                    atelier.quit.set()
                    return self.send(200, {"ok": True})
                if parts == ["api", "agents"]:
                    body = self.body()
                    agent = atelier.spawn(body.get("task", ""), body.get("project"), body.get("parent"),
                                          body.get("title"))
                    return self.send(200, atelier.agent_view(agent))
                if len(parts) == 4 and parts[:2] == ["api", "agent"]:
                    if parts[3] == "stop":
                        atelier.agents[parts[2]].stop()
                        return self.send(200, {"ok": True})
                    if parts[3] == "discard":
                        atelier.discard(parts[2])
                        return self.send(200, {"ok": True})
            except KeyError:
                return self.send(404, {"error": "no such agent"})
            except NeedsGit as error:
                return self.send(400, {"error": str(error), "needs_git": True})
            except (ValueError, RuntimeError) as error:
                return self.send(400, {"error": str(error)})
            self.send(404, {"error": "not found"})

    return Handler


class OwnPortServer(ThreadingHTTPServer):
    # Never share the port: on Windows the default would let a second
    # Atelier bind it too, and load the model a second time.
    allow_reuse_address = False


def serve(atelier, port):
    server = OwnPortServer(("127.0.0.1", port), handler_for(atelier))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server
