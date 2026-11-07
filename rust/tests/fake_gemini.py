"""A stand-in for Google's API: makes the real Gemini CLI call the scripted tools, logs what comes back.

usage: fake_gemini.py PORT SCRIPT.json LOG
"""
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

port, script_path, log_path = int(sys.argv[1]), sys.argv[2], sys.argv[3]
script = json.load(open(script_path, encoding="utf-8"))
state = {"next": 0}


def log(item):
    with open(log_path, "a", encoding="utf-8") as out:
        out.write(json.dumps(item, ensure_ascii=False) + "\n")


def tools_wanted(body):
    return any(t.get("functionDeclarations") for t in body.get("tools", []))


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b"{}")

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        if "streamGenerateContent" not in self.path:
            if "countTokens" in self.path:
                answer = {"totalTokens": 10}
            else:
                answer = {"candidates": [{"content": {"role": "model", "parts": [{"text": '{"reasoning":"x","model_choice":"flash"}'}]}, "finishReason": "STOP"}]}
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps(answer).encode())
            return
        contents = body.get("contents", [])
        if tools_wanted(body) and not state.get("first_user"):
            state["first_user"] = True
            log({"first_user": json.dumps(contents, ensure_ascii=False)[:20000]})
        last = contents[-1] if contents else {}
        results = [p["functionResponse"] for p in last.get("parts", []) if "functionResponse" in p]
        tools = [d.get("name") for t in body.get("tools", []) for d in t.get("functionDeclarations", [])]
        for result in results:
            log({"result_of": result.get("name"), "response": result.get("response")})
        if tools and state.get("seen") != tools:
            state["seen"] = tools
            log({"tools": tools, "model": self.path})
        if tools and state["next"] < len(script):
            step = script[state["next"]]
            state["next"] += 1
            log({"asks": step})
            parts = [{"functionCall": {"name": step["name"], "args": step["args"]}}]
        else:
            parts = [{"text": "finished"}]
        chunk = {"candidates": [{"content": {"role": "model", "parts": parts}, "finishReason": "STOP", "index": 0}],
                 "usageMetadata": {"promptTokenCount": 1, "candidatesTokenCount": 1, "totalTokenCount": 2}}
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(("data: " + json.dumps(chunk) + "\n\n").encode())


ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
