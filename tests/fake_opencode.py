"""Stands in for `opencode run --format json` in the tests.

The scenario file named by $FAKE_OPENCODE holds one list of steps per run:
each run takes the next list. A step is a JSON event to print, or one of
    {"write": "path", "content": "..."}  make a file in the working copy
    {"sleep": seconds}
    {"exit": code}
    "text"                               a line that is not JSON
Every run's arguments are appended to <scenario>.calls, one JSON line each.
"""

import json
import os
import sys
import time

scenario = os.environ["FAKE_OPENCODE"]
calls = scenario + ".calls"
with open(calls, "a", encoding="utf-8") as handle:
    handle.write(json.dumps({"argv": sys.argv[1:], "cwd": os.getcwd(), "pwd": os.environ.get("PWD"),
                             "config": os.environ.get("OPENCODE_CONFIG")}) + "\n")
with open(calls, encoding="utf-8") as handle:
    run = sum(1 for _ in handle) - 1
with open(scenario, encoding="utf-8") as handle:
    runs = json.load(handle)
steps = runs[run] if run < len(runs) else [{"type": "text", "part": {"text": "nothing more to do"}}]

code = 0
for step in steps:
    if isinstance(step, str):  # a line that is not JSON, as OpenCode prints on a crash
        print(step, flush=True)
    elif "write" in step:
        path = os.path.join(os.getcwd(), step["write"])
        os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
        with open(path, "w", encoding="utf-8") as handle:
            handle.write(step.get("content", ""))
    elif "sleep" in step:
        time.sleep(step["sleep"])
    elif "exit" in step:
        code = step["exit"]
    else:
        event = {"timestamp": int(time.time() * 1000), "sessionID": "ses_fake", **step}
        print(json.dumps(event), flush=True)
sys.exit(code)
