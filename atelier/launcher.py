"""Starts the Atelier: the local model, then the page in the browser.

    Double-click Atelier.pyw     # no console; stop it from the page
    python Atelier.pyw           # same, from a terminal (Ctrl+C also stops it)
    python Atelier.pyw --no-open # just serve it

If it is already running, starting it again only opens the page.
Nothing stays running once it is stopped.
"""

import json
import os
import subprocess
import sys
import time
import urllib.request
import webbrowser

from .app import DATA, Atelier, load_config, serve


# The app's window: Edge (or Chrome) in app mode, with a profile of its own
# under data/ so it is a window of its own, gone with the Atelier.
BROWSERS = [
    os.path.join(os.environ.get("ProgramFiles(x86)", ""), "Microsoft", "Edge", "Application", "msedge.exe"),
    os.path.join(os.environ.get("ProgramFiles", ""), "Microsoft", "Edge", "Application", "msedge.exe"),
    os.path.join(os.environ.get("ProgramFiles", ""), "Google", "Chrome", "Application", "chrome.exe"),
    os.path.join(os.environ.get("LOCALAPPDATA", ""), "Google", "Chrome", "Application", "chrome.exe"),
]


def open_window(url):
    """The Atelier's own window, or a browser tab when no Edge or Chrome is
    found. Returns the window's process, to know when it is closed."""
    for browser in BROWSERS:
        if os.path.isfile(browser):
            return subprocess.Popen([browser, f"--app={url}", "--window-size=1500,920",
                                     "--user-data-dir=" + os.path.join(DATA, "window"),
                                     "--no-first-run", "--no-default-browser-check"])
    webbrowser.open(url)
    return None


WINDOW_GONE = 150  # seconds without news from the page


def already_running(url):
    try:
        with urllib.request.urlopen(url + "/api/state", timeout=2) as response:
            return "model" in json.load(response)
    except (OSError, ValueError):
        return False


def main():
    config = load_config()
    url = f"http://127.0.0.1:{config['port']}"
    if already_running(url):
        open_window(url)
        return
    if sys.stdout is None:  # started without a console (Atelier.pyw): keep a log instead
        os.makedirs(DATA, exist_ok=True)
        log = open(os.path.join(DATA, "atelier.log"), "a", encoding="utf-8", buffering=1)

        class Stamped:
            """Each finished line, with the time it was written."""
            pending = ""

            def write(self, text):
                self.pending += text
                while "\n" in self.pending:
                    line, self.pending = self.pending.split("\n", 1)
                    if line.strip():
                        log.write(time.strftime("%H:%M:%S ") + line.strip() + "\n")

            def flush(self):
                log.flush()

        sys.stdout = sys.stderr = Stamped()
    atelier = Atelier(config)
    # The port first: from now on a second start only opens the window.
    try:
        server = serve(atelier, config["port"])
    except OSError:
        open_window(url)
        return
    window = None if "--no-open" in sys.argv else open_window(url)
    print("Atelier: starting the local model...")
    atelier.backend.start()
    print("Atelier:", atelier.backend.note)
    print("Atelier: open", url)
    try:
        # Closing the window closes the app, like any app (the page stops
        # asking for news); so does the page's stop button. The wait is long
        # because a minimised window is slowed down to one call a minute.
        while not atelier.quit.wait(1):
            seen = atelier.last_seen
            if window is not None and seen is not None and time.time() - seen > WINDOW_GONE:
                print("Atelier: the window was closed")
                break
        time.sleep(0.5)  # let the page get its answer before the server goes
    except KeyboardInterrupt:
        pass
    finally:
        for agent in list(atelier.agents.values()):
            agent.stop()
        atelier.close_all()
        atelier.projects.stop_all()
        server.shutdown()
        server.server_close()
        atelier.backend.stop()
        print("Atelier: stopped.")

