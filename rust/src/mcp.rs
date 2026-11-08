//! Gives a conductor its hands on the Atelier: an MCP server over stdio.
//!
//! The Claude Code or Antigravity CLI session starts `Ai-telier.exe --mcp` by itself.
//! It only talks to the Atelier running on this PC, at 127.0.0.1. Started with
//! --task <id> it offers the local agents only, and they work from that task's
//! branch, for it.

use std::io::{BufRead, Write};
use std::time::Duration;

use serde_json::{Value, json};

use crate::config::DEFAULT_PORT;
use crate::http::request;
use crate::system::now;

pub const AGENT_TOOLS: [&str; 7] =
    ["spawn_agent", "wait_agent", "list_agents", "agent_log", "agent_diff", "stop_agent", "discard_agent"];
// An agent in these is not over yet; any other status (done, failed, stopped) is its end.
/// What a chief has, besides the local agents.
pub const CHIEF_TOOLS: [&str; 9] = ["start_mission", "start_subagent", "list_branches", "list_tasks", "task_diff", "mission_screen", "tell_mission", "list_requests", "answer_request"];
/// What a super agent has, besides the local agents.
pub const MISSION_TOOLS: [&str; 2] = ["ask_chief", "tell_chief"];
const WAITING: [&str; 2] = ["queued", "running"];
const WAIT_POLL: f64 = 3.0;
// One call waits at most this long, so a message from the user is not held up
// for an agent's whole half hour: the conductor calls again.
pub const WAIT_DEFAULT: f64 = 5.0;
pub const WAIT_MAX: f64 = 10.0;
const ASK_WAIT: f64 = 300.0;
const ASK_POLL: f64 = 2.0;

fn title_schema() -> Value {
    json!({"type": "string", "description": "a short title, 3 to 6 words, shown on the agent's column so the user sees at a glance what it does"})
}

fn id_only() -> Value {
    json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]})
}

fn all_tools() -> Vec<Value> {
    vec![
        json!({"name": "spawn_agent",
               "description": "Start a local model agent (OpenCode) on one precise task, in its own git working copy and branch (atelier/<id>). Agents run one at a time: later ones wait their turn. Returns its id. The task should name the files, the expected result and how to check it.",
               "inputSchema": {"type": "object", "properties": {"title": title_schema(), "task": {"type": "string"},
                   "project": {"type": "string", "description": "default: the project chosen in the Ai-telier"}},
                   "required": ["title", "task"]}}),
        json!({"name": "start_task",
               "description": "Start a Claude Code session on one task, in its own git working copy and branch (atelier/<id>), in a new panel of the Ai-telier, next to the others. Use it to run several sizeable tasks in parallel; give each task different files. The user follows and answers each session in its panel. Returns its id and branch.",
               "inputSchema": {"type": "object", "properties": {"task": {"type": "string"},
                   "project": {"type": "string", "description": "default: the project chosen in the Ai-telier"}},
                   "required": ["task"]}}),
        json!({"name": "list_tasks", "description": "Every task: id, task, branch, running or paused, commits and uncommitted changes.",
               "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "task_diff", "description": "A task's commits and changes since it started.", "inputSchema": id_only()}),
        json!({"name": "wait_agent",
               "description": "Wait for an agent to stop, whatever the reason: returns the moment it is done, failed or stopped, with its status, summary and last log lines. If it is still working after `minutes`, it says so: call again. Use this to wait for an agent; never wait for a commit on its branch, which a failed agent never makes.",
               "inputSchema": {"type": "object", "properties": {"id": {"type": "string"},
                   "minutes": {"type": "number", "description": format!("how long to wait at most (default {WAIT_DEFAULT}, at most {WAIT_MAX})")}},
                   "required": ["id"]}}),
        json!({"name": "list_agents", "description": "Every agent: id, title, task, status, speed, how long it took, how many questions it asked Claude.",
               "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "agent_log", "description": "An agent's log: its reasoning, tool calls and their results.", "inputSchema": id_only()}),
        json!({"name": "agent_diff", "description": "The changes an agent made in its working copy.", "inputSchema": id_only()}),
        json!({"name": "stop_agent", "description": "Ask an agent to stop after its current step.", "inputSchema": id_only()}),
        json!({"name": "discard_agent", "description": "Remove an agent with its working copy and branch.", "inputSchema": id_only()}),
        json!({"name": "ask_chief",
               "description": "Ask your chief to run a shell command you may not run yourself. If it agrees, the command runs in your working copy and you get its exit code and output; if not, you get its reason. If it says it is still waiting, call again with the same command: the same request goes on.",
               "inputSchema": {"type": "object", "properties": {"command": {"type": "string", "description": "the exact command"},
                   "why": {"type": "string", "description": "why the mission needs it, in one sentence"}},
                   "required": ["command", "why"]}}),
        json!({"name": "tell_chief",
               "description": "Tell your chief something it must know: you are blocked, you need a decision, or your mission is over (your one final report, in French). It arrives in its session at once.",
               "inputSchema": {"type": "object", "properties": {"message": {"type": "string"}}, "required": ["message"]}}),
        json!({"name": "start_mission",
               "description": "Start a super agent: an AI session on one mission (Antigravity on the user's Google quota, unless the user chose a Claude account for them), in its own working copy and branch (atelier/<id>), in a new panel. It only sees from_branch and cannot change branch, so choose it on purpose. At most 2 or 3 run at once. Returns its id and branch.",
               "inputSchema": {"type": "object", "properties": {"mission": {"type": "string", "description": "the files, the expected result, what not to touch, how to check it"},
                   "from_branch": {"type": "string", "description": "the branch it starts from; default: the one open in the project's folder"},
                   "project": {"type": "string", "description": "default: the project chosen in the Ai-telier"}},
                   "required": ["mission"]}}),
        json!({"name": "start_subagent",
               "description": "Start a Claude sub agent: a Claude Code session of its own (not an Antigravity super agent), using the user's Claude quota, on one task, in its own working copy and branch (atelier/<id>), in a new panel, while you go on working. Runs in parallel with the others; give each different files. It reports to you when it is done. Returns its id and branch.",
               "inputSchema": {"type": "object", "properties": {"task": {"type": "string", "description": "the files, the expected result, what not to touch, how to check it"},
                   "from_branch": {"type": "string", "description": "the branch it starts from; default: the one open in the project's folder"},
                   "project": {"type": "string", "description": "default: the project chosen in the Ai-telier"}},
                   "required": ["task"]}}),
        json!({"name": "list_branches", "description": "A project's branches, the most recent first, with their last commit, and which one is open in its folder.",
               "inputSchema": {"type": "object", "properties": {"project": {"type": "string", "description": "default: the project chosen in the Ai-telier"}}}}),
        json!({"name": "mission_screen", "description": "What a super agent or a Claude sub agent has on its screen right now: to see if it is working, stuck or waiting for an answer.", "inputSchema": id_only()}),
        json!({"name": "tell_mission", "description": "Write a message to a running super agent or Claude sub agent, in its session: an answer, a correction, the next step.",
               "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}, "message": {"type": "string"}}, "required": ["id", "message"]}}),
        json!({"name": "list_requests", "description": "The requests from super agents waiting for your answer.",
               "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "answer_request",
               "description": "Answer a super agent's request. approve: true runs its command in its working copy, and it gets the output. false refuses, and it reads your reason.",
               "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}, "approve": {"type": "boolean"},
                   "reason": {"type": "string", "description": "why, in one sentence: the super agent reads it"}},
                   "required": ["id", "approve", "reason"]}}),
    ]
}

pub struct Mcp {
    pub port: u16,
    pub task: Option<String>,
    pub mission: bool,
    pub chief: bool,
    pub subagent: bool,
}

impl Mcp {
    /// Who gets what: a free session is a chief, a Claude task can be one, a mission asks, a sub agent reports.
    fn allowed(&self, name: &str) -> bool {
        match &self.task {
            None => !MISSION_TOOLS.contains(&name),
            Some(_) => AGENT_TOOLS.contains(&name) || (self.mission && MISSION_TOOLS.contains(&name)) || (self.chief && CHIEF_TOOLS.contains(&name)) || (self.subagent && name == "tell_chief"),
        }
    }

    pub fn tools(&self) -> Vec<Value> {
        all_tools()
            .into_iter()
            .filter(|tool| self.allowed(tool["name"].as_str().unwrap_or("")))
            .map(|mut tool| {
                if self.task.is_some() && tool["name"] == "spawn_agent" { // the project is the task's
                    let text = format!("{} It starts from your branch's last commit; merge its branch (atelier/<id>) into yours once you have checked its diff.", tool["description"].as_str().unwrap_or(""));
                    tool["description"] = json!(text);
                    tool["inputSchema"]["properties"].as_object_mut().expect("written above").remove("project");
                }
                tool
            })
            .collect()
    }

    fn call(&self, path: &str, body: Option<Value>) -> Value {
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let text = body.map(|body| body.to_string());
        match request(&url, text.as_deref(), Duration::from_secs(60)) {
            Ok((_, answer)) => serde_json::from_str(&answer).unwrap_or_else(|_| json!({"error": "bad answer"})),
            Err(_) => json!({"error": "the Ai-telier is not running: open it first"}),
        }
    }

    pub fn wait_agent(&self, ident: &str, minutes: Option<&Value>, poll: f64, clock: &dyn Fn() -> f64, sleep: &dyn Fn(f64)) -> Value {
        let minutes = minutes.and_then(Value::as_f64).unwrap_or(WAIT_DEFAULT).clamp(0.0, WAIT_MAX);
        let start = clock();
        loop {
            let view = self.call(&format!("/api/agent/{ident}/status"), None);
            let status = view["status"].as_str().unwrap_or("");
            if view.get("error").is_some() || !WAITING.contains(&status) {
                return view;
            }
            if clock() - start >= minutes * 60.0 {
                let mut view = view.clone();
                view["note"] = json!(format!("still {} after {minutes} min of waiting: call wait_agent again", view["status"].as_str().unwrap_or("")));
                return view;
            }
            sleep(poll);
        }
    }

    /// Asks, then waits for the answer, for a while: a tool call should not stay open for long.
    pub fn ask_chief(&self, task: &str, args: &Value, wait: f64, poll: f64, clock: &dyn Fn() -> f64, sleep: &dyn Fn(f64)) -> Value {
        let mut view = self.call("/api/requests", Some(json!({"task": task, "command": args["command"], "why": args["why"]})));
        let start = clock();
        loop {
            let status = view["status"].as_str().unwrap_or("");
            if view.get("error").is_some() || (status != "waiting" && status != "running") {
                return view;
            }
            if clock() - start >= wait {
                view["note"] = json!("your chief has not finished with it: do what you can without it, then call ask_chief again with the same command");
                return view;
            }
            sleep(poll);
            view = self.call(&format!("/api/request/{}", view["id"].as_str().unwrap_or("")), None);
        }
    }

    pub fn run_tool(&self, name: &str, args: &Value) -> Value {
        if !self.allowed(name) {
            return json!({"error": format!("unknown tool: {name}")});
        }
        let id = args["id"].as_str().unwrap_or("");
        match name {
            "spawn_agent" => {
                let mut body = json!({"task": args["task"], "title": args["title"]});
                match &self.task {
                    Some(task) => body["parent"] = json!(task), // from this task's branch, for it
                    None => body["project"] = args["project"].clone(),
                }
                self.call("/api/agents", Some(body))
            }
            "start_task" => self.call("/api/tasks", Some(json!({"task": args["task"], "project": args["project"]}))),
            "list_tasks" => {
                let state = self.call("/api/state", None);
                state.get("tasks").cloned().unwrap_or(state)
            }
            "task_diff" => self.call(&format!("/api/task/{id}/diff"), None),
            "wait_agent" => self.wait_agent(id, args.get("minutes"), WAIT_POLL, &now,
                                            &|seconds| std::thread::sleep(Duration::from_secs_f64(seconds))),
            "list_agents" => {
                let state = self.call("/api/state", None);
                let Some(agents) = state.get("agents").and_then(Value::as_array) else { return state };
                match &self.task {
                    Some(task) => json!(agents.iter().filter(|a| a["parent"] == task.as_str()).collect::<Vec<_>>()),
                    None => json!(agents),
                }
            }
            "agent_log" => self.call(&format!("/api/agent/{id}"), None),
            "agent_diff" => self.call(&format!("/api/agent/{id}/diff"), None),
            "stop_agent" => self.call(&format!("/api/agent/{id}/stop"), Some(json!({}))),
            "discard_agent" => self.call(&format!("/api/agent/{id}/discard"), Some(json!({}))),
            "ask_chief" => match &self.task {
                Some(task) => self.ask_chief(task, args, ASK_WAIT, ASK_POLL, &now, &|seconds| std::thread::sleep(Duration::from_secs_f64(seconds))),
                None => json!({"error": format!("unknown tool: {name}")}),
            },
            "tell_chief" => match &self.task {
                Some(task) => self.call(&format!("/api/mission/{task}/report"), Some(json!({"message": args["message"]}))),
                None => json!({"error": format!("unknown tool: {name}")}),
            },
            "start_mission" => self.call("/api/missions", Some(json!({"mission": args["mission"], "from_branch": args["from_branch"], "project": args["project"]}))),
            "start_subagent" => self.call("/api/subagents", Some(json!({"task": args["task"], "from_branch": args["from_branch"], "project": args["project"]}))),
            "list_branches" => self.call("/api/branches", Some(json!({"project": args["project"]}))),
            "mission_screen" => self.call(&format!("/api/mission/{id}/screen"), None),
            "tell_mission" => self.call(&format!("/api/mission/{id}/message"), Some(json!({"message": args["message"]}))),
            "list_requests" => self.call("/api/requests", None),
            "answer_request" => self.call(&format!("/api/request/{id}"), Some(json!({"approve": args["approve"], "reason": args["reason"]}))),
            _ => json!({"error": format!("unknown tool: {name}")}),
        }
    }

    /// One JSON-RPC message in, its reply out (None for notifications).
    pub fn handle(&self, message: &Value, tool: &dyn Fn(&str, &Value) -> Value) -> Option<Value> {
        let ident = message.get("id")?.clone();
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
        let result = match message["method"].as_str().unwrap_or("") {
            "initialize" => json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "atelier", "version": "1.0"}}),
            "tools/list" => json!({"tools": self.tools()}),
            "tools/call" => {
                let empty = json!({});
                let output = tool(params["name"].as_str().unwrap_or(""), params.get("arguments").unwrap_or(&empty));
                json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(&output).unwrap_or_default()}],
                       "isError": output.get("error").is_some()})
            }
            "ping" => json!({}),
            _ => return Some(json!({"jsonrpc": "2.0", "id": ident, "error": {"code": -32601, "message": "unknown method"}})),
        };
        Some(json!({"jsonrpc": "2.0", "id": ident, "result": result}))
    }
}

/// `Ai-telier.exe --mcp [--port N] [--task id] [--mission] [--chief] [--subagent]`: speaks over stdin and stdout until they close.
pub fn main(args: &[String]) {
    let value_of = |flag: &str| args.iter().position(|a| a == flag).and_then(|at| args.get(at + 1)).cloned();
    let mcp = Mcp {
        port: value_of("--port").and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT),
        task: value_of("--task"),
        mission: args.iter().any(|a| a == "--mission"),
        chief: args.iter().any(|a| a == "--chief"),
        subagent: args.iter().any(|a| a == "--subagent"),
    };
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(message) => mcp.handle(&message, &|name, args| mcp.run_tool(name, args)),
            Err(error) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32603, "message": error.to_string()}})),
        };
        if let Some(reply) = reply {
            let _ = writeln!(stdout, "{reply}");
            let _ = stdout.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn the_protocol() {
        let mcp = Mcp { port: 1, task: None, mission: false, chief: false, subagent: false };
        let tool = |_: &str, _: &Value| json!({"id": "x1"});
        let init = mcp.handle(&json!({"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}), &tool).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "atelier");
        assert_eq!(mcp.handle(&json!({"method": "notifications/initialized"}), &tool), None);
        let list = mcp.handle(&json!({"id": 2, "method": "tools/list"}), &tool).unwrap();
        let names: Vec<_> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect();
        for name in AGENT_TOOLS.iter().chain(&CHIEF_TOOLS).chain(&["start_task"]) {
            assert!(names.iter().any(|n| n == name), "{name}");
        }
        let reply = mcp.handle(&json!({"id": 3, "method": "tools/call", "params": {"name": "spawn_agent", "arguments": {"task": "do it"}}}), &tool).unwrap();
        assert_eq!(reply["result"]["isError"], false);
        assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("x1"));
        let unknown = mcp.handle(&json!({"id": 4, "method": "nope"}), &tool).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
    }

    #[test]
    fn a_task_gets_the_local_agents_only() {
        let mcp = Mcp { port: 1, task: Some("t1".to_owned()), mission: false, chief: false, subagent: false };
        let tools = mcp.tools();
        assert_eq!(tools.len(), AGENT_TOOLS.len());
        let spawn = tools.iter().find(|t| t["name"] == "spawn_agent").unwrap();
        assert!(spawn["inputSchema"]["properties"].get("project").is_none(), "the task's project");
        assert!(spawn["description"].as_str().unwrap().contains("merge"));
        assert_eq!(spawn["inputSchema"]["required"], json!(["title", "task"]), "every agent gets a title");
        assert!(mcp.run_tool("start_task", &json!({"task": "x"})).get("error").is_some());
        assert!(mcp.run_tool("list_tasks", &json!({})).get("error").is_some());
    }

    #[test]
    fn the_atelier_down_is_reported() {
        let mcp = Mcp { port: 1, task: None, mission: false, chief: false, subagent: false };
        assert!(mcp.run_tool("list_agents", &json!({}))["error"].as_str().unwrap().contains("not running"));
    }

    fn fake_atelier(answers: Vec<&'static str>) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        let answers = std::sync::Mutex::new(answers.into_iter());
        let route: std::sync::Arc<crate::http::Route> = std::sync::Arc::new(move |_, parts, _| {
            log.lock().unwrap().push(format!("/{}", parts.join("/")));
            let status = answers.lock().unwrap().next().unwrap_or("running");
            (200, json!({"id": "a1", "status": status}))
        });
        (crate::http::serve(0, route).unwrap().port, asked)
    }

    #[test]
    fn wait_agent_polls_until_the_end_and_caps_the_wait() {
        let (port, asked) = fake_atelier(vec!["queued", "running", "running", "stopped"]);
        let mcp = Mcp { port, task: None, mission: false, chief: false, subagent: false };
        let time = Cell::new(0.0);
        let (clock, sleep) = (|| time.get(), |seconds: f64| time.set(time.get() + seconds));
        let view = mcp.wait_agent("a1", Some(&json!(5)), 3.0, &clock, &sleep);
        assert_eq!(view, json!({"id": "a1", "status": "stopped"}), "stopped is an end too");
        assert_eq!(time.get(), 9.0);
        assert!(asked.lock().unwrap().iter().all(|path| path == "/api/agent/a1/status"));

        let (port, _) = fake_atelier(vec![]);
        let mcp = Mcp { port, task: None, mission: false, chief: false, subagent: false };
        let polls = RefCell::new(0);
        let time = Cell::new(0.0);
        let (clock, sleep) = (|| time.get(), |_: f64| { *polls.borrow_mut() += 1; time.set(time.get() + 120.0); });
        let view = mcp.wait_agent("a1", Some(&json!(999)), 3.0, &clock, &sleep);
        assert!(view["note"].as_str().unwrap().contains("after 10 min"), "never longer than WAIT_MAX");
        assert_eq!(*polls.borrow(), 5);
        time.set(0.0);
        let view = mcp.wait_agent("a1", Some(&json!("soon")), 3.0, &clock, &sleep);
        assert!(view["note"].as_str().unwrap().contains("after 5 min"), "a junk wait falls back");
    }
}
