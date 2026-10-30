"""Gives Claude Code its hands on the Atelier: an MCP server over stdio.

Claude Code starts it by itself when launched from the Atelier folder
(.mcp.json there names it). It only talks to the Atelier running on this
PC, at 127.0.0.1.
"""

import json
import sys
import urllib.error
import urllib.request

ATELIER = "http://127.0.0.1:7878"

TOOLS = [
    {"name": "spawn_agent",
     "description": "Start a local model agent on one precise, small task, in its own git working copy "
                    "and branch (atelier/<id>). Returns its id. The task should name the files, the "
                    "expected result and how to check it.",
     "inputSchema": {"type": "object", "properties": {
         "task": {"type": "string"}, "project": {"type": "string", "default": "LaMenace"}},
         "required": ["task"]}},
    {"name": "start_task",
     "description": "Start a Claude Code session on one task, in its own git working copy and branch "
                    "(atelier/<id>), in a new panel of the Atelier, next to the others. Use it to run "
                    "several sizeable tasks in parallel; give each task different files. The user follows "
                    "and answers each session in its panel. Returns its id and branch.",
     "inputSchema": {"type": "object", "properties": {
         "task": {"type": "string"}, "project": {"type": "string", "default": "LaMenace"}},
         "required": ["task"]}},
    {"name": "list_tasks", "description": "Every Claude Code task: id, task, branch, running or paused, "
                                          "commits and uncommitted changes.",
     "inputSchema": {"type": "object", "properties": {}}},
    {"name": "task_diff", "description": "A task's commits and changes since it started.",
     "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}},
    {"name": "list_agents", "description": "Every agent: id, task, status, steps, speed.",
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


def run_tool(name, args):
    if name == "spawn_agent":
        return call_atelier("/api/agents", {"task": args.get("task", ""), "project": args.get("project", "LaMenace")})
    if name == "start_task":
        return call_atelier("/api/tasks", {"task": args.get("task", ""), "project": args.get("project", "LaMenace")})
    if name == "list_tasks":
        state = call_atelier("/api/state")
        return state.get("tasks", state)
    if name == "task_diff":
        return call_atelier(f"/api/task/{args['id']}/diff")
    if name == "list_agents":
        return call_atelier("/api/state")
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
        result = {"tools": TOOLS}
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
