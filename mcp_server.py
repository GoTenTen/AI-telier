"""Gives Claude Code its hands on the Atelier: an MCP server over stdio.

Claude Code starts it by itself when launched from the Atelier folder
(.mcp.json there names it). It only talks to the Atelier running on this
PC, at 127.0.0.1.

A task's session starts it with --task <id>: then it offers the local
agents only, and they work from that task's branch, for it.
"""

import json
import sys
import time
import urllib.error
import urllib.request

ATELIER = "http://127.0.0.1:7878"
TASK = None  # the task this server works for, with --task
AGENT_TOOLS = {"spawn_agent", "wait_agent", "list_agents", "agent_log", "agent_diff", "stop_agent", "discard_agent"}
# An agent in these is not over yet; any other status (done, failed, stopped) is its end.
WAITING = {"queued", "running"}
WAIT_POLL = 3
# One call waits at most this long, so a message from the user is not held up
# for an agent's whole half hour: the conductor calls again.
WAIT_DEFAULT = 5
WAIT_MAX = 10

TITLE = {"type": "string", "description": "a short title, 3 to 6 words, shown on the agent's column so the "
                                        "user sees at a glance what it does"}
TOOLS = [
    {"name": "spawn_agent",
     "description": "Start a local model agent (OpenCode) on one precise task, in its own git working copy "
                    "and branch (atelier/<id>). Agents run one at a time: later ones wait their turn. "
                    "Returns its id. The task should name the files, the expected result and how to check it.",
     "inputSchema": {"type": "object", "properties": {
         "title": TITLE,
         "task": {"type": "string"},
         "project": {"type": "string", "description": "default: the project chosen in the Atelier"}},
         "required": ["title", "task"]}},
    {"name": "start_task",
     "description": "Start a Claude Code session on one task, in its own git working copy and branch "
                    "(atelier/<id>), in a new panel of the Atelier, next to the others. Use it to run "
                    "several sizeable tasks in parallel; give each task different files. The user follows "
                    "and answers each session in its panel. Returns its id and branch.",
     "inputSchema": {"type": "object", "properties": {
         "task": {"type": "string"},
         "project": {"type": "string", "description": "default: the project chosen in the Atelier"}},
         "required": ["task"]}},
    {"name": "list_tasks", "description": "Every Claude Code task: id, task, branch, running or paused, "
                                          "commits and uncommitted changes.",
     "inputSchema": {"type": "object", "properties": {}}},
    {"name": "task_diff", "description": "A task's commits and changes since it started.",
     "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}},
    {"name": "wait_agent",
     "description": "Wait for an agent to stop, whatever the reason: returns the moment it is done, failed "
                    "or stopped, with its status, summary and last log lines. If it is still working after "
                    "`minutes`, it says so: call again. Use this to wait for an agent; never wait for a "
                    "commit on its branch, which a failed agent never makes.",
     "inputSchema": {"type": "object", "properties": {
         "id": {"type": "string"},
         "minutes": {"type": "number", "description": f"how long to wait at most (default {WAIT_DEFAULT}, "
                                                      f"at most {WAIT_MAX})"}},
         "required": ["id"]}},
    {"name": "list_agents", "description": "Every agent: id, title, task, status, speed, how long it took, "
                                           "how many questions it asked Claude.",
     "inputSchema": {"type": "object", "properties": {}}},
    {"name": "agent_log", "description": "An agent's log: its reasoning, tool calls and their results.",
     "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}},
    {"name": "agent_diff", "description": "The changes an agent made in its working copy.",
     "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}},
    {"name": "stop_agent", "description": "Ask an agent to stop after its current step.",
     "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}},
    {"name": "discard_agent", "description": "Remove an agent with its working copy and branch.",
     "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}},
]


def tools():
    if TASK is None:
        return TOOLS
    shown = []
    for spec in TOOLS:
        if spec["name"] not in AGENT_TOOLS:
            continue
        if spec["name"] == "spawn_agent":  # the project is the task's
            spec = {**spec, "description": spec["description"] + " It starts from your branch's last commit; "
                    "merge its branch (atelier/<id>) into yours once you have checked its diff.",
                    "inputSchema": {"type": "object", "properties": {"title": TITLE, "task": {"type": "string"}},
                                    "required": ["title", "task"]}}
        shown.append(spec)
    return shown


def call_atelier(path, body=None):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(ATELIER + path, data=data, headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        return json.load(error)
    except OSError:
        return {"error": "the Atelier is not running: double-click Atelier.pyw"}


def wait_agent(ident, minutes=WAIT_DEFAULT, poll=WAIT_POLL, clock=time.time, sleep=time.sleep):
    """The agent's view once it has stopped, or after `minutes` with a note that it still works."""
    try:
        minutes = min(max(float(minutes), 0), WAIT_MAX)
    except (TypeError, ValueError):
        minutes = WAIT_DEFAULT
    start = clock()
    while True:
        view = call_atelier(f"/api/agent/{ident}/status")
        if "error" in view or view.get("status") not in WAITING:
            return view
        if clock() - start >= minutes * 60:
            return {**view, "note": f"still {view['status']} after {minutes:g} min of waiting: call wait_agent again"}
        sleep(poll)


def run_tool(name, args):
    if TASK is not None and name not in AGENT_TOOLS:
        return {"error": "unknown tool: " + name}
    if name == "spawn_agent":
        if TASK is not None:  # from this task's branch, for it
            return call_atelier("/api/agents", {"task": args.get("task", ""), "title": args.get("title"),
                                                "parent": TASK})
        return call_atelier("/api/agents", {"task": args.get("task", ""), "title": args.get("title"),
                                            "project": args.get("project")})
    if name == "start_task":
        return call_atelier("/api/tasks", {"task": args.get("task", ""), "project": args.get("project")})
    if name == "list_tasks":
        state = call_atelier("/api/state")
        return state.get("tasks", state)
    if name == "task_diff":
        return call_atelier(f"/api/task/{args['id']}/diff")
    if name == "wait_agent":
        return wait_agent(args["id"], args.get("minutes", WAIT_DEFAULT))
    if name == "list_agents":
        state = call_atelier("/api/state")
        agents = state.get("agents", state) if isinstance(state, dict) else state
        if TASK is not None and isinstance(agents, list):
            agents = [a for a in agents if a.get("parent") == TASK]
        return agents
    if name == "agent_log":
        return call_atelier(f"/api/agent/{args['id']}")
    if name == "agent_diff":
        return call_atelier(f"/api/agent/{args['id']}/diff")
    if name == "stop_agent":
        return call_atelier(f"/api/agent/{args['id']}/stop", {})
    if name == "discard_agent":
        return call_atelier(f"/api/agent/{args['id']}/discard", {})
    return {"error": "unknown tool: " + name}


def handle(message, tool=run_tool):
    """One JSON-RPC message in, its reply out (None for notifications)."""
    method, ident = message.get("method"), message.get("id")
    if ident is None:
        return None
    if method == "initialize":
        result = {"protocolVersion": message.get("params", {}).get("protocolVersion", "2025-06-18"),
                  "capabilities": {"tools": {}}, "serverInfo": {"name": "atelier", "version": "1.0"}}
    elif method == "tools/list":
        result = {"tools": tools()}
    elif method == "tools/call":
        params = message.get("params", {})
        output = tool(params.get("name", ""), params.get("arguments") or {})
        result = {"content": [{"type": "text", "text": json.dumps(output, ensure_ascii=False, indent=1)}],
                  "isError": isinstance(output, dict) and "error" in output}
    elif method == "ping":
        result = {}
    else:
        return {"jsonrpc": "2.0", "id": ident, "error": {"code": -32601, "message": "unknown method"}}
    return {"jsonrpc": "2.0", "id": ident, "result": result}


def main():
    global TASK
    if "--task" in sys.argv[1:-1]:
        TASK = sys.argv[sys.argv.index("--task") + 1]
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            reply = handle(json.loads(line))
        except Exception as error:
            reply = {"jsonrpc": "2.0", "id": None, "error": {"code": -32603, "message": str(error)}}
        if reply is not None:
            sys.stdout.write(json.dumps(reply) + "\n")
            sys.stdout.flush()


if __name__ == "__main__":
    main()
