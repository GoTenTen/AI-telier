"""The Atelier, end to end, with a scripted OpenCode instead of the real one.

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

from atelier import app, claude_info, opencode_agent, project, terminals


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


FAKE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fake_opencode.py")


def text(words):
    return {"type": "text", "part": {"text": words}}


def step(output=40, reasoning=10, seconds=0.5):
    """A step_start / step_finish pair, as OpenCode prints them around a model reply."""
    return [{"type": "step_start", "timestamp": 0},
            {"type": "step_finish", "timestamp": int(seconds * 1000),
             "part": {"tokens": {"output": output, "reasoning": reasoning}}}]


def tool_use(name, output="", **args):
    return {"type": "tool_use", "part": {"tool": name, "state": {"status": "completed", "input": args,
                                                                  "output": output}}}


def scenario(folder, *runs):
    """Sets the fake OpenCode's runs; returns the file its calls go to."""
    path = os.path.join(folder, "scenario.json")
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(list(runs), handle)
    if os.path.exists(path + ".calls"):
        os.remove(path + ".calls")
    os.environ["FAKE_OPENCODE"] = path
    return path + ".calls"


def calls_of(path):
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as handle:
        return [json.loads(line) for line in handle]


TEST = "bash ./tools/test.sh"
FAILING = "[FAIL] compact 1000 - C:/Users/x/AppData/Local/Temp/run-ab12.luau:9: attempt to compare nil\nT: 3 passed, 1 failed"
FAILING_AGAIN = FAILING.replace("ab12", "zz99")
PASSING = "AllTests: 40 suites, 900 passed, 0 failed"


class Clock:
    def __init__(self):
        self.now = 1000.0

    def __call__(self):
        return self.now


class WatchTests(unittest.TestCase):
    def test_reading_the_same_file_again_and_again(self):
        watch = opencode_agent.Watch(TEST)
        self.assertIsNone(watch.tool("read", {"filePath": "C:/w/A.luau"}, ""))
        self.assertIsNone(watch.tool("read", {"filePath": "C:/w/B.luau"}, ""))
        self.assertIsNone(watch.tool("read", {"filePath": "C:/w/A.luau"}, ""))
        self.assertIn("a.luau 3 times", (watch.tool("read", {"filePath": "C:/w/a.luau"}, "") or "").lower(),
                      "the same file, whatever its case")

    def test_writing_resets_the_reads(self):
        watch = opencode_agent.Watch(TEST)
        for name in ("read", "read", "edit", "read", "read"):
            self.assertIsNone(watch.tool(name, {"filePath": "C:/w/A.luau"}, ""), name)

    def test_the_same_failure_twice(self):
        watch = opencode_agent.Watch(TEST)
        self.assertIsNone(watch.tool("bash", {"command": TEST}, FAILING))
        self.assertEqual(watch.tool("bash", {"command": TEST}, FAILING_AGAIN), "the same tests failed twice in a row",
                         "the temporary file's name changes on every run: still the same failure")

    def test_a_different_failure_or_a_pass_is_progress(self):
        watch = opencode_agent.Watch(TEST)
        self.assertIsNone(watch.tool("bash", {"command": TEST}, FAILING))
        self.assertIsNone(watch.tool("bash", {"command": TEST}, "[FAIL] compact 2000 - wrong\nT: 3 passed, 1 failed"))
        self.assertIsNone(watch.tool("bash", {"command": TEST}, PASSING))
        self.assertIsNone(watch.tool("bash", {"command": TEST}, PASSING), "passing twice is not stuck")
        self.assertIsNone(watch.tool("bash", {"command": "ls"}, FAILING))
        self.assertIsNone(watch.tool("bash", {"command": "ls"}, FAILING), "only the project's tests count")

    def test_the_tests_without_bash_in_front_count_too(self):
        watch = opencode_agent.Watch("bash ./tools/test.sh")
        self.assertIsNone(watch.tool("bash", {"command": "./tools/test.sh"}, FAILING))
        self.assertEqual(watch.tool("bash", {"command": "  bash   ./tools/test.sh "}, FAILING_AGAIN),
                         "the same tests failed twice in a row", "spaces and a leading bash do not matter")
        self.assertIsNone(watch.tool("bash", {"command": "./tools/test.sh --keep"}, FAILING))
        self.assertIsNone(watch.tool("bash", {"command": "./tools/test.sh --keep"}, FAILING),
                          "another command is not the tests")

    def test_test_forms(self):
        self.assertEqual(opencode_agent.test_forms("bash ./tools/test.sh"), {"bash ./tools/test.sh", "./tools/test.sh"})
        self.assertEqual(opencode_agent.test_forms("python -m unittest"), {"python -m unittest"})
        self.assertEqual(opencode_agent.test_forms(""), set())

    def test_a_long_silence(self):
        clock = Clock()
        watch = opencode_agent.Watch(TEST, quiet=480, clock=clock)
        clock.now += 479
        self.assertIsNone(watch.idle())
        clock.now += 1
        self.assertEqual(watch.idle(), "it wrote nothing for 8 minutes")
        watch.tool("write", {"filePath": "x"}, "")
        self.assertIsNone(watch.idle())

    def test_failure_signature(self):
        self.assertEqual(opencode_agent.failure_signature(PASSING), "")
        self.assertEqual(opencode_agent.failure_signature(FAILING), opencode_agent.failure_signature(FAILING_AGAIN))
        self.assertIn("<tmp>", opencode_agent.failure_signature(FAILING))


class OpenCodeAgentTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        make_repo(os.path.join(self.dir, "repo"))
        self.ws = opencode_agent.Workspace(os.path.join(self.dir, "repo"), ["bash", "./tools/test.sh"])
        self.questions = []

    def tearDown(self):
        os.environ.pop("FAKE_OPENCODE", None)
        shutil.rmtree(self.dir, ignore_errors=True)

    def helper(self, question):
        self.questions.append(question)
        return "Line 30: candidate[0] is nil, Luau tables start at 1."

    def agent(self, *runs, **options):
        self.calls = scenario(self.dir, *runs)
        options.setdefault("helper", self.helper)
        return opencode_agent.OpenCodeAgent("a1", "write out.txt", self.ws, [sys.executable, FAKE],
                                            dict(os.environ, PWD=self.ws.root), "local/agent", **options)

    def test_works_then_finishes(self):
        agent = self.agent([*step(), tool_use("write", "Wrote file successfully.", filePath="out.txt"),
                            {"write": "out.txt", "content": "done"}, *step(30, 0),
                            text("I wrote out.txt and the tests pass.")])
        self.assertEqual(agent.elapsed(), 0.0, "no duration before it starts")
        agent.run()
        self.assertEqual(agent.status, "done")
        self.assertEqual(agent.summary, "I wrote out.txt and the tests pass.")
        self.assertEqual((agent.steps, agent.tokens), (2, 80))
        self.assertAlmostEqual(agent.speed, 80.0)
        self.assertEqual(agent.session, "ses_fake")
        self.assertTrue(os.path.exists(os.path.join(self.ws.root, "out.txt")))
        kinds = [e["kind"] for e in agent.events]
        self.assertEqual(kinds, ["status", "tool", "result", "think", "status"])
        self.assertEqual(agent.events[1]["text"], 'write {"filePath": "out.txt"}')
        call = calls_of(self.calls)[0]
        self.assertEqual(call["argv"], ["run", "--model", "local/agent", "--format", "json", "write out.txt"])
        self.assertEqual(os.path.realpath(call["cwd"]), self.ws.root)
        self.assertEqual(call["pwd"], self.ws.root)
        took = agent.elapsed()
        time.sleep(0.05)
        self.assertEqual(agent.elapsed(), took, "its duration stops with it")
        self.assertEqual(agent.summary_view()["elapsed"], round(took))
        self.assertEqual(agent.summary_view()["helps"], 0)
        self.assertEqual(self.questions, [])

    def test_going_round_in_circles_asks_for_help_then_carries_on(self):
        reads = [tool_use("read", "...", filePath=os.path.join(self.ws.root, "src", "A.luau"))] * 3
        agent = self.agent(
            [{"write": "src/A.luau", "content": "local x = list[0]\n"}, *reads,
             text("never seen"), {"sleep": 30}],
            [*step(), tool_use("edit", "Edit applied successfully.", filePath="src/A.luau"),
             {"write": "src/A.luau", "content": "local x = list[1]\n"}, text("Fixed the index; tests pass.")])
        started = time.time()
        agent.run()
        self.assertLess(time.time() - started, 20, "the stuck run was stopped, not waited for")
        self.assertEqual(agent.status, "done")
        self.assertEqual(agent.helps, 1)
        question = self.questions[0]
        self.assertIn("A.luau 3 times", question)
        self.assertIn("write out.txt", question, "the task")
        self.assertIn("list[0]", question, "what it changed so far")
        self.assertIn("run `bash ./tools/test.sh`: never tell it to run anything else", question)
        first, second = calls_of(self.calls)
        self.assertNotIn("--session", first["argv"])
        self.assertEqual(second["argv"][5:7], ["--session", "ses_fake"], "the same OpenCode session goes on")
        self.assertIn("candidate[0] is nil", second["argv"][-1], "with Claude's answer")
        helps = [e["text"] for e in agent.events if e["kind"] == "help"]
        self.assertTrue(helps[0].startswith("bloqué (it read A.luau 3 times"))
        self.assertIn("candidate[0]", helps[1])
        self.assertNotIn("never seen", [e["text"] for e in agent.events])

    def test_the_same_failing_tests_twice(self):
        agent = self.agent([tool_use("bash", FAILING, command=TEST), tool_use("bash", FAILING_AGAIN, command=TEST),
                            {"sleep": 30}],
                           [tool_use("bash", PASSING, command=TEST), text("Tests pass now.")])
        agent.run()
        self.assertEqual((agent.status, agent.helps), ("done", 1))
        self.assertIn("same tests failed twice", self.questions[0])
        self.assertIn("attempt to compare nil", self.questions[0], "the last test run goes with the question")

    def test_the_model_asks_for_help(self):
        agent = self.agent([text("I cannot find why.\nHELP: why does require fail for NumberFormat?")],
                           [text("Done, it loads now.")])
        agent.run()
        self.assertEqual((agent.status, agent.helps), ("done", 1))
        self.assertIn("it asked: why does require fail for NumberFormat?", self.questions[0])

    def test_no_help_left_fails(self):
        asks = [[text("HELP: still lost")]] * 4
        agent = self.agent(*asks, max_helps=2)
        agent.run()
        self.assertEqual(agent.status, "failed")
        self.assertEqual(agent.helps, 2)
        self.assertIn("no help left", agent.events[-1]["text"])
        agent = self.agent([text("HELP: lost")], helper=None)
        agent.run()
        self.assertEqual((agent.status, agent.helps), ("failed", 0), "without a helper nobody is asked")

    def test_a_failing_helper_fails_the_agent_cleanly(self):
        def broken(_question):
            raise RuntimeError("claude is not installed")
        agent = self.agent([text("HELP: lost")], helper=broken)
        agent.run()
        self.assertEqual(agent.status, "failed")
        self.assertIn("claude is not installed", agent.events[-1]["text"])

    def test_a_long_silence_asks_for_help(self):
        agent = self.agent([{"sleep": 30}], [text("Wrote it.")], quiet=1)
        started = time.time()
        agent.run()
        self.assertLess(time.time() - started, 20)
        self.assertEqual((agent.status, agent.helps), ("done", 1))
        self.assertIn("wrote nothing for", self.questions[0])

    def test_opencode_crashing_fails(self):
        agent = self.agent(["not json at all", {"exit": 3}])
        agent.run()
        self.assertEqual(agent.status, "failed")
        self.assertIn("code 3", agent.events[-1]["text"])

    def test_errors_are_logged(self):
        agent = self.agent([{"type": "error", "error": {"name": "APIError", "message": "context full"}},
                            text("ok")])
        agent.run()
        self.assertTrue(any("context full" in e["text"] for e in agent.events))

    def test_time_limit(self):
        agent = self.agent([{"sleep": 30}], limit=1, helper=None)
        started = time.time()
        agent.run()
        self.assertLess(time.time() - started, 20)
        self.assertEqual(agent.status, "failed")
        self.assertIn("no result after", agent.events[-1]["text"])

    def test_stop(self):
        agent = self.agent([{"sleep": 30}])
        agent.stop()
        agent.run()
        self.assertEqual(agent.status, "stopped")
        self.assertEqual(calls_of(self.calls), [], "stopped before it started: OpenCode never ran")
        agent = self.agent([{"sleep": 30}])
        runner = threading.Thread(target=agent.run)
        runner.start()
        for _ in range(100):
            if calls_of(self.calls):
                break
            time.sleep(0.05)
        agent.stop()
        runner.join(20)
        self.assertFalse(runner.is_alive())
        self.assertEqual(agent.status, "stopped")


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
        # Every agent writes made.txt and says so; the helper is never needed.
        self.calls = scenario(self.dir, *[[tool_use("write", "Wrote file successfully.", filePath="made.txt"),
                                           {"write": "made.txt", "content": "by the agent"}, text("made it")]] * 30)
        self.atelier = app.Atelier(config, opencode=[sys.executable, FAKE], helper=lambda question: "no idea")
        self.atelier.backend.kind = "llama.cpp"
        self.server = app.serve(self.atelier, 0)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        for ident in list(self.atelier.agents):
            self.atelier.discard(ident)
        app.DATA, app.WORK, app.TASK_WORK = self.saved
        os.environ.pop("FAKE_OPENCODE", None)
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
        for _ in range(300):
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
        agent = self.call("/api/agents", {"task": "make a file", "project": "Demo", "title": "Made file"})
        self.assertEqual(agent["title"], "Made file")
        self.wait(agent["id"])
        done = self.call(f"/api/agent/{agent['id']}")
        self.assertEqual(done["status"], "done")
        self.assertEqual(self.call("/api/state")["agents"][0]["title"], "Made file")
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

    def waited(self, ident, minutes=0.5):
        saved = mcp_server.ATELIER
        mcp_server.ATELIER = self.url
        try:
            return mcp_server.run_tool("wait_agent", {"id": ident, "minutes": minutes})
        finally:
            mcp_server.ATELIER = saved

    def test_the_model_waits_for_the_players_choice(self):
        backend = self.atelier.backend
        backend.kind = "off"
        started = threading.Event()
        backend.start = lambda: (setattr(backend, "kind", "llama.cpp"), started.set())
        self.assertEqual(self.call("/api/state")["model"]["kind"], "off")
        refused = self.call("/api/agents", {"task": "make a file", "project": "Demo"})
        self.assertIn("modèle local est arrêté", refused["error"])
        self.assertEqual(self.atelier.agents, {}, "no agent, no copy")
        self.assertEqual(git("branch", "--list", "atelier/*", cwd=self.repo).strip(), "")
        self.call("/api/model/start", {})
        self.assertTrue(started.wait(5))
        agent = self.call("/api/agents", {"task": "make a file", "project": "Demo"})
        self.wait(agent["id"])
        self.assertEqual(self.call(f"/api/agent/{agent['id']}")["status"], "done")
        self.assertEqual(self.call("/api/model/stop", {})["kind"], "off")
        self.assertEqual(self.call("/api/state")["model"]["kind"], "off")

    def test_starting_the_model_twice_loads_it_once(self):
        backend = self.atelier.backend
        backend.kind = "off"
        release, starts = threading.Event(), []

        def slow():
            starts.append(1)
            release.wait(5)
            backend.kind = "llama.cpp"
        backend.start = slow
        self.assertEqual(self.call("/api/model/start", {})["kind"], "starting")
        self.assertEqual(self.call("/api/model/start", {})["kind"], "starting")
        self.assertIn("démarrer", self.call("/api/model/stop", {})["error"], "not stopped halfway through loading")
        release.set()
        for _ in range(100):
            if backend.kind == "llama.cpp":
                break
            time.sleep(0.02)
        self.assertEqual(self.call("/api/model/start", {})["kind"], "llama.cpp")
        self.assertEqual(starts, [1])

    def test_the_model_does_not_stop_under_a_working_agent(self):
        scenario(self.dir, [{"sleep": 2}, text("late")])
        agent = self.call("/api/agents", {"task": "slow", "project": "Demo"})
        self.assertIn("agent local travaille", self.call("/api/model/stop", {})["error"])
        self.assertTrue(self.atelier.backend.ready)
        self.wait(agent["id"])
        self.assertEqual(self.call("/api/model/stop", {})["kind"], "off")

    def test_opening_the_atelier_does_not_load_the_model(self):
        again = app.Atelier(self.atelier.config, opencode=[sys.executable, FAKE], helper=lambda question: "")
        self.assertEqual(again.backend.kind, "off")
        self.assertIsNone(again.backend.process)
        with open(os.path.join(app.HERE, "launcher.py"), encoding="utf-8") as handle:
            self.assertNotIn("backend.start", handle.read())
        self.assertIn("never start it", app.DELEGATE, "a task's Claude does not take the card on its own")

    def test_wait_agent_returns_when_an_agent_fails(self):
        # The conductor used to wait for a commit on the agent's branch: a
        # failed agent makes none, and it waited for ever.
        scenario(self.dir, ["not json at all", {"exit": 3}])
        agent = self.call("/api/agents", {"task": "make a file", "project": "Demo", "title": "Doomed"})
        started = time.time()
        view = self.waited(agent["id"])
        self.assertLess(time.time() - started, 20, "as soon as it stops, not after the whole wait")
        self.assertEqual((view["status"], view["title"]), ("failed", "Doomed"))
        self.assertIn("code 3", " ".join(view["last"]), "the end of its log says why")
        self.assertNotIn("note", view)
        branch = f"atelier/{agent['id']}"
        self.assertEqual(git("rev-parse", branch, cwd=self.repo), git("rev-parse", "HEAD", cwd=self.repo),
                         "no commit on its branch: watching for one would never end")

    def test_wait_agent_returns_when_an_agent_is_done(self):
        agent = self.call("/api/agents", {"task": "make a file", "project": "Demo", "title": "Made file"})
        view = self.waited(agent["id"])
        self.assertEqual(view["status"], "done")
        self.assertIn("made it", view["summary"])

    def test_wait_agent_says_when_the_agent_still_works(self):
        scenario(self.dir, [{"sleep": 4}, text("late")])
        agent = self.call("/api/agents", {"task": "slow", "project": "Demo"})
        view = self.waited(agent["id"], minutes=0.02)
        self.assertIn(view["status"], ("queued", "running"))
        self.assertIn("call wait_agent again", view["note"])
        self.assertEqual(self.waited(agent["id"])["status"], "done", "the next call sees the end")

    def test_wait_agent_on_an_unknown_agent(self):
        self.assertEqual(self.waited("nope"), {"error": "no such agent"})

    def test_agent_status_is_light(self):
        agent = self.call("/api/agents", {"task": "make a file", "project": "Demo"})
        self.wait(agent["id"])
        status = self.call(f"/api/agent/{agent['id']}/status")
        self.assertIsInstance(status["events"], int, "asked every few seconds: a count, not the whole log")
        self.assertLessEqual(len(status["last"]), 6)
        self.assertEqual(status["status"], "done")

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
        # ...and a new agent gets the time budget of its effort.
        agent = self.call("/api/agents", {"task": "make a file", "project": "Demo"})
        self.assertEqual(agent["limit"], app.AGENT_EFFORTS["low"])
        self.assertIn("10 min", self.call("/api/state")["choices"]["agent_effort"]["low"])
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
        self.assertIn("single file: never two at once", brief, "one feature after another")
        self.assertIn("1 or 2 files to change", brief, "a small model's memory holds little")
        self.assertIn("paste into its instructions", brief, "the lines it needs, not long files to read")
        self.assertIn("title", brief)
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


    def test_its_own_model_file_with_its_flags(self):
        from unittest import mock
        folder = tempfile.mkdtemp()
        try:
            server, model = os.path.join(folder, "llama-server.exe"), os.path.join(folder, "Bonsai-PTQ1_0.gguf")
            open(server, "w").close()
            open(model, "w").close()
            config = {**app.DEFAULTS, "llama": {**app.DEFAULTS["llama"], "server": server, "model": model}}
            backend = app.Backend(config)
            self.assertEqual(backend.model, "Bonsai-PTQ1_0")
            started, answers = [], iter([OSError("nothing on the port yet")])

            def get(url, timeout=3):
                answer = next(answers, b"ok")
                if isinstance(answer, Exception):
                    raise answer
                return answer

            backend._get = get
            backend._ollama_blob = lambda: self.fail("a model file of its own: Ollama's is not looked for")
            backend._unload_ollama = lambda: None
            with mock.patch.object(app.subprocess, "Popen", lambda argv, **o: started.append((argv, o)) or "proc"):
                backend.start()
            argv, options = started[0]
            self.assertEqual(argv[:3], [server, "-m", model])
            self.assertEqual(argv[argv.index("--parallel") + 1], "1")
            self.assertEqual(argv[argv.index("--reasoning-effort") + 1], "medium")
            self.assertEqual(argv[argv.index("-ctk") + 1], "q8_0", "its working memory in 8 bits")
            self.assertGreaterEqual(int(argv[argv.index("-c") + 1]), 81920, "room enough not to sum up every few files")
            self.assertEqual(options["creationflags"], app.NO_WINDOW)
            self.assertEqual(backend.note, "llama.cpp, un agent à la fois")
            config["llama"]["model"] = os.path.join(folder, "gone.gguf")
            self.assertEqual(app.Backend(config).model, app.DEFAULTS["ollama"]["model"], "no file: Ollama's model")
        finally:
            shutil.rmtree(folder, ignore_errors=True)


class AgentSetupTests(unittest.TestCase):
    """What an agent is given: OpenCode's config, its turn on the card, Claude's help."""

    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.repo = os.path.join(self.dir, "repo")
        make_repo(self.repo)
        self.saved = (app.DATA, app.WORK, app.TASK_WORK)
        app.DATA = os.path.join(self.dir, "data")
        app.WORK = os.path.join(self.dir, "agents")
        app.TASK_WORK = os.path.join(self.dir, "tasks")
        projects = {"Game": {"path": self.repo, "test": ["bash", "./tools/test.sh"], "serve": ["rojo", "serve"]},
                    "Notes": {"path": self.repo, "test": None}}
        self.config = {**app.DEFAULTS, "port": 0, "projects": projects}
        self.atelier = app.Atelier(self.config, opencode=[sys.executable, FAKE], helper=lambda q: "no idea")
        self.atelier.backend.kind, self.atelier.backend.url = "llama.cpp", "http://127.0.0.1:8080"

    def tearDown(self):
        for ident in list(self.atelier.agents):
            self.atelier.discard(ident)
        app.DATA, app.WORK, app.TASK_WORK = self.saved
        os.environ.pop("FAKE_OPENCODE", None)
        shutil.rmtree(self.dir, ignore_errors=True)

    def opencode_config(self, project):
        env = self.atelier.opencode_env("x1", project)
        with open(env["OPENCODE_CONFIG"], encoding="utf-8") as handle:
            return env, json.load(handle)

    def test_agents_work_away_from_the_atelier(self):
        work = os.path.normcase(self.saved[1])
        self.assertFalse(work.startswith(os.path.normcase(app.ROOT) + os.sep),
                         "OpenCode would read the conductor's CLAUDE.md above an agent's copy")

    def test_opencode_gets_the_local_model_and_little_else(self):
        env, config = self.opencode_config("Game")
        self.assertEqual(config["model"], "local/agent")
        self.assertEqual(config["provider"]["local"]["options"]["baseURL"], "http://127.0.0.1:8080/v1")
        model = config["provider"]["local"]["models"]["agent"]
        self.assertEqual(model["limit"]["context"], app.DEFAULTS["llama"]["context"] * 4 // 5,
                         "a margin: OpenCode counts behind llama.cpp")
        self.assertEqual(config["permission"]["bash"],
                         {"*": "deny", "bash ./tools/test.sh": "allow", "./tools/test.sh": "allow"},
                         "the project's tests, with or without `bash` in front, and no other command")
        self.assertEqual((config["permission"]["webfetch"], config["permission"]["external_directory"]),
                         ("deny", "deny"))
        self.assertEqual([os.path.basename(n) for n in config["instructions"]], ["agent.md", "luau.md"])
        for note in config["instructions"]:
            self.assertTrue(os.path.isfile(note), note)
        self.assertFalse([k for k in env if k.startswith("CLAUDE")], "a Claude session's markers stay out")
        for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"):
            self.assertTrue(env[key].startswith(os.path.join(app.DATA, "opencode")), key)
        self.assertEqual(env["OPENCODE_DISABLE_AUTOUPDATE"], "1")

    def test_opencode_runs_its_commands_in_git_bash(self):
        # Started from the Atelier's icon there is no $SHELL, and OpenCode then
        # ran `bash ./tools/test.sh` in PowerShell, where bash does not exist:
        # a whole night's agent never ran a test.
        saved = os.environ.pop("SHELL", None)
        try:
            env, _ = self.opencode_config("Game")
        finally:
            if saved is not None:
                os.environ["SHELL"] = saved
        bash = terminals.git_bash()
        if bash is None:
            self.skipTest("Git Bash is not installed here")
        self.assertEqual(env["SHELL"], bash)
        self.assertEqual(env["OPENCODE_GIT_BASH_PATH"], bash)
        self.assertTrue(os.path.isfile(env["SHELL"]), "OpenCode only takes a shell that exists")
        done = subprocess.run([env["SHELL"], "-c", "bash --version"], env=env, capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, "the project's `bash ./tools/test.sh` finds bash from there")

    def test_git_bash_is_never_wsl(self):
        bash = terminals.git_bash()
        if bash is not None:
            self.assertNotIn("system32", bash.lower())
            self.assertTrue(os.path.isfile(bash))

    def test_a_project_without_tests_or_roblox(self):
        _, config = self.opencode_config("Notes")
        self.assertEqual(config["permission"]["bash"], {"*": "deny"})
        self.assertEqual([os.path.basename(n) for n in config["instructions"]], ["agent.md"],
                         "the Luau notes only for a Roblox project")

    def test_the_luau_notes_name_the_traps_seen_in_the_tests(self):
        with open(os.path.join(app.Atelier.NOTES, "luau.md"), encoding="utf-8") as handle:
            notes = handle.read()
        self.assertIn("start at index 1", notes)
        self.assertIn("require(ReplicatedStorage.Shared.Name)", notes)
        with open(os.path.join(app.Atelier.NOTES, "agent.md"), encoding="utf-8") as handle:
            self.assertIn("HELP: ", handle.read(), "the line the agent writes to ask")

    def wait_all(self, idents, seconds=30):
        for _ in range(seconds * 20):
            if all(self.atelier.agents[i].status in ("done", "failed", "stopped") for i in idents):
                return
            time.sleep(0.05)
        self.fail("agents did not finish")

    def test_agents_take_turns_on_the_card(self):
        scenario(self.dir, [{"sleep": 1.5}, text("first done")], [text("second done")])
        first = self.atelier.spawn("one", "Notes")
        second = self.atelier.spawn("two", "Notes")
        for _ in range(100):
            if first.status == "running":
                break
            time.sleep(0.05)
        self.assertEqual((first.status, second.status), ("running", "queued"), "one slot: the second waits")
        self.wait_all([first.id, second.id])
        self.assertEqual((first.status, second.status), ("done", "done"))
        self.assertGreaterEqual(second.started, first.finished - 0.5, "it started once the first had finished")
        self.assertEqual(os.path.realpath(first.workspace.root),
                         os.path.realpath(os.path.join(app.WORK, first.id)))

    def test_each_agent_has_a_title(self):
        scenario(self.dir, *[[text("ok")]] * 3)
        named = self.atelier.spawn("Write src/shared/NumberFormat.luau", "Notes", title="  Number labels  ")
        unnamed = self.atelier.spawn("Fix the shop prices\nthen run the tests", "Notes")
        long = self.atelier.spawn("x", "Notes", title="A" * 200)
        self.wait_all([named.id, unnamed.id, long.id])
        self.assertEqual(self.atelier.agent_view(named)["title"], "Number labels")
        self.assertEqual(self.atelier.agent_view(unnamed)["title"], "Fix the shop prices", "else its first line")
        self.assertEqual(len(self.atelier.agent_view(long)["title"]), app.Atelier.TITLE_LIMIT)
        mcp = mcp_server.TOOLS[0]
        self.assertEqual(mcp["inputSchema"]["required"], ["title", "task"])

    def test_the_agent_runs_where_its_copy_is(self):
        calls = scenario(self.dir, [text("ok")])
        agent = self.atelier.spawn("look", "Game")
        self.wait_all([agent.id])
        call = calls_of(calls)[0]
        self.assertEqual(call["pwd"], agent.workspace.root, "OpenCode takes its folder from PWD")
        self.assertEqual(os.path.realpath(call["cwd"]), os.path.realpath(agent.workspace.root))
        self.assertTrue(call["config"].endswith(agent.id + ".json"))
        self.assertEqual(self.atelier.agent_view(agent)["max_helps"], opencode_agent.MAX_HELPS)

    def test_asking_claude(self):
        from unittest import mock
        claude = os.path.join(self.dir, "claude.exe")
        open(claude, "w").close()
        self.atelier.config["claude"] = claude
        seen = {}

        def fake_run(argv, **options):
            seen.update(argv=argv, **options)
            return subprocess.CompletedProcess(argv, 0, "Use index 1.\n", "")

        with mock.patch.object(app.subprocess, "run", fake_run):
            self.assertEqual(self.atelier.ask_claude("why nil?"), "Use index 1.\n")
        self.assertEqual(seen["argv"], [claude, "-p", "--model", "opus"])
        self.assertEqual(seen["input"], "why nil?", "the question goes in, not on the command line")
        self.assertFalse(os.path.normcase(seen["cwd"]).startswith(os.path.normcase(app.ROOT)),
                         "away from the conductor's instructions")
        self.assertEqual(seen["creationflags"], app.NO_WINDOW)
        with mock.patch.object(app.subprocess, "run",
                               lambda argv, **o: subprocess.CompletedProcess(argv, 1, "", "limit reached")):
            with self.assertRaisesRegex(RuntimeError, "limit reached"):
                self.atelier.ask_claude("why?")
        self.atelier.config["claude"] = os.path.join(self.dir, "missing.exe")
        with self.assertRaisesRegex(RuntimeError, "not installed"):
            self.atelier.ask_claude("why?")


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
        for name in ("atelier.launcher", "atelier.app", "atelier.opencode_agent", "atelier.terminals"):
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
                         {"spawn_agent", "wait_agent", "list_agents", "agent_log", "agent_diff", "stop_agent", "discard_agent",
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
            self.assertEqual(spawn["inputSchema"]["required"], ["title", "task"], "every agent gets a title")
            mcp_server.run_tool("spawn_agent", {"title": "Number labels", "task": "do it", "project": "Other"})
            self.assertEqual(calls[-1], ("/api/agents", {"task": "do it", "title": "Number labels", "parent": "t1"}))
            self.assertEqual(mcp_server.run_tool("list_agents", {}), [{"id": "a1", "parent": "t1"}], "its own")
            self.assertIn("error", mcp_server.run_tool("start_task", {"task": "x"}))
            self.assertIn("error", mcp_server.run_tool("list_tasks", {}))
        finally:
            mcp_server.TASK, mcp_server.call_atelier = saved

    def test_wait_agent_polls_until_the_end_and_caps_the_wait(self):
        saved = mcp_server.call_atelier
        now = [0.0]
        answers = iter(["queued", "running", "running", "stopped"])
        asked = []

        def fake(path, body=None):
            asked.append(path)
            return {"id": "a1", "status": next(answers)}
        mcp_server.call_atelier = fake
        try:
            sleep = lambda seconds: now.__setitem__(0, now[0] + seconds)
            view = mcp_server.wait_agent("a1", 5, poll=3, clock=lambda: now[0], sleep=sleep)
            self.assertEqual(view, {"id": "a1", "status": "stopped"}, "stopped is an end too")
            self.assertEqual(set(asked), {"/api/agent/a1/status"})
            self.assertEqual(now[0], 9)
            answers = iter(["running"] * 1000)
            now[0] = 0.0
            view = mcp_server.wait_agent("a1", 999, poll=3, clock=lambda: now[0], sleep=sleep)
            self.assertIn("after 10 min", view["note"], "never longer than WAIT_MAX")
            self.assertEqual(now[0], mcp_server.WAIT_MAX * 60)
            answers = iter(["running"] * 1000)
            now[0] = 0.0
            view = mcp_server.wait_agent("a1", "soon", poll=3, clock=lambda: now[0], sleep=sleep)
            self.assertIn(f"after {mcp_server.WAIT_DEFAULT} min", view["note"], "a junk wait falls back")
        finally:
            mcp_server.call_atelier = saved

    def test_the_conductor_is_told_to_wait_with_wait_agent(self):
        self.assertIn("wait_agent", app.DELEGATE)
        self.assertIn("never wait for a commit", app.DELEGATE)
        self.assertIn("wait_agent", app.AGENT_TOOLS, "a task's session may call it without asking")

    def test_atelier_down_is_reported(self):
        saved = mcp_server.ATELIER
        mcp_server.ATELIER = "http://127.0.0.1:1"
        try:
            self.assertIn("not running", mcp_server.run_tool("list_agents", {})["error"])
        finally:
            mcp_server.ATELIER = saved


if __name__ == "__main__":
    unittest.main()
