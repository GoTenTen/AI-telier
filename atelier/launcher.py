"""Starts the Atelier: the local model, then the page in the browser.

    Double-click Atelier.pyw     # no console; stop it from the page
    python Atelier.pyw           # same, from a terminal (Ctrl+C also stops it)
    python Atelier.pyw --no-open # just serve it

If it is already running, starting it again only opens the page.
Nothing stays running once it is stopped.
"""

import json
import os
import sys
import time
import urllib.request
import webbrowser

from .app import DATA, Atelier, load_config, serve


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
        webbrowser.open(url)
        return
    if sys.stdout is None:  # started without a console (Atelier.pyw): keep a log instead
        os.makedirs(DATA, exist_ok=True)
        sys.stdout = sys.stderr = open(os.path.join(DATA, "atelier.log"), "a", encoding="utf-8", buffering=1)
    atelier = Atelier(config)
    print("Atelier: starting the local model...")
    atelier.backend.start()
    print("Atelier:", atelier.backend.note)
    server = serve(atelier, config["port"])
    print("Atelier: open", url)
    if "--no-open" not in sys.argv:
        webbrowser.open(url)
    try:
        while not atelier.quit.wait(1):
            pass
        time.sleep(0.5)  # let the page get its answer before the server goes
    except KeyboardInterrupt:
        pass
    finally:
        for agent in list(atelier.agents.values()):
            agent.stop()
        server.shutdown()
        server.server_close()
        atelier.backend.stop()
        print("Atelier: stopped.")

