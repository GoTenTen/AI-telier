"""The Atelier, end to end, with a scripted model instead of the real one.

    python -m unittest discover -s tests -v
"""

import json
import os
import shutil
import subprocess
import tempfile
import threading
import time
import unittest
import urllib.request

import socket

import mcp_server
import sys

from atelier import app, claude_info, project, terminals
from atelier.agent import Agent, ToolError, Workspace, parse_tool


def git(*args, cwd):
    return subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, check=True).stdout


def make_repo(folder):
    os.makedirs(folder)
    git("init", "-q", "-b", "main", cwd=folder)
    git("config", "user.email", "test@example.com", cwd=folder)
    git("config", "user.name", "Test", cwd=folder)
    with open(os.path.join(folder, "hello.txt"), "w", encoding="utf-8") as handle:
        handle.write("hello\nworld\n")
    git("add", "-A", cwd=folder)
    git("commit", "-q", "-m", "first", cwd=folder)


def scripted(*replies):
    """A model that answers with these texts in turn."""
    queue = list(replies)

    def model(_messages):
        return queue.pop(0), 10, 0.5

    return model


def tool(name, **args):
    return "thinking\n```tool\n" + json.dumps({"name": name, "args": args}) + "\n```"


class WorkspaceTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        make_repo(os.path.join(self.dir, "repo"))
        self.ws = Workspace(os.path.join(self.dir, "repo"), ["python", "-c", "print('tests ok')"])

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def test_paths_stay_inside(self):
        for bad in ["../outside.txt", "..", "/etc/passwd", "C:/Windows/win.ini", "sub/../../x", ".git/config", ""]:
            with self.assertRaises(ToolError, msg=bad):
                self.ws.path(bad)
        self.assertTrue(self.ws.path("hello.txt").endswith("hello.txt"))

    def test_tools(self):
        self.assertIn("hello.txt", self.ws.list_files("."))
        self.assertNotIn(".git", self.ws.list_files("."))
        self.assertIn("1\thello", self.ws.read_file("hello.txt"))
        self.ws.write_file("src/new.luau", "return 1\n")
        self.assertIn("return 1", self.ws.read_file("src/new.luau"))
        self.ws.replace("hello.txt", "world", "there")
        self.assertIn("there", self.ws.read_file("hello.txt"))
        with self.assertRaises(ToolError):
            self.ws.replace("hello.txt", "missing", "x")
        with self.assertRaises(ToolError):
            self.ws.replace("hello.txt", "", "x")
        self.assertIn("hello.txt:1", self.ws.search("hello"))
        self.assertIn("exit code 0", self.ws.run_tests())
        self.assertIn("tests ok", self.ws.run_tests())

    def test_parse_tool(self):
        self.assertEqual(parse_tool(tool("read_file", path="a")), ("read_file", {"path": "a"}))
        self.assertIsNone(parse_tool("no block here"))
        self.assertIsNone(parse_tool("```tool\n{not json}\n```"))
        self.assertIsNone(parse_tool("```tool\n[1, 2]\n```"))
        self.assertEqual(parse_tool('```tool\n{"name": "finish"}\n```'), ("finish", {}))


class AgentTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        make_repo(os.path.join(self.dir, "repo"))
        self.ws = Workspace(os.path.join(self.dir, "repo"))

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def test_works_then_finishes(self):
        agent = Agent("a1", "write a file", self.ws, scripted(
            tool("write_file", path="out.txt", content="done"),
            tool("finish", summary="wrote out.txt")))
        agent.run()
        self.assertEqual(agent.status, "done")
        self.assertEqual(agent.summary, "wrote out.txt")
        self.assertEqual(agent.steps, 2)
        self.assertEqual(agent.tokens, 20)
        self.assertAlmostEqual(agent.speed, 20.0)
        self.assertTrue(os.path.exists(os.path.join(self.ws.root, "out.txt")))
        # Its duration stops with it.
        self.assertIsNotNone(agent.finished)
        took = agent.elapsed()
        self.assertGreaterEqual(took, 0)
        time.sleep(0.05)
        self.assertEqual(agent.elapsed(), took)
        self.assertEqual(agent.summary_view()["elapsed"], round(took))

    def test_no_duration_before_it_starts(self):
        agent = Agent("a0", "x", self.ws, scripted())
        self.assertEqual(agent.elapsed(), 0.0)

    def test_tool_errors_go_back_to_the_model(self):
        agent = Agent("a2", "t", self.ws, scripted(
            tool("read_file", path="../escape"),
            tool("finish", summary="gave up nicely")))
        agent.run()
        self.assertEqual(agent.status, "done")
        self.assertTrue(any(e["text"].startswith("ERROR") for e in agent.events))

    def test_silent_model_fails_after_three_strikes(self):
        agent = Agent("a3", "t", self.ws, scripted("hm", "hm", "hm"))
        agent.run()
        self.assertEqual(agent.status, "failed")

    def test_crashing_model_fails_cleanly(self):
        def broken(_messages):
            raise OSError("server down")
        agent = Agent("a4", "t", self.ws, broken)
        agent.run()
        self.assertEqual(agent.status, "failed")
        self.assertIn("server down", agent.events[-1]["text"])

    def test_stop(self):
        agent = Agent("a5", "t", self.ws, scripted(tool("list_files", path=".")))
        agent.stop()
        agent.run()
        self.assertEqual(agent.status, "stopped")

    def test_unknown_tool_and_bad_args(self):
        agent = Agent("a6", "t", self.ws, scripted(
            tool("rm_rf", path="."), tool("read_file", nope=1), tool("finish", summary="ok")))
        agent.run()
        errors = [e["text"] for e in agent.events if e["kind"] == "result"]
        self.assertTrue(errors[0].startswith("ERROR: unknown tool"))
        self.assertTrue(errors[1].startswith("ERROR: bad arguments"))


class AtelierTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.repo = os.path.join(self.dir, "repo")
        make_repo(self.repo)
        self.saved = (app.DATA, app.WORK, app.TASK_WORK)
        app.DATA = os.path.join(self.dir, "data")
        app.WORK = os.path.join(app.DATA, "work")
        app.TASK_WORK = os.path.join(self.dir, "tasks")
        config = {**app.DEFAULTS, "port": 0, "projects": {"Demo": {"path": self.repo, "test": None}}}
        replies = [tool("write_file", path="made.txt", content="by the agent"), tool("finish", summary="made it")]
        self.atelier = app.Atelier(config, model_factory=lambda: scripted(*replies))
        self.server = app.serve(self.atelier, 0)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        for ident in list(self.atelier.agents):
            self.atelier.discard(ident)
        app.DATA, app.WORK, app.TASK_WORK = self.saved
        shutil.rmtree(self.dir, ignore_errors=True)

    def call(self, path, body=None):
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(self.url + path, data=data, headers={"Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(request) as response:
                return json.load(response)
        except urllib.error.HTTPError as error:
            return json.load(error)

    def wait(self, ident):
        for _ in range(100):
            if self.atelier.agents[ident].status in ("done", "failed", "stopped") and \
                    os.path.exists(os.path.join(app.DATA, "agents", ident + ".json")):
                time.sleep(0.2)
                return
            time.sleep(0.05)
        self.fail("agent did not finish")

    def test_page_and_state(self):
        with urllib.request.urlopen(self.url + "/") as response:
            self.assertIn(b"Atelier", response.read())
        with urllib.request.urlopen(self.url + "/favicon.ico") as response:
            self.assertEqual(response.headers["Content-Type"].split(";")[0], "image/x-icon")
        state = self.call("/api/state")
        self.assertEqual(state["projects"], ["Demo"])
        self.assertEqual(state["agents"], [])

    def test_agent_works_on_its_own_branch(self):
        agent = self.call("/api/agents", {"task": "make a file", "project": "Demo"})
        self.wait(agent["id"])
        done = self.call(f"/api/agent/{agent['id']}")
        self.assertEqual(done["status"], "done")
        branch = f"atelier/{agent['id']}"
        self.assertIn(branch, git("branch", "--list", branch, cwd=self.repo))
        self.assertIn("made.txt", git("show", "--stat", branch, cwd=self.repo))
        self.assertFalse(os.path.exists(os.path.join(self.repo, "made.txt")), "main stays untouched")
        self.assertIn("made.txt", self.call(f"/api/agent/{agent['id']}/diff")["diff"])

    def test_discard_leaves_nothing(self):
        agent = self.call("/api/agents", {"task": "make a file", "project": "Demo"})
        self.wait(agent["id"])
        self.assertEqual(self.call(f"/api/agent/{agent['id']}/discard", {}), {"ok": True})
        self.assertEqual(git("branch", "--list", "atelier/*", cwd=self.repo).strip(), "")
        self.assertNotIn("work", git("worktree", "list", cwd=self.repo))
        self.assertEqual(self.call(f"/api/agent/{agent['id']}"), {"error": "no such agent"})

    def test_the_page_checking_in_is_noted(self):
        self.assertIsNone(self.atelier.last_seen)
        self.call("/api/state")
        self.assertAlmostEqual(self.atelier.last_seen, time.time(), delta=5)

    def test_one_atelier_per_port(self):
        with self.assertRaises(OSError):
            app.serve(self.atelier, self.server.server_address[1])

    def test_claude_terminal_reports_a_missing_install(self):
        self.atelier.config["claude"] = os.path.join(self.dir, "nowhere", "claude.exe")
        self.assertIn("not installed", self.call("/api/terminals", {"kind": "claude"})["error"])
        self.assertIn("unknown terminal", self.call("/api/terminals", {"kind": "rm"})["error"])

    def test_terminal_over_websocket(self):
        fake = FakePty()
        self.atelier.terminal_spawn = lambda argv, cwd, env, dimensions: fake.start(argv, env, dimensions)
        info = self.call("/api/terminals", {"kind": "shell"})
        self.assertEqual(info["title"], "Terminal")
        self.assertEqual([t["id"] for t in self.call("/api/state")["terminals"]], [info["id"]])
        self.assertFalse(any(k.startswith("CLAUDE_CODE_") for k in fake.env), "no inherited session markers")
        fake.output.append("hello\r\n")
        sock = socket.create_connection(("127.0.0.1", self.server.server_address[1]))
        sock.sendall((f"GET /ws/terminal/{info['id']} HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\n"
                      "Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
                      "Sec-WebSocket-Version: 13\r\n\r\n").encode())
        reader = sock.makefile("rb")
        status = reader.readline()
        self.assertIn(b"101", status)
        headers = b""
        while True:
            line = reader.readline()
            if line in (b"\r\n", b""):
                break
            headers += line
        self.assertIn(b"s3pPLMBiTxaQ9kYGzzhZRbK+xOo=", headers)
        received = ""
        deadline = time.time() + 5
        while "hello" not in received and time.time() < deadline:
            received += json.loads(terminals.read_frame(reader)[1])["data"]
        self.assertIn("hello", received)
        sock.sendall(client_frame(json.dumps({"type": "input", "data": "ls\r"})))
        sock.sendall(client_frame(json.dumps({"type": "resize", "cols": 100, "rows": 30})))
        deadline = time.time() + 5
        while (fake.written != ["ls\r"] or fake.size != (30, 100)) and time.time() < deadline:
            time.sleep(0.05)
        self.assertEqual(fake.written, ["ls\r"])
        self.assertEqual(fake.size, (30, 100))
        sock.close()
        self.assertEqual(self.call(f"/api/terminal/{info['id']}/seen", {}), {"ok": True})
        self.assertIn("error", self.call("/api/terminal/nope/seen", {}))
        self.assertEqual(self.call(f"/api/terminal/{info['id']}/close", {}), {"ok": True})
        self.assertTrue(fake.killed)
        self.assertEqual(self.call("/api/state")["terminals"], [])

    def test_side_panel_settings(self):
        state = self.call("/api/state")
        self.assertEqual(state["settings"], app.DEFAULTS["settings"])
        self.assertIn("opus", state["choices"]["claude_model"])
        self.assertIn("xhigh", state["choices"]["claude_effort"])
        self.assertIn("gpu", state)
        changed = self.call("/api/settings", {"claude_model": "sonnet", "claude_effort": "high", "agent_effort": "low"})
        self.assertEqual(changed, {"claude_model": "sonnet", "claude_effort": "high", "agent_effort": "low",
                                   "project": ""})
        with open(os.path.join(app.DATA, "config.json"), encoding="utf-8") as handle:
            self.assertEqual(json.load(handle)["settings"], changed, "kept for the next start")
        self.assertIn("error", self.call("/api/settings", {"claude_model": "gpt"}))
        self.assertIn("error", self.call("/api/settings", {"port": 1}))
        self.assertEqual(self.call("/api/state")["settings"], changed, "a refused change changes nothing")
        # A new Claude Code session starts with them...
        claude = os.path.join(self.dir, "claude.exe")
        open(claude, "w").close()
        self.atelier.config["claude"] = claude
        fake = FakePty()
        self.atelier.terminal_spawn = lambda argv, cwd, env, dimensions: fake.start(argv, env, dimensions)
        info = self.call("/api/terminals", {"kind": "claude"})
        self.assertEqual(fake.argv, [claude, "--model", "sonnet", "--effort", "high"])
        self.assertEqual((info["kind"], info["model"], info["effort"]), ("claude", "sonnet", "high"))
        # The model it really runs, once its conversation says so.
        self.assertEqual(info["live_model"], "")
        from unittest import mock
        with mock.patch.object(claude_info, "session_model", lambda folder, since, resumed=False: "claude-sonnet-5-5"):
            self.atelier._models.clear()
            self.assertEqual(self.call("/api/state")["terminals"][0]["live_model"], "Sonnet 5.5")
        self.assertIn("account", self.call("/api/state"))
        # The plan's usage: shown once read, read again when the page asks.
        limits = [{"name": "Session", "percent": 7, "resets": "31 oct. 22:30"}]
        with mock.patch.object(claude_info, "usage", lambda claude, folder, env=None: limits):
            self.atelier.check_usage()
        self.assertEqual(self.call("/api/state")["usage"]["limits"], limits)
        with mock.patch.object(claude_info, "usage", lambda claude, folder, env=None: None):
            self.atelier.check_usage()
        self.assertEqual(self.call("/api/state")["usage"]["limits"], limits, "a failed reading keeps the last one")
        self.assertEqual(self.call("/api/usage", {}), {"ok": True})
        self.call(f"/api/terminal/{info['id']}/close", {})
        # ...and a new agent gets the step budget of its effort.
        agent = self.call("/api/agents", {"task": "make a file", "project": "Demo"})
        self.assertEqual(agent["max_steps"], app.AGENT_EFFORTS["low"])
        self.wait(agent["id"])
        # Back to the defaults: Claude Code without flags.
        self.call("/api/settings", {"claude_model": "", "claude_effort": ""})
        info = self.call("/api/terminals", {"kind": "claude"})
        self.assertEqual(fake.argv, [claude])
        self.call(f"/api/terminal/{info['id']}/close", {})

    def test_tasks_run_side_by_side_on_their_own_branches(self):
        claude = os.path.join(self.dir, "claude.exe")
        open(claude, "w").close()
        self.atelier.config["claude"] = claude
        ptys = []

        def spawn(argv, cwd, env, dimensions):
            fake = FakePty()
            fake.cwd = cwd
            ptys.append(fake)
            return fake.start(argv, env, dimensions)

        self.atelier.terminal_spawn = spawn
        first = self.call("/api/tasks", {"task": "Add a shop basket\nwith two slots", "project": "Demo"})
        second = self.call("/api/tasks", {"task": "Fix the lobby music", "project": "Demo"})
        self.assertNotEqual(first["branch"], second["branch"])
        self.assertEqual(first["title"], "Add a shop basket")
        self.assertTrue(first["running"])
        for task, fake in zip((first, second), ptys):
            self.assertEqual(os.path.normcase(fake.cwd),
                             os.path.normcase(os.path.join(app.TASK_WORK, "tache-%d" % (ptys.index(fake) + 1))))
            self.assertEqual(git("branch", "--show-current", cwd=fake.cwd).strip(), task["branch"])
            self.assertIn("--append-system-prompt", fake.argv)
            self.assertIn(task["branch"], fake.argv[fake.argv.index("--append-system-prompt") + 1])
            self.assertNotIn("--continue", fake.argv)
        self.assertEqual(ptys[0].argv[-2:], ["--", "Add a shop basket\nwith two slots"], "the task is the first message")
        state = self.call("/api/state")
        self.assertEqual({t["id"] for t in state["tasks"]}, {first["id"], second["id"]})
        self.assertEqual({t["task"] for t in state["terminals"]}, {first["id"], second["id"]})

        # Work in the first copy shows in its diff, not in the other's nor in the project.
        folder = ptys[0].cwd
        with open(os.path.join(folder, "basket.txt"), "w") as handle:
            handle.write("basket")
        git("add", "basket.txt", cwd=folder)
        git("commit", "-qm", "Add the basket", cwd=folder)
        with open(os.path.join(folder, "draft.txt"), "w") as handle:
            handle.write("not committed yet")
        diff = self.call(f"/api/task/{first['id']}/diff")["diff"]
        self.assertIn("Add the basket", diff)
        self.assertIn("draft.txt", diff)
        self.assertEqual(self.call(f"/api/task/{second['id']}/diff")["diff"], "(no change)")
        self.assertFalse(os.path.exists(os.path.join(self.repo, "basket.txt")))
        view = [t for t in self.call("/api/state")["tasks"] if t["id"] == first["id"]][0]
        self.assertEqual((view["commits"], view["changes"]), (1, 1))

        # Closing the panel pauses the task; resuming continues its conversation.
        self.atelier.terminals[first["terminal"]].worked = 30.0
        self.call(f"/api/terminal/{first['terminal']}/close", {})
        view = [t for t in self.call("/api/state")["tasks"] if t["id"] == first["id"]][0]
        self.assertFalse(view["running"])
        self.assertEqual(view["worked"], 30, "its work time is kept while paused")
        self.assertGreaterEqual(view["elapsed"], 0)
        resumed = self.call(f"/api/task/{first['id']}/resume", {})
        self.assertTrue(resumed["running"])
        self.atelier.terminals[resumed["terminal"]].worked = 5.0
        view = [t for t in self.call("/api/state")["tasks"] if t["id"] == first["id"]][0]
        self.assertEqual(view["worked"], 35, "and added to after a resume")
        self.assertIn("--continue", ptys[-1].argv)
        self.assertNotIn("Add a shop basket\nwith two slots", ptys[-1].argv)

        # A restarted Atelier finds its tasks again, paused.
        again = app.Atelier(self.atelier.config)
        self.assertEqual(set(again.tasks), {first["id"], second["id"]})
        self.assertEqual(again.task_view(again.tasks[first["id"]])["worked"], 30, "kept across a restart")
        self.assertFalse(again.task_view(again.tasks[first["id"]])["running"])

        # Its own tests run in its own copy.
        self.assertIn("error", self.call(f"/api/task/{first['id']}/tests", {}), "Demo has no tests yet")
        self.atelier.config["projects"]["Demo"]["test"] = [
            sys.executable, "-c", "import os; print(os.getcwd()); print('headless: 7 passed, 0 failed')"]
        self.call(f"/api/task/{first['id']}/tests", {})
        deadline = time.time() + 20
        while time.time() < deadline:
            view = [t for t in self.call("/api/state")["tasks"] if t["id"] == first["id"]][0]
            if view["tests"]["state"] != "running":
                break
            time.sleep(0.05)
        self.assertEqual((view["tests"]["state"], view["tests"]["summary"]), ("passed", "7 ok, 0 en échec"))
        self.assertIn("tache-1", self.call(f"/api/task/{first['id']}/tests")["output"])
        self.assertIsNone([t for t in self.call("/api/state")["tasks"] if t["id"] == second["id"]][0]["tests"])

        # Deleting leaves nothing behind, and frees the folder for the next task.
        for task in (first, second):
            self.assertEqual(self.call(f"/api/task/{task['id']}/discard", {}), {"ok": True})
        self.assertEqual(git("branch", "--list", "atelier/*", cwd=self.repo).strip(), "")
        self.assertEqual(len(git("worktree", "list", cwd=self.repo).splitlines()), 1)
        self.assertEqual(self.call("/api/state")["tasks"], [])
        third = self.call("/api/tasks", {"task": "Another one", "project": "Demo"})
        self.assertTrue(ptys[-1].cwd.endswith("tache-1"), "the same folder: Claude Code trusts it already")
        self.assertNotEqual(third["branch"], first["branch"], "but a branch of its own")
        self.call(f"/api/task/{third['id']}/discard", {})
        self.assertIn("error", self.call("/api/task/nope/resume", {}))
        self.assertIn("error", self.call("/api/tasks", {"task": " ", "project": "Demo"}))

    def test_tasks_take_pasted_images(self):
        import base64
        claude = os.path.join(self.dir, "claude.exe")
        open(claude, "w").close()
        self.atelier.config["claude"] = claude
        fake = FakePty()
        self.atelier.terminal_spawn = lambda argv, cwd, env, dimensions: fake.start(argv, env, dimensions)
        png = b"\x89PNG\r\n\x1a\n" + b"pixels"
        jpeg = b"\xff\xd8\xff\xe0" + b"pixels"
        images = [{"data": "data:image/png;base64," + base64.b64encode(png).decode()},
                  {"data": base64.b64encode(jpeg).decode()}]
        task = self.call("/api/tasks", {"task": "Make the shop look like this", "project": "Demo", "images": images})
        folder = os.path.join(os.path.dirname(app.TASK_WORK), "images", task["id"])
        saved = [os.path.join(folder, "image-1.png"), os.path.join(folder, "image-2.jpg")]
        self.assertEqual([open(p, "rb").read() for p in saved], [png, jpeg])
        self.assertFalse(os.path.commonpath([folder, os.path.join(app.TASK_WORK, "tache-1")]) ==
                         os.path.join(app.TASK_WORK, "tache-1"), "never inside the copy: never committed")
        self.assertEqual(fake.argv[fake.argv.index("--add-dir") + 1], folder, "Claude may read them without asking")
        # "--add-dir" takes any number of folders: without the separator it
        # swallowed the task, and the session started with nothing to do (31/10).
        self.assertEqual(fake.argv[-2], "--")
        for path in saved:
            self.assertIn(path, fake.argv[-1], "the first message lists them")
        self.assertTrue(fake.argv[-1].startswith("Make the shop look like this"))

        # Resuming keeps access to them, without sending the task again.
        self.call(f"/api/terminal/{task['terminal']}/close", {})
        self.call(f"/api/task/{task['id']}/resume", {})
        self.assertIn("--add-dir", fake.argv)
        self.assertIn("--continue", fake.argv)

        self.call(f"/api/task/{task['id']}/discard", {})
        self.assertFalse(os.path.exists(folder), "deleted with the task")

        # Refused before anything is made.
        bad = [
            ([{"data": base64.b64encode(b"MZ not a picture").decode()}], "PNG"),
            ([{"data": "%%%"}], "could not be read"),
            ([{"data": base64.b64encode(png).decode()}] * 11, "at most"),
            ([{"data": base64.b64encode(b"\x89PNG\r\n\x1a\n" + b"x" * (10 * 1024 * 1024)).decode()}], "10 MB"),
        ]
        for images, message in bad:
            result = self.call("/api/tasks", {"task": "x", "project": "Demo", "images": images})
            self.assertIn(message, result.get("error", ""))
        self.assertEqual(self.call("/api/state")["tasks"], [])
        self.assertEqual(git("branch", "--list", "atelier/*", cwd=self.repo).strip(), "")

    def test_projects_are_any_folder(self):
        self.assertEqual(self.call("/api/projects"),
                         {"current": "Demo", "projects": [{"name": "Demo", "path": self.repo, "roblox": False, "test": ""}]})
        # A folder already under git: added as it is, and made the current project.
        other = os.path.join(self.dir, "site")
        make_repo(other)
        os.makedirs(os.path.join(other, "src"))
        added = self.call("/api/projects", {"name": "Mon site", "path": os.path.join(other, "src"),
                                            "test": "npm test", "roblox": False})
        self.assertEqual(added["current"], "Mon site")
        site = added["projects"][1]
        self.assertEqual((os.path.normcase(site["path"]), site["test"], site["roblox"]),
                         (os.path.normcase(other.replace("\\", "/")), "npm test", False),
                         "a folder inside it means the repository")
        state = self.call("/api/state")
        self.assertEqual((state["projects"], state["project"]), (["Demo", "Mon site"], "Mon site"))
        with open(os.path.join(app.DATA, "config.json"), encoding="utf-8") as handle:
            stored = json.load(handle)
        self.assertIn("Mon site", stored["projects"], "kept for the next start")
        self.assertEqual(stored["settings"]["project"], "Mon site")
        view = self.call("/api/project/Mon%20site")
        self.assertEqual((view["name"], view["roblox"]), ("Mon site", False))

        # A plain folder: only made a repository once the page asked.
        plain = os.path.join(self.dir, "plain")
        os.makedirs(plain)
        with open(os.path.join(plain, "notes.txt"), "w") as handle:
            handle.write("mine")
        refused = self.call("/api/projects", {"name": "Notes", "path": plain})
        self.assertTrue(refused.get("needs_git"), refused)
        self.assertFalse(os.path.exists(os.path.join(plain, ".git")), "nothing done without asking")
        made = self.call("/api/projects", {"name": "Notes", "path": plain, "init": True, "roblox": True})
        self.assertEqual(made["projects"][-1]["roblox"], True)
        self.assertIn("notes.txt", git("show", "--stat", "HEAD", cwd=plain), "its files in a first commit")
        with open(os.path.join(plain, "notes.txt")) as handle:
            self.assertEqual(handle.read(), "mine")
        # A new agent goes to the current project when none is named.
        agent = self.call("/api/agents", {"task": "make a file"})
        self.assertEqual(agent["project"], "Notes")
        self.wait(agent["id"])
        self.call(f"/api/agent/{agent['id']}/discard", {})

        # Refused.
        for body, message in [({"name": "Demo", "path": other}, "already"),
                              ({"name": "Again", "path": other}, "already the project Mon site"),
                              ({"name": "", "path": other}, "name"), ({"name": "a/b", "path": other}, "name"),
                              ({"name": "X", "path": os.path.join(self.dir, "nowhere")}, "no such folder"),
                              ({"name": "X", "path": ""}, "no such folder"),
                              ({"name": "X", "path": "relative"}, "no such folder")]:
            self.assertIn(message, self.call("/api/projects", body).get("error", ""), body)

        # Removing forgets it, never its folder; not while a task still works on it.
        self.atelier.tasks["t1"] = {"id": "t1", "project": "Mon site", "folder": other}
        self.assertIn("first", self.call("/api/project/Mon%20site/remove", {}).get("error", ""))
        del self.atelier.tasks["t1"]
        left = self.call("/api/project/Mon%20site/remove", {})
        self.assertEqual([p["name"] for p in left["projects"]], ["Demo", "Notes"])
        self.assertTrue(os.path.isdir(os.path.join(other, ".git")))
        self.call("/api/settings", {"project": "Demo"})
        self.assertIn("error", self.call("/api/settings", {"project": "Mon site"}), "gone")
        self.assertIn("error", self.call("/api/project/Nope/remove", {}))

    def test_task_sessions_get_the_local_agents(self):
        claude = os.path.join(self.dir, "claude.exe")
        open(claude, "w").close()
        self.atelier.config["claude"] = claude
        fake = FakePty()
        self.atelier.terminal_spawn = lambda argv, cwd, env, dimensions: fake.start(argv, env, dimensions)
        task = self.call("/api/tasks", {"task": "Build the shop"})
        self.assertEqual(task["project"], "Demo", "the current project when none is named")
        argv = fake.argv
        # Its copy is outside the Atelier and does not see .mcp.json: it gets
        # the server by its own config, started for this task.
        config = argv[argv.index("--mcp-config") + 1]
        with open(config, encoding="utf-8") as handle:
            server = json.load(handle)["mcpServers"]["atelier"]
        self.assertEqual(server["args"], [app.MCP_SERVER, "--task", task["id"]])
        self.assertTrue(os.path.isfile(server["command"]))
        self.assertNotEqual(os.path.basename(server["command"]).lower(), "pythonw.exe")
        self.assertTrue(os.path.isfile(app.MCP_SERVER))
        allowed = argv[argv.index("--allowedTools") + 1].split(",")
        self.assertEqual(allowed, ["mcp__atelier__" + n for n in app.AGENT_TOOLS], "these tools only")
        self.assertEqual(set(app.AGENT_TOOLS), mcp_server.AGENT_TOOLS)
        brief = argv[argv.index("--append-system-prompt") + 1]
        self.assertIn("spawn_agent", brief)
        self.assertIn("paid quota", brief)
        self.assertEqual(argv[-2:], ["--", "Build the shop"], "the task is still its first message")

        # Its agents start from its branch: what it committed, they have.
        folder = os.path.join(app.TASK_WORK, "tache-1")
        with open(os.path.join(folder, "shop.txt"), "w") as handle:
            handle.write("shop")
        git("add", "-A", cwd=folder)
        git("commit", "-qm", "Start the shop", cwd=folder)
        agent = self.call("/api/agents", {"task": "make a file", "parent": task["id"], "project": "Nope"})
        self.assertEqual((agent["parent"], agent["project"]), (task["id"], "Demo"))
        self.wait(agent["id"])
        copy = self.atelier.agents[agent["id"]].workspace.root
        self.assertTrue(os.path.exists(os.path.join(copy, "shop.txt")))
        self.assertIn(agent["id"], [a["id"] for a in self.call("/api/state")["agents"] if a["parent"] == task["id"]])
        # The task's session merges a good one into its own branch.
        git("merge", "--no-edit", f"atelier/{agent['id']}", cwd=folder)
        self.assertTrue(os.path.exists(os.path.join(folder, "made.txt")))
        self.assertIn("error", self.call("/api/agents", {"task": "x", "parent": "nope"}))

        # Deleting the task deletes its agents and its tools' config too.
        self.call(f"/api/task/{task['id']}/discard", {})
        self.assertEqual(self.atelier.agents, {})
        self.assertFalse(os.path.exists(config))
        self.assertEqual(git("branch", "--list", "atelier/*", cwd=self.repo).strip(), "")

    def test_project_card(self):
        self.atelier.projects._rojo_answers = lambda: False
        self.atelier.projects._studio_open = lambda: True
        view = self.call("/api/project/Demo")
        self.assertEqual(view["branch"], git("branch", "--show-current", cwd=self.repo).strip())
        self.assertEqual(view["changes"], 0)
        self.assertTrue(view["studio"])
        self.assertIsNone(view["tests"])
        self.assertIn("error", self.call("/api/project/Nope"))
        self.assertIn("error", self.call("/api/project/Demo/tests", {}), "Demo has no tests")
        self.assertIn("error", self.call("/api/project/Demo/rojo-start", {}), "nor a Rojo")
        self.assertIn("error", self.call("/api/project/Demo/explode", {}))

    def test_quit_from_the_page(self):
        self.assertFalse(self.atelier.quit.is_set())
        self.assertEqual(self.call("/api/quit", {}), {"ok": True})
        self.assertTrue(self.atelier.quit.is_set())

    def test_bad_requests(self):
        self.assertIn("error", self.call("/api/agents", {"task": "", "project": "Demo"}))
        self.assertIn("error", self.call("/api/agents", {"task": "x", "project": "Nope"}))
        self.assertIn("error", self.call("/api/agent/nope/stop", {}))
        self.assertIn("error", self.call("/api/nothing"))
        broken = urllib.request.Request(self.url + "/api/settings", data=b"{not json", method="POST")
        with self.assertRaises(urllib.error.HTTPError) as caught:
            urllib.request.urlopen(broken)
        self.assertEqual(caught.exception.code, 400)


class BackendTests(unittest.TestCase):
    def test_a_running_model_is_reused_not_loaded_twice(self):
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

        class Health(BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200 if self.path == "/health" else 404)
                self.end_headers()

            def log_message(self, *args):
                pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Health)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            config = {**app.DEFAULTS, "llama": {**app.DEFAULTS["llama"], "port": server.server_address[1]}}
            backend = app.Backend(config)
            backend.start()
            self.assertEqual(backend.kind, "llama.cpp")
            self.assertEqual(backend.url, f"http://127.0.0.1:{server.server_address[1]}")
            self.assertIsNone(backend.process, "nothing started, so nothing to stop")
        finally:
            server.shutdown()
            server.server_close()


class WaitingTests(unittest.TestCase):
    """When a session is flagged as waiting for you."""

    def setUp(self):
        self.fake = FakePty()
        self.terminal = terminals.Terminal("x", ["x"], ".",
                                           spawn=lambda argv, cwd, env, dimensions: self.fake.start(argv, env, dimensions))
        time.sleep(0.1)
        self.terminal.burst, self.terminal.last_output, self.terminal.seen = None, 0.0, 0.0

    def tearDown(self):
        self.terminal.close()

    def test_quiet_from_the_start(self):
        self.assertEqual(self.terminal.activity(now=1000), (False, False))

    def test_working_then_quiet_is_waiting_until_seen(self):
        t = self.terminal
        t.burst, t.last_output = 100.0, 106.0
        self.assertEqual(t.activity(now=107), (True, False), "still animating: working")
        self.assertEqual(t.activity(now=110), (False, True), "quiet after real work: it waits for you")
        t.seen = 111.0
        self.assertEqual(t.activity(now=112), (False, False), "seen: no longer flagged")
        t.last_output = 120.0
        self.assertEqual(t.activity(now=125), (False, True), "new work since: flagged again")

    def test_your_own_typing_is_not_work(self):
        t = self.terminal
        t.write("hello")
        self.assertIsNone(t.burst)
        typed = t.last_input
        t.burst, t.last_output = typed + 0.1, typed + 0.6  # the echo of the keys
        self.assertEqual(t.activity(now=typed + 10), (False, False))

    def test_a_session_that_ends_waits_for_you(self):
        t = self.terminal
        t.alive, t.ended, t.last_output, t.burst = False, 200.0, 200.0, 199.9
        self.assertEqual(t.activity(now=201), (False, True))

    def test_the_page_sees_it(self):
        view = self.terminal.view()
        self.assertIn("working", view)
        self.assertIn("waiting", view)
        self.assertIn("worked", view)

    def test_work_time_counts_output_but_not_long_silences(self):
        from unittest import mock
        t = self.terminal
        t.worked, t.last_output = 0.0, 0.0
        for now in (100, 101, 102.5, 110, 111):  # a pause of 7.5 s between 102.5 and 110
            with mock.patch.object(terminals.time, "time", return_value=now):
                t._emit("x")
        self.assertAlmostEqual(t.worked, 2.5 + 1)


class ProjectTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.repo = os.path.join(self.dir, "repo")
        make_repo(self.repo)
        self.answers = False
        self.config = {"projects": {"Demo": {
            "path": self.repo,
            "test": [sys.executable, "-c", "print('lots of noise'); print('headless: 1234 passed, 0 failed')"],
            "serve": [sys.executable, "-c", "import time; time.sleep(60)"]}}}
        self.projects = project.Projects(self.config, os.path.join(self.dir, "data"),
                                         rojo_answers=lambda: self.answers, studio_open=lambda: False)

    def tearDown(self):
        self.projects.stop_all()
        shutil.rmtree(self.dir, ignore_errors=True)

    def wait_tests(self):
        deadline = time.time() + 20
        while self.projects.view("Demo")["tests"]["state"] == "running" and time.time() < deadline:
            time.sleep(0.05)
        return self.projects.view("Demo")["tests"]

    def test_tests_run_and_report_their_count(self):
        self.projects.run_tests("Demo")
        run = self.wait_tests()
        self.assertEqual(run["state"], "passed")
        self.assertEqual(run["summary"], "1 234 ok, 0 en échec")
        self.assertNotIn("output", run, "the long output is fetched on its own")
        self.assertIn("lots of noise", self.projects.test_output("Demo"))

    def test_failing_tests_say_so(self):
        self.config["projects"]["Demo"]["test"] = [sys.executable, "-c", "import sys; print('boom'); sys.exit(1)"]
        self.projects.run_tests("Demo")
        run = self.wait_tests()
        self.assertEqual((run["state"], run["summary"]), ("failed", "boom"))

    def test_rojo_starts_and_stops_with_the_atelier(self):
        self.assertFalse(self.projects.view("Demo")["rojo"]["running"])
        self.projects.start_rojo("Demo")
        rojo = self.projects.view("Demo")["rojo"]
        self.assertTrue(rojo["running"] and rojo["ours"])
        process = self.projects.rojo["Demo"]
        self.projects.stop_all()
        self.assertIsNotNone(process.poll(), "stopped")
        self.assertFalse(self.projects.view("Demo")["rojo"]["running"])

    def test_a_rojo_started_elsewhere_is_left_alone(self):
        self.answers = True
        self.projects.start_rojo("Demo")
        self.assertEqual(self.projects.rojo, {}, "no second Rojo on the same port")
        rojo = self.projects.view("Demo")["rojo"]
        self.assertTrue(rojo["running"])
        self.assertFalse(rojo["ours"])

    def test_summary_without_a_count(self):
        self.assertEqual(project.summarise("a\nlast line\n\n"), "last line")
        self.assertEqual(project.summarise(""), "")


class FakePty:
    """Stands in for a Windows pseudo-console."""

    def __init__(self):
        self.output, self.written, self.size, self.killed = [], [], None, False

    def start(self, argv, env, dimensions):
        self.argv, self.env, self.size = argv, env, dimensions
        return self

    def read(self, _size):
        if self.killed:
            raise EOFError
        if self.output:
            return self.output.pop(0)
        time.sleep(0.02)
        return ""

    def isalive(self):
        return not self.killed

    def write(self, data):
        self.written.append(data)

    def setwinsize(self, rows, cols):
        self.size = (rows, cols)

    def terminate(self, force=False):
        self.killed = True


def client_frame(text):
    """A masked text frame, as a browser sends it."""
    payload, mask = text.encode(), bytes([1, 2, 3, 4])
    head = bytes([0x81, 0x80 | len(payload)]) if len(payload) < 126 else \
        bytes([0x81, 0x80 | 126]) + len(payload).to_bytes(2, "big")
    return head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(payload))


class TerminalTests(unittest.TestCase):
    def test_frames_round_trip(self):
        import io
        frame = terminals.encode_frame("x" * 70000)
        opcode, text = terminals.read_frame(io.BytesIO(frame))
        self.assertEqual((opcode, len(text)), (1, 70000))
        self.assertEqual(terminals.read_frame(io.BytesIO(client_frame("héllo")))[1], "héllo")
        self.assertIsNone(terminals.read_frame(io.BytesIO(b"")))

    def test_replay_and_markers(self):
        os.environ["CLAUDE_CODE_CHILD_SESSION"] = "1"
        try:
            self.assertNotIn("CLAUDE_CODE_CHILD_SESSION", terminals.clean_env())
        finally:
            del os.environ["CLAUDE_CODE_CHILD_SESSION"]
        fake = FakePty()
        fake.output += ["a" * (terminals.REPLAY_LIMIT // 2), "b" * terminals.REPLAY_LIMIT]
        term = terminals.Terminal("t", ["x"], ".", spawn=lambda argv, cwd, env, dimensions: fake.start(argv, env, dimensions))
        deadline = time.time() + 5
        while len(term.buffer) < terminals.REPLAY_LIMIT and time.time() < deadline:
            time.sleep(0.02)
        got = []
        past = term.attach(got.append)
        self.assertEqual(len(past), terminals.REPLAY_LIMIT)
        self.assertTrue(past.endswith("b"))
        term.close()


class ClaudeInfoTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.folder = os.path.join(self.dir, "work", "tache-1")
        self.store = claude_info.conversations(self.folder, self.dir)
        os.makedirs(self.store)

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def write(self, name, *models):
        with open(os.path.join(self.store, name), "w", encoding="utf-8") as handle:
            for model in models:
                handle.write(json.dumps({"message": {"model": model, "content": "x"}}, separators=(",", ":")) + "\n")

    def test_model_names(self):
        for ident, label in [("claude-opus-5-5", "Opus 5.5"), ("claude-fable-5-1", "Fable 5.1"),
                             ("claude-sonnet-5-5-20260901", "Sonnet 5.5"), ("claude-haiku-6", "Haiku 6"),
                             ("gpt-x", "gpt-x"), ("", "")]:
            self.assertEqual(claude_info.model_label(ident), label)

    def test_where_conversations_live(self):
        # The same name Claude Code gives the folder (seen on this PC, 31/10).
        self.assertEqual(os.path.basename(claude_info.conversations(r"C:\Users\LEJ\.atelier\work\tache-2", self.dir)),
                         "C--Users-LEJ--atelier-work-tache-2")

    def test_the_session_s_own_conversation(self):
        self.write("older.jsonl", "claude-haiku-5-5")  # another session in the same folder
        time.sleep(2.5)
        since = time.time()
        self.assertEqual(claude_info.session_model(self.folder, since, projects=self.dir), "",
                         "nothing until it answers, and never another session's")
        self.write("mine.jsonl", "claude-opus-5-5", "<synthetic>", "claude-sonnet-5-5")
        self.assertEqual(claude_info.session_model(self.folder, since, projects=self.dir), "claude-sonnet-5-5",
                         "its last answer: /model may have changed it")
        self.assertEqual(claude_info.session_model(os.path.join(self.dir, "elsewhere"), since, projects=self.dir), "")

    def test_a_resumed_task_continues_an_older_conversation(self):
        self.write("task.jsonl", "claude-opus-5-5")
        time.sleep(2.5)
        since = time.time()
        self.assertEqual(claude_info.session_model(self.folder, since, projects=self.dir), "")
        with open(os.path.join(self.store, "task.jsonl"), "a", encoding="utf-8") as handle:
            handle.write('{"message":{"model":"claude-fable-5-1"}}\n')
        self.assertEqual(claude_info.session_model(self.folder, since, resumed=True, projects=self.dir),
                         "claude-fable-5-1")

    def test_plan_usage(self):
        # What /usage printed on this PC (31/10), plus a per-model week line.
        text = ("You are currently using your subscription to power your Claude Code usage\n\n"
                "Current session: 7% used \u00b7 resets Oct 31, 10:30pm (Europe/Paris)\n"
                "Current week (all models): 24% used \u00b7 resets Nov 4, 8pm (Europe/Paris)\n"
                "Current week (Opus): 100% used \u00b7 resets Dec 1, 12am (Europe/Paris)\n"
                "Current week (Sonnet): 0% used\n\n"
                "Last 24h \u00b7 293 requests \u00b7 7 sessions\n  75%  Start fresh when you switch tasks\n")
        self.assertEqual(claude_info.parse_usage(text), [
            {"name": "Session", "percent": 7, "resets": "31 oct. 22:30"},
            {"name": "Semaine", "percent": 24, "resets": "4 nov. 20:00"},
            {"name": "Semaine \u00b7 Opus", "percent": 100, "resets": "1 d\u00e9c. 0:00"},
            {"name": "Semaine \u00b7 Sonnet", "percent": 0, "resets": ""}])
        self.assertEqual(claude_info.parse_usage("Not logged in"), [])
        self.assertEqual(claude_info.reset_time("Nov 4, 12pm (Europe/Paris)"), "4 nov. 12:00")
        self.assertEqual(claude_info.reset_time("tomorrow"), "tomorrow")

        from unittest import mock
        claude = os.path.join(self.dir, "claude.exe")
        self.assertIsNone(claude_info.usage(claude, self.dir), "not installed")
        open(claude, "w").close()
        seen = []

        def run(argv, **options):
            seen.append((argv, options))
            return subprocess.CompletedProcess(argv, 0, json.dumps({"result": text, "total_cost_usd": 0}), "")
        folder = os.path.join(self.dir, "usage")
        with mock.patch.object(claude_info.subprocess, "run", run):
            self.assertEqual(len(claude_info.usage(claude, folder, env={"A": "1"})), 4)
        argv, options = seen[0]
        self.assertEqual(argv, [claude, "-p", "/usage", "--output-format", "json"])
        self.assertEqual((options["cwd"], options["env"], options["creationflags"], options["stdin"]),
                         (folder, {"A": "1"}, claude_info.NO_WINDOW, subprocess.DEVNULL))
        self.assertTrue(os.path.isdir(folder))
        for output in ("not json", json.dumps({"result": "Not logged in"}), json.dumps([1])):
            with mock.patch.object(claude_info.subprocess, "run",
                                   lambda argv, **o: subprocess.CompletedProcess(argv, 0, output, "")):
                self.assertIsNone(claude_info.usage(claude, folder), output)

    def test_account(self):
        from unittest import mock
        claude = os.path.join(self.dir, "claude.exe")
        self.assertIsNone(claude_info.account(claude), "not installed")
        open(claude, "w").close()
        answers = {"signed in": json.dumps({"loggedIn": True, "subscriptionType": "pro", "email": "a@b.c"}),
                   "signed out": json.dumps({"loggedIn": False}), "broken": "not json"}
        seen = []
        for case, output in answers.items():
            def run(argv, **options):
                seen.append((argv, options.get("creationflags")))
                return subprocess.CompletedProcess(argv, 0, output, "")
            with mock.patch.object(claude_info.subprocess, "run", run):
                result = claude_info.account(claude)
            self.assertEqual(result, {"plan": "Pro", "email": "a@b.c"} if case == "signed in" else None, case)
        self.assertEqual(seen[0], ([claude, "auth", "status", "--json"], claude_info.NO_WINDOW))


class LauncherTests(unittest.TestCase):
    def test_no_program_opens_a_window(self):
        # Started without a console, each program run without this flag opened
        # a terminal window of its own: dozens on the player's screen (31/10).
        import ast
        folder = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "atelier")
        missing = []
        for name in sorted(os.listdir(folder)):
            if not name.endswith(".py"):
                continue
            tree = ast.parse(open(os.path.join(folder, name), encoding="utf-8").read())
            for node in ast.walk(tree):
                if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) \
                        and node.func.attr in ("run", "Popen") and getattr(node.func.value, "id", "") == "subprocess":
                    flagged = any(k.arg == "creationflags" for k in node.keywords)
                    browser = name == "launcher.py"  # the Atelier's own window is meant to show
                    if not flagged and not browser:
                        missing.append(f"{name}:{node.lineno}")
        self.assertEqual(missing, [])

    def test_every_module_loads(self):
        # The launcher runs without a console: an error in it only shows as
        # an app that never opens.
        import importlib
        for name in ("atelier.launcher", "atelier.app", "atelier.agent", "atelier.terminals"):
            importlib.import_module(name)
        import runpy
        source = open(os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "Atelier.pyw"),
                      encoding="utf-8").read()
        compile(source, "Atelier.pyw", "exec")


class McpTests(unittest.TestCase):
    def test_protocol(self):
        init = mcp_server.handle({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                                  "params": {"protocolVersion": "2025-06-18"}})
        self.assertEqual(init["result"]["serverInfo"]["name"], "atelier")
        self.assertIsNone(mcp_server.handle({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        tools = mcp_server.handle({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})["result"]["tools"]
        self.assertEqual({t["name"] for t in tools},
                         {"spawn_agent", "list_agents", "agent_log", "agent_diff", "stop_agent", "discard_agent",
                          "start_task", "list_tasks", "task_diff"})
        calls = []

        def fake(name, args):
            calls.append((name, args))
            return {"id": "x1"}
        reply = mcp_server.handle({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                                   "params": {"name": "spawn_agent", "arguments": {"task": "do it"}}}, tool=fake)
        self.assertEqual(calls, [("spawn_agent", {"task": "do it"})])
        self.assertFalse(reply["result"]["isError"])
        self.assertIn("x1", reply["result"]["content"][0]["text"])
        unknown = mcp_server.handle({"jsonrpc": "2.0", "id": 4, "method": "nope"})
        self.assertEqual(unknown["error"]["code"], -32601)

    def test_a_task_gets_the_local_agents_only(self):
        calls = []
        saved = (mcp_server.TASK, mcp_server.call_atelier)
        mcp_server.TASK = "t1"
        mcp_server.call_atelier = lambda path, body=None: calls.append((path, body)) or {
            "agents": [{"id": "a1", "parent": "t1"}, {"id": "a2", "parent": None}]}
        try:
            tools = mcp_server.handle({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})["result"]["tools"]
            self.assertEqual({t["name"] for t in tools}, mcp_server.AGENT_TOOLS)
            spawn = [t for t in tools if t["name"] == "spawn_agent"][0]
            self.assertNotIn("project", spawn["inputSchema"]["properties"], "the task's project")
            self.assertIn("merge", spawn["description"])
            self.assertIn("project", mcp_server.TOOLS[0]["inputSchema"]["properties"], "the full list is untouched")
            mcp_server.run_tool("spawn_agent", {"task": "do it", "project": "Other"})
            self.assertEqual(calls[-1], ("/api/agents", {"task": "do it", "parent": "t1"}))
            self.assertEqual(mcp_server.run_tool("list_agents", {}), [{"id": "a1", "parent": "t1"}], "its own")
            self.assertIn("error", mcp_server.run_tool("start_task", {"task": "x"}))
            self.assertIn("error", mcp_server.run_tool("list_tasks", {}))
        finally:
            mcp_server.TASK, mcp_server.call_atelier = saved

    def test_atelier_down_is_reported(self):
        saved = mcp_server.ATELIER
        mcp_server.ATELIER = "http://127.0.0.1:1"
        try:
            self.assertIn("not running", mcp_server.run_tool("list_agents", {})["error"])
        finally:
            mcp_server.ATELIER = saved


if __name__ == "__main__":
    unittest.main()
