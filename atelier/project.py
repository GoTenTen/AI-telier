"""The side panel's project card: the branch, Rojo, Studio and the tests.

Rojo started from here is the Atelier's own: it stops with the Atelier. A
Rojo started elsewhere (a terminal) still shows as running, and is left
alone.
"""

import os
import re
import shutil
import subprocess
import threading
import time
import urllib.request

NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)
ROJO_PORT = 34872
OUTPUT_LIMIT = 60_000  # characters of a test run kept for the page


def git_line(*args, cwd):
    try:
        done = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, encoding="utf-8",
                              errors="replace", timeout=10, creationflags=NO_WINDOW)
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return done.stdout.strip() if done.returncode == 0 else ""


def rojo_answers(port=ROJO_PORT):
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/rojo", timeout=1) as response:
            return response.status == 200
    except OSError:
        return False


def studio_open():
    try:
        done = subprocess.run(["tasklist", "/FI", "IMAGENAME eq RobloxStudioBeta.exe", "/NH"], capture_output=True,
                              text=True, errors="replace", timeout=10, creationflags=NO_WINDOW)
    except (OSError, subprocess.TimeoutExpired):
        return False
    return "RobloxStudioBeta.exe" in done.stdout


def summarise(output):
    """The line the page shows for a test run: the suite's own count when it
    prints one ("headless: 246526 passed, 0 failed")."""
    found = re.findall(r"(\d+) passed, (\d+) failed", output)
    if found:
        passed, failed = found[-1]
        return f"{int(passed):,}".replace(",", " ") + f" ok, {failed} en échec"
    lines = [line for line in output.splitlines() if line.strip()]
    return lines[-1][:120] if lines else ""


class Projects:
    def __init__(self, config, data, rojo_answers=rojo_answers, studio_open=studio_open):
        self.config = config
        self.data = data  # Rojo's log goes there
        self.rojo = {}    # project -> the Rojo process the Atelier started
        self.tests = {}   # project -> the last test run
        self.lock = threading.Lock()
        self._rojo_answers = rojo_answers
        self._studio_open = studio_open
        self._studio = (0.0, False)  # tasklist is slow to ask every second

    def settings(self, name):
        if name not in self.config["projects"]:
            raise ValueError("unknown project: " + str(name))
        return self.config["projects"][name]

    def studio(self):
        when, reading = self._studio
        if time.time() - when > 5:
            reading = self._studio_open()
            self._studio = (time.time(), reading)
        return reading

    def start_rojo(self, name):
        settings = self.settings(name)
        command = settings.get("serve")
        if not command:
            raise ValueError("no Rojo for " + name)
        if self.rojo_running(name):
            return
        # Rokit puts Rojo in the profile; a window started from the taskbar
        # may not have that folder on its PATH.
        rokit = os.path.join(os.path.expanduser("~"), ".rokit", "bin", command[0] + ".exe")
        program = shutil.which(command[0]) or (rokit if os.path.isfile(rokit) else command[0])
        command = [program, *command[1:]]
        os.makedirs(self.data, exist_ok=True)
        log = open(os.path.join(self.data, "rojo.log"), "a", encoding="utf-8")
        try:
            process = subprocess.Popen(command, cwd=settings["path"], stdout=log, stderr=subprocess.STDOUT,
                                       creationflags=NO_WINDOW)
        except OSError as error:
            raise ValueError("Rojo did not start: " + str(error))
        finally:
            log.close()
        with self.lock:
            self.rojo[name] = process

    def stop_rojo(self, name):
        with self.lock:
            process = self.rojo.pop(name, None)
        if process is not None and process.poll() is None:
            process.terminate()
            try:
                process.wait(5)
            except subprocess.TimeoutExpired:
                process.kill()

    def stop_all(self):
        for name in list(self.rojo):
            self.stop_rojo(name)

    def rojo_running(self, name):
        process = self.rojo.get(name)
        return (process is not None and process.poll() is None) or self._rojo_answers()

    def run_tests(self, name):
        settings = self.settings(name)
        if not settings.get("test"):
            raise ValueError("no tests for " + name)
        return self.run_tests_at(name, settings["path"], settings["test"])

    def run_tests_at(self, key, path, command):
        """Runs a test command in the background, once at a time per key (a
        project, or a task's copy)."""
        with self.lock:
            if self.tests.get(key, {}).get("state") == "running":
                return self.tests[key]
            run = {"state": "running", "started": time.time(), "seconds": 0, "summary": "", "output": ""}
            self.tests[key] = run
        threading.Thread(target=self._test, args=(path, command, run), daemon=True).start()
        return run

    def _test(self, path, command, run):
        try:
            done = subprocess.run(command, cwd=path, capture_output=True, text=True,
                                  encoding="utf-8", errors="replace", timeout=1800, creationflags=NO_WINDOW)
            output, ok = done.stdout + done.stderr, done.returncode == 0
        except (OSError, subprocess.TimeoutExpired) as error:
            output, ok = str(error), False
        run.update(state="passed" if ok else "failed", seconds=round(time.time() - run["started"], 1),
                   summary=summarise(output), output=output[-OUTPUT_LIMIT:])

    def run_view(self, key):
        run = self.tests.get(key)
        return None if run is None else {k: v for k, v in run.items() if k != "output"}

    def output_of(self, key):
        run = self.tests.get(key)
        return "" if run is None else run["output"]

    def view(self, name):
        settings = self.settings(name)
        path = settings["path"]
        changes = git_line("status", "--porcelain", cwd=path)
        return {
            "name": name,
            "path": path,
            "roblox": bool(settings.get("serve")),
            "branch": git_line("branch", "--show-current", cwd=path),
            "changes": len(changes.splitlines()) if changes else 0,
            "rojo": {"available": bool(settings.get("serve")), "running": self.rojo_running(name),
                     "ours": name in self.rojo and self.rojo[name].poll() is None},
            "studio": self.studio(),
            "tests": self.run_view(name),
        }

    def test_output(self, name):
        self.settings(name)
        return self.output_of(name)
