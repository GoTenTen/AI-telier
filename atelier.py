"""Starts the Atelier: the local model, then the page in the browser.

    python atelier.py            # open the page too
    python atelier.py --no-open  # just serve it

Stop it with Ctrl+C. Nothing stays running afterwards.
"""

import sys
import time
import webbrowser

from atelier.app import Atelier, load_config, serve


def main():
    config = load_config()
    atelier = Atelier(config)
    print("Atelier: starting the local model...")
    atelier.backend.start()
    print("Atelier:", atelier.backend.note)
    server = serve(atelier, config["port"])
    url = f"http://127.0.0.1:{config['port']}"
    print("Atelier: open", url, "(Ctrl+C to stop)")
    if "--no-open" not in sys.argv:
        webbrowser.open(url)
    try:
        while True:
            time.sleep(1)
    except KeyboardInterrupt:
        pass
    finally:
        for agent in list(atelier.agents.values()):
            agent.stop()
        server.shutdown()
        server.server_close()
        atelier.backend.stop()
        print("Atelier: stopped.")


if __name__ == "__main__":
    main()
