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

pub const AGENT_TOOLS: [&str; 8] =
    ["start_local_model", "spawn_agent", "wait_agent", "list_agents", "agent_log", "agent_diff", "stop_agent", "discard_agent"];
// An agent in these is not over yet; any other status (done, failed, stopped) is its end.
/// What a chief has, besides the local agents.
pub const CHIEF_TOOLS: [&str; 13] = ["start_mission", "start_subagent", "list_branches", "list_tasks", "task_diff", "mission_screen", "tell_mission", "list_requests", "answer_request", "close_task", "remove_task", "merge_task", "push_branch"];
/// Blender's, for every session: the add-on in the open Blender answers them directly.
pub const BLENDER_TOOLS: [&str; 8] = ["blender_scene", "blender_object", "blender_run", "blender_look", "blender_look_around", "blender_save_model", "blender_models", "blender_open_model"];
/// The Blender tools used without being asked: they look, or keep a copy of the
/// model in the project. A script (blender_run) can do anything Python can, and
/// opening a model replaces the scene: the player allows each one, in the session.
pub const BLENDER_LOOKING: [&str; 6] = ["blender_scene", "blender_object", "blender_look", "blender_look_around", "blender_save_model", "blender_models"];
/// The sides blender_look_around shows, in its picture's order: (name, yaw, pitch).
pub const AROUND: [(&str, f64, f64); 4] = [("front", -90.0, 0.0), ("right side", 0.0, 0.0), ("top", -90.0, 89.0), ("three-quarter", -45.0, 22.0)];
/// How long start_local_model waits for the model to load, and how often it looks.
const MODEL_WAIT: f64 = 240.0;
const MODEL_POLL: f64 = 2.0;
/// How long a script in Blender may take.
const BLENDER_RUN_WAIT: Duration = Duration::from_secs(300);
const BLENDER_WAIT: Duration = Duration::from_secs(60);
/// How long Blender may take to start for the panel.
const BLENDER_START: Duration = Duration::from_secs(60);
/// For every session: the list of its steps, read from its conversation (`steps.rs`). The tool itself does nothing.
pub const STEPS_TOOL: &str = "show_steps";
/// For every session: a page it made, shown in the window. Read from its conversation too.
pub const MOCKUP_TOOL: &str = "show_mockup";
/// What a super agent has, besides the local agents.
pub const MISSION_TOOLS: [&str; 4] = ["ask_chief", "tell_chief", "run_python", "run_blender"];
/// What a super agent has for the sub agents it started, and for no other task.
pub const SUPER_TOOLS: [&str; 8] = ["start_subagent", "list_tasks", "task_diff", "mission_screen", "tell_mission", "close_task", "merge_task", "remove_task"];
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
        json!({"name": "start_local_model",
               "description": "Start the local model the user chose, which the local agents (spawn_agent) run on. It takes the graphics card; loading takes up to a few minutes, and this waits until it is ready (or says it is still loading: call again). Start it only when you are about to give agents work.",
               "inputSchema": {"type": "object", "properties": {}}}),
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
        json!({"name": "list_tasks", "description": "Every task: id, task, branch, running or paused, finished (when the user filed it away as done, else null), commits and uncommitted changes.",
               "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "task_diff", "description": "A task's commits and changes since it started.", "inputSchema": id_only()}),
        json!({"name": "close_task",
               "description": "Close the session of a task, super agent or Claude sub agent that is done or no longer needed: its panel closes, and it shows paused in the Ai-telier. Its copy, branch and conversation stay; the user can resume it.",
               "inputSchema": id_only()}),
        json!({"name": "merge_task",
               "description": "Only when the user asks you to: merge a task's, super agent's or Claude sub agent's branch into the branch it started from, in the project's folder (which must be on that branch), as the window's « Fusionner » does. Changes not committed in its copy are committed first. A conflict changes nothing. Then the task, its copy and its branch are gone. It does not push.",
               "inputSchema": id_only()}),
        json!({"name": "push_branch",
               "description": "Only when the user asks you to: push a branch of a project to its GitHub (origin). Without branch, the one open in the project's folder. If GitHub wants the user to sign in again, the answer says so: tell the user.",
               "inputSchema": {"type": "object", "properties": {"branch": {"type": "string"},
                   "project": {"type": "string", "description": "default: the project chosen in the Ai-telier"}}}}),
        json!({"name": "remove_task",
               "description": "Take a task, super agent or Claude sub agent off the Ai-telier for good, so the list stays short: its session, its working copy and its local agents go. Its branch stays, with its commits. Refused while its copy has changes not committed. Use it once its work is reviewed and reported to the user (or merged), or thrown away.",
               "inputSchema": id_only()}),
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
        json!({"name": "run_python",
               "description": "Run Python code in your working copy, with low rights: it reads files as the user does, but writes only in art/3d (your copy's, path in env ATELIER_ART, and the project's, ATELIER_PROJECT_ART), and stops after 5 minutes. Use it instead of asking for python -c. Only where the user turned it on for the project; otherwise use ask_chief. Returns the exit code and the end of its output.",
               "inputSchema": {"type": "object", "properties": {"code": {"type": "string", "description": "the Python program; print what you need back"}}, "required": ["code"]}}),
        json!({"name": "run_blender",
               "description": "Run a bpy Python script in Blender without a window (blender -b --factory-startup --python), with the same low rights as run_python: it writes only in art/3d (env ATELIER_ART for your copy's, ATELIER_PROJECT_ART for the project's), and stops after 5 minutes. Open and save .blend files there with bpy. Use it instead of asking for blender --python-expr. Returns the exit code and the end of its output.",
               "inputSchema": {"type": "object", "properties": {"code": {"type": "string", "description": "the bpy script; print what you need back"}}, "required": ["code"]}}),
        json!({"name": STEPS_TOOL,
               "description": "Show the user how far you are, on your card: the whole list of your steps, each time one changes.",
               "inputSchema": {"type": "object", "properties": {"steps": {"type": "array", "items": {"type": "object",
                   "properties": {"title": {"type": "string", "description": "in French, 2 to 5 words"}, "status": {"type": "string", "enum": ["pending", "in_progress", "done"]}},
                   "required": ["title", "status"]}}}, "required": ["steps"]}}),
        json!({"name": MOCKUP_TOOL,
               "description": "Show the user a mock-up or any page you made, inside the Ai-telier: never open a browser for it. One .html file with its style and scripts in it; images and scripts beside it in its folder work too, and libraries from cdnjs, jsdelivr or unpkg.",
               "inputSchema": {"type": "object", "properties": {"path": {"type": "string", "description": "the absolute path of the .html file"},
                   "title": {"type": "string", "description": "its name for the user, in French, 1 to 4 words"}}, "required": ["path", "title"]}}),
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
                   "model": {"type": "string", "enum": crate::atelier::CLAUDE_MODELS.iter().map(|(id, _)| *id).filter(|id| !id.is_empty()).collect::<Vec<_>>(),
                             "description": "the Claude model it runs on from its first word, whatever yours is: the one the user asks for, always the latest of its family. Set it here: an agent cannot change its own model. Default: the one new sessions use"},
                   "project": {"type": "string", "description": "default: the project chosen in the Ai-telier"}},
                   "required": ["task"]}}),
        json!({"name": "blender_scene",
               "description": "Blender, on this PC (for the game's 3D models): its scene in short, the objects with their type and place. If Blender is not open, the Ai-telier starts it without a window and shows its scene in its Blender panel, next to your session, where the user watches what you make.",
               "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "blender_object", "description": "One object of the open Blender scene in detail: transform, materials, mesh size, modifiers.",
               "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}}),
        json!({"name": "blender_run",
               "description": "Runs Python (bpy) in the open Blender, as its own console would: to model, change materials, or export a model (e.g. bpy.ops.export_scene.fbx for Roblox Studio). print() what you need back: the printed text is the answer. A script cannot be undone. In the Ai-telier's panel the scene is saved after each script; in Blender's own window, save first (bpy.ops.wm.save_mainfile) when the user has work open.",
               "inputSchema": {"type": "object", "properties": {"code": {"type": "string"}}, "required": ["code"]}}),
        json!({"name": "blender_look", "description": "A picture of the Blender scene as it is now, from one side. To check a model, blender_look_around shows it from four sides at once.",
               "inputSchema": {"type": "object", "properties": {"max_size": {"type": "integer", "description": "largest side in pixels, 800 by default"}}}}),
        json!({"name": "blender_look_around",
               "description": "The model from four sides in one picture: front (top left), right side (top right), from above (bottom left) and three-quarter (bottom right). A part that floats, goes through another or is out of proportion shows on one side and not on another: look after each change that matters, and compare with the reference the user gave. A model is saved (blender_save_model) only once it has been looked at since its last change.",
               "inputSchema": {"type": "object", "properties": {"size": {"type": "integer", "description": "each side's width in pixels, 400 by default"}}}}),
        json!({"name": "blender_save_model",
               "description": "Save the model in the Blender scene to the project's 3D library (art/3d/<name>/ in the project's folder): a .blend, an FBX for Roblox Studio, a picture, and its size. The user finds it in the Ai-telier's « Modèles 3D » page. Save it when a model is done or after each step that matters; saved again under the same name, it is updated. It is refused until you have looked at the model (blender_look_around) since your last change. Start the next model in a new scene (bpy.ops.wm.read_homefile) so they don't mix.",
               "inputSchema": {"type": "object", "properties": {
                   "name": {"type": "string", "description": "short, it names the folder and files, e.g. « epee longue »"},
                   "title": {"type": "string", "description": "what the user reads, in their language, e.g. « Épée longue »; default: the name"},
                   "project": {"type": "string", "description": "default: your task's project, else the one chosen in the Ai-telier"}},
                   "required": ["name"]}}),
        json!({"name": "blender_models", "description": "The 3D models already saved: of a project, or of all of them (all: true), newest first, with their files.",
               "inputSchema": {"type": "object", "properties": {"project": {"type": "string"}, "all": {"type": "boolean"}}}}),
        json!({"name": "blender_open_model", "description": "Open a saved model in the Ai-telier's Blender panel, to change it. It replaces the scene there: save the model being made first (blender_save_model).",
               "inputSchema": {"type": "object", "properties": {"name": {"type": "string", "description": "its name, as blender_models lists it"},
                   "project": {"type": "string"}}, "required": ["name"]}}),
        json!({"name": "list_branches", "description": "A project's branches, the most recent first, with their last commit, and which one is open in its folder.",
               "inputSchema": {"type": "object", "properties": {"project": {"type": "string", "description": "default: the project chosen in the Ai-telier"}}}}),
        json!({"name": "mission_screen", "description": "What a super agent or a Claude sub agent has on its screen right now: to see if it is working, stuck or waiting for an answer.", "inputSchema": id_only()}),
        json!({"name": "tell_mission", "description": "Write a message to a running super agent or Claude sub agent, in its session: an answer, a correction, the next step. While the agent waits on a question to the player, the message is kept and sent once it is answered.",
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
    /// Where Blender's add-on listens.
    pub blender_port: u16,
}

impl Mcp {
    /// Who gets what: a free session is a chief, a Claude task can be one, a super agent
    /// asks and leads its own sub agents, a sub agent reports and starts nobody.
    fn allowed(&self, name: &str) -> bool {
        if BLENDER_TOOLS.contains(&name) || name == STEPS_TOOL || name == MOCKUP_TOOL {
            return true;
        }
        match &self.task {
            None => !MISSION_TOOLS.contains(&name),
            Some(_) => AGENT_TOOLS.contains(&name) || (self.mission && (MISSION_TOOLS.contains(&name) || SUPER_TOOLS.contains(&name))) || (self.chief && CHIEF_TOOLS.contains(&name)) || (self.subagent && name == "tell_chief"),
        }
    }

    /// The session these tools are in: its task, or the free session its program was started for.
    fn session(&self) -> Option<String> {
        self.task.clone().or_else(|| std::env::var(crate::atelier::SESSION_VAR).ok()).filter(|id| !id.is_empty())
    }

    pub fn tools(&self) -> Vec<Value> {
        all_tools()
            .into_iter()
            .filter(|tool| self.allowed(tool["name"].as_str().unwrap_or("")))
            .map(|mut tool| {
                if self.mission {
                    let its_own = match tool["name"].as_str().unwrap_or("") {
                        "start_subagent" => "Start a Claude sub agent of your own: a Claude Code session on one part of your mission, using the user's Claude quota, in its own working copy and branch, while you go on working. It starts from your branch's last commit: commit first. At most 3 work for you at once; give each different files. It reports to you when it is done. Returns its id and branch.",
                        "list_tasks" => "The sub agents you started: id, task, branch, running or paused, commits and uncommitted changes.",
                        "merge_task" => "Merge the branch of a sub agent you started into your own branch, once you have checked its diff. Commit your own work first. Its changes not committed are committed. A conflict changes nothing. Then the sub agent, its copy and its branch are gone.",
                        _ => "",
                    };
                    if !its_own.is_empty() {
                        tool["description"] = json!(its_own);
                    }
                    if tool["name"] == "start_subagent" {
                        let fields = tool["inputSchema"]["properties"].as_object_mut().expect("written above");
                        fields.remove("project");
                        fields.remove("from_branch");
                    }
                }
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
        self.call_for(path, body, Duration::from_secs(60))
    }

    fn call_for(&self, path: &str, body: Option<Value>, wait: Duration) -> Value {
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let text = body.map(|body| body.to_string());
        match request(&url, text.as_deref(), wait) {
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

    /// Starts the local model, then waits for it to be ready, for a while.
    pub fn start_local_model(&self, wait: f64, poll: f64, clock: &dyn Fn() -> f64, sleep: &dyn Fn(f64)) -> Value {
        let mut view = self.call("/api/model/start", Some(json!({})));
        let start = clock();
        loop {
            if view.get("error").is_some() || view["kind"] != "starting" {
                if view.get("error").is_none() && view["ready"] != true {
                    view["note"] = json!("the local model did not start: the user can see why in the Ai-telier's Modèle tab; do this part yourself");
                }
                return view;
            }
            if clock() - start >= wait {
                view["note"] = json!("still loading: call start_local_model again");
                return view;
            }
            sleep(poll);
            view = self.call("/api/model", None);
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

    /// A closed Blender is opened first, without a window, in the Ai-telier's Blender panel.
    fn blender(&self, kind: &str, params: Value, wait: Duration) -> Value {
        if !crate::blender::answers(self.blender_port) && self.call("/api/blender/show", Some(json!({}))).get("error").is_none() {
            let started = std::time::Instant::now();
            while started.elapsed() < BLENDER_START && !crate::blender::answers(self.blender_port) {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        crate::blender::command(self.blender_port, kind, params, wait).unwrap_or_else(|problem| json!({"error": problem}))
    }

    /// The 3D view, saved by Blender in a file of its own, handed over as a picture.
    fn blender_look(&self, args: &Value) -> Value {
        let file = std::env::temp_dir().join(format!("atelier-blender-look-{}.png", crate::system::random_id()));
        let size = args["max_size"].as_u64().unwrap_or(800).clamp(100, 2000);
        let said = self.blender("get_viewport_screenshot", json!({"max_size": size, "filepath": file.to_string_lossy(), "format": "png"}), BLENDER_WAIT);
        let read = std::fs::read(&file);
        let _ = std::fs::remove_file(&file);
        match read {
            Ok(bytes) if said.get("error").is_none() => {
                self.looked(&said);
                json!({"image": crate::blender::base64(&bytes), "said": said})
            }
            Ok(_) => said,
            Err(_) if said.get("error").is_some() => said,
            Err(_) => json!({"error": "Blender gave no picture", "said": said}),
        }
    }

    /// Tells the Ai-telier which state of the scene was seen: a model is saved
    /// only once its last change has been looked at.
    fn looked(&self, said: &Value) {
        if let Some(changes) = said["changes"].as_u64() {
            let _ = self.call("/api/blender/looked", Some(json!({"changes": changes})));
        }
    }

    /// The model from four sides (AROUND), in one picture of two by two, on a
    /// grey ground: the Ai-telier's Blender renders each from around the model.
    fn blender_look_around(&self, args: &Value) -> Value {
        let side = args["size"].as_u64().unwrap_or(400).clamp(160, 700) as u32;
        let mut tiles = Vec::new();
        let mut last = Value::Null;
        for (_, yaw, pitch) in AROUND {
            let file = std::env::temp_dir().join(format!("atelier-blender-around-{}.png", crate::system::random_id()));
            let said = self.blender("atelier_view", json!({"filepath": file.to_string_lossy(), "width": side, "height": side, "yaw": yaw, "pitch": pitch, "zoom": 1}), BLENDER_WAIT);
            let read = std::fs::read(&file);
            let _ = std::fs::remove_file(&file);
            if said.get("error").is_some() && !crate::blender::answers(self.blender_port) {
                return said; // closed: what to do about it
            }
            if said.get("error").is_some() {
                return json!({"error": "only the Ai-telier's Blender panel shows the four sides: in Blender's own window, use blender_look and turn the view with blender_run", "said": said});
            }
            match read.map_err(|e| e.to_string()).and_then(|bytes| crate::blender::rgba(&bytes)) {
                Ok(tile) => tiles.push(tile),
                Err(problem) => return json!({"error": format!("Blender gave no picture: {problem}")}),
            }
            last = said;
        }
        let (width, height) = (side as usize * 2 + 2, side as usize * 2 + 2);
        let mut sheet = vec![0u8; width * height * 4];
        for (at, pixel) in sheet.chunks_mut(4).enumerate() {
            let (x, y) = (at % width, at / width);
            let line = x == side as usize || x == side as usize + 1 || y == side as usize || y == side as usize + 1;
            pixel.copy_from_slice(if line { &[90, 90, 90, 255] } else { &[176, 176, 176, 255] });
        }
        for (at, (w, h, rgba)) in tiles.iter().enumerate() {
            let (left, top) = ((at % 2) * (side as usize + 2), (at / 2) * (side as usize + 2));
            for y in 0..(*h as usize).min(side as usize) {
                for x in 0..(*w as usize).min(side as usize) {
                    let from = &rgba[(y * *w as usize + x) * 4..][..4];
                    let to = &mut sheet[((top + y) * width + left + x) * 4..][..4];
                    let alpha = u32::from(from[3]);
                    for c in 0..3 {
                        to[c] = ((u32::from(from[c]) * alpha + u32::from(to[c]) * (255 - alpha)) / 255) as u8;
                    }
                }
            }
        }
        self.looked(&last);
        let order: Vec<String> = AROUND.iter().zip(["top left", "top right", "bottom left", "bottom right"]).map(|((name, ..), place)| format!("{place}: {name}")).collect();
        json!({"image": crate::blender::base64(&crate::view::png_from_rgba(width, height, &sheet)), "sides": order.join(", "), "changes": last["changes"]})
    }

    pub fn run_tool(&self, name: &str, args: &Value) -> Value {
        if !self.allowed(name) {
            return json!({"error": format!("unknown tool: {name}")});
        }
        let id = args["id"].as_str().unwrap_or("");
        // A super agent leads only the sub agents it started.
        if self.mission && SUPER_TOOLS.contains(&name) {
            let Some(me) = &self.task else { return json!({"error": format!("unknown tool: {name}")}) };
            if name == "start_subagent" {
                return self.call("/api/subagents", Some(json!({"task": args["task"], "parent": me, "model": args["model"]})));
            }
            let state = self.call("/api/state", None);
            let Some(tasks) = state["tasks"].as_array() else { return state };
            let own: Vec<&Value> = tasks.iter().filter(|t| t["parent"] == me.as_str()).collect();
            if name == "list_tasks" {
                return json!(own);
            }
            if !own.iter().any(|t| t["id"] == id) {
                return json!({"error": "not a sub agent you started: list_tasks shows yours"});
            }
        }
        match name {
            STEPS_TOOL => json!({"shown": true}),
            MOCKUP_TOOL => {
                let path = args["path"].as_str().unwrap_or("");
                if crate::page::is_page(std::path::Path::new(path)) {
                    json!({"shown": true, "how": "The user has a card in the discussion that opens it in the window. Write the file again to change it: it reloads by itself."})
                } else {
                    json!({"error": "no such page: give the absolute path of an .html file that exists on this PC"})
                }
            }
            "spawn_agent" => {
                let mut body = json!({"task": args["task"], "title": args["title"]});
                match &self.task {
                    Some(task) => body["parent"] = json!(task), // from this task's branch, for it
                    None => body["project"] = args["project"].clone(),
                }
                self.call("/api/agents", Some(body))
            }
            "start_local_model" => self.start_local_model(MODEL_WAIT, MODEL_POLL, &now, &|seconds| std::thread::sleep(Duration::from_secs_f64(seconds))),
            "start_task" => self.call("/api/tasks", Some(json!({"task": args["task"], "project": args["project"]}))),
            "list_tasks" => {
                let state = self.call("/api/state", None);
                state.get("tasks").cloned().unwrap_or(state)
            }
            "task_diff" => self.call(&format!("/api/task/{id}/diff"), None),
            "close_task" => self.call(&format!("/api/task/{id}/close"), Some(json!({}))),
            "remove_task" => self.call(&format!("/api/task/{id}/remove"), Some(json!({}))),
            "merge_task" => self.call(&format!("/api/task/{id}/merge"), Some(json!({}))),
            "push_branch" => self.call("/api/push", Some(json!({"project": args["project"], "branch": args["branch"]}))),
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
            "run_python" | "run_blender" => match &self.task {
                Some(task) => self.call_for(&format!("/api/mission/{task}/run/{}", name.trim_start_matches("run_")), Some(json!({"code": args["code"]})),
                                            Duration::from_secs(crate::atelier::CONFINED_LIMIT + 30)),
                None => json!({"error": format!("unknown tool: {name}")}),
            },
            "tell_chief" => match &self.task {
                Some(task) => self.call(&format!("/api/mission/{task}/report"), Some(json!({"message": args["message"]}))),
                None => json!({"error": format!("unknown tool: {name}")}),
            },
            "start_mission" => self.call("/api/missions", Some(json!({"mission": args["mission"], "from_branch": args["from_branch"], "project": args["project"], "asked_by": self.session()}))),
            "start_subagent" => self.call("/api/subagents", Some(json!({"task": args["task"], "from_branch": args["from_branch"], "project": args["project"], "asked_by": self.session(), "model": args["model"]}))),
            "blender_scene" => self.blender("get_scene_info", json!({}), BLENDER_WAIT),
            "blender_object" => self.blender("get_object_info", json!({"name": args["name"]}), BLENDER_WAIT),
            "blender_run" => self.blender("execute_code", json!({"code": args["code"]}), BLENDER_RUN_WAIT),
            "blender_look" => self.blender_look(args),
            "blender_look_around" => self.blender_look_around(args),
            "blender_save_model" => self.call("/api/blender/save", Some(json!({"name": args["name"], "title": args["title"], "project": args["project"], "task": self.task}))),
            "blender_models" => {
                let all = args["all"] == true;
                self.call("/api/blender/models", Some(json!({"project": if all { Value::Null } else { args["project"].clone() }, "task": if all { None } else { self.task.clone() }, "all": all})))
            }
            "blender_open_model" => self.call("/api/blender/open", Some(json!({"name": args["name"], "project": args["project"], "task": self.task}))),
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
                let mut output = tool(params["name"].as_str().unwrap_or(""), params.get("arguments").unwrap_or(&empty));
                let mut content = Vec::new();
                if let Some(image) = output.as_object_mut().and_then(|o| o.remove("image")) {
                    content.push(json!({"type": "image", "data": image, "mimeType": "image/png"}));
                }
                content.push(json!({"type": "text", "text": serde_json::to_string_pretty(&output).unwrap_or_default()}));
                json!({"content": content, "isError": output.get("error").is_some()})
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
        blender_port: value_of("--blender-port").and_then(|p| p.parse().ok()).unwrap_or(crate::blender::PORT),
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
        let mcp = Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: 1 };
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
        // Every session can show its steps.
        for (task, subagent) in [(None, false), (Some("t".to_owned()), false), (Some("t".to_owned()), true)] {
            let session = Mcp { port: 1, task, mission: false, chief: false, subagent, blender_port: 1 };
            assert!(session.tools().iter().any(|t| t["name"] == STEPS_TOOL));
            assert_eq!(session.run_tool(STEPS_TOOL, &json!({"steps": []}))["shown"], true);
            assert!(session.tools().iter().any(|t| t["name"] == MOCKUP_TOOL));
            assert!(session.run_tool(MOCKUP_TOOL, &json!({"path": "C:/none/at all.html", "title": "Menu"}))["error"].is_string());
        }
        let unknown = mcp.handle(&json!({"id": 4, "method": "nope"}), &tool).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
    }

    #[test]
    fn a_task_gets_the_local_agents_only() {
        let mcp = Mcp { port: 1, task: Some("t1".to_owned()), mission: false, chief: false, subagent: false, blender_port: 1 };
        let tools = mcp.tools();
        assert_eq!(tools.len(), AGENT_TOOLS.len() + BLENDER_TOOLS.len() + 2, "and its steps and mock-ups to show");
        let spawn = tools.iter().find(|t| t["name"] == "spawn_agent").unwrap();
        assert!(spawn["inputSchema"]["properties"].get("project").is_none(), "the task's project");
        assert!(spawn["description"].as_str().unwrap().contains("merge"));
        assert_eq!(spawn["inputSchema"]["required"], json!(["title", "task"]), "every agent gets a title");
        assert!(mcp.run_tool("start_task", &json!({"task": "x"})).get("error").is_some());
        assert!(mcp.run_tool("list_tasks", &json!({})).get("error").is_some());
    }

    #[test]
    fn the_atelier_down_is_reported() {
        let mcp = Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: 1 };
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

    /// An Atelier whose model answers `kinds` in turn, then the last one for good.
    fn fake_model(kinds: Vec<&'static str>) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        let kinds = std::sync::Mutex::new(kinds);
        let route: std::sync::Arc<crate::http::Route> = std::sync::Arc::new(move |method, parts, _| {
            log.lock().unwrap().push(format!("{method} /{}", parts.join("/")));
            let mut kinds = kinds.lock().unwrap();
            let kind = if kinds.len() > 1 { kinds.remove(0) } else { kinds[0] };
            (200, json!({"kind": kind, "ready": kind == "llama.cpp", "model": "bonsai"}))
        });
        (crate::http::serve(0, route).unwrap().port, asked)
    }

    #[test]
    fn the_local_model_is_started_and_waited_for() {
        let (port, asked) = fake_model(vec!["starting", "starting", "starting", "llama.cpp"]);
        let mcp = Mcp { port, task: Some("t".to_owned()), mission: false, chief: false, subagent: false, blender_port: 1 };
        let time = Cell::new(0.0);
        let (clock, sleep) = (|| time.get(), |seconds: f64| time.set(time.get() + seconds));
        let view = mcp.start_local_model(240.0, 2.0, &clock, &sleep);
        assert_eq!(view["ready"], true, "{view}");
        assert!(view.get("note").is_none(), "{view}");
        assert_eq!(time.get(), 6.0);
        assert_eq!(*asked.lock().unwrap(), ["POST /api/model/start", "GET /api/model", "GET /api/model", "GET /api/model"]);

        // Still loading after the wait: says to call again.
        let (port, _) = fake_model(vec!["starting"]);
        let mcp = Mcp { port, ..mcp };
        time.set(0.0);
        let view = mcp.start_local_model(10.0, 2.0, &clock, &sleep);
        assert!(view["note"].as_str().unwrap().contains("call start_local_model again"), "{view}");
        assert_eq!(time.get(), 10.0);

        // Failed to start: says what to do instead.
        let (port, _) = fake_model(vec!["starting", "stopped"]);
        let mcp = Mcp { port, ..mcp };
        let view = mcp.start_local_model(240.0, 2.0, &clock, &sleep);
        assert!(view["note"].as_str().unwrap().contains("do this part yourself"), "{view}");

        // Every session that has agents has it, through run_tool.
        let (port, _) = fake_model(vec!["llama.cpp"]);
        let mcp = Mcp { port, ..mcp };
        assert_eq!(mcp.run_tool("start_local_model", &json!({}))["ready"], true);
        assert!(mcp.tools().iter().any(|t| t["name"] == "start_local_model"));
    }

    #[test]
    fn wait_agent_polls_until_the_end_and_caps_the_wait() {
        let (port, asked) = fake_atelier(vec!["queued", "running", "running", "stopped"]);
        let mcp = Mcp { port, task: None, mission: false, chief: false, subagent: false, blender_port: 1 };
        let time = Cell::new(0.0);
        let (clock, sleep) = (|| time.get(), |seconds: f64| time.set(time.get() + seconds));
        let view = mcp.wait_agent("a1", Some(&json!(5)), 3.0, &clock, &sleep);
        assert_eq!(view, json!({"id": "a1", "status": "stopped"}), "stopped is an end too");
        assert_eq!(time.get(), 9.0);
        assert!(asked.lock().unwrap().iter().all(|path| path == "/api/agent/a1/status"));

        let (port, _) = fake_atelier(vec![]);
        let mcp = Mcp { port, task: None, mission: false, chief: false, subagent: false, blender_port: 1 };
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

    /// Answers like Blender's add-on, one command per connection, and keeps what it was asked.
    fn fake_blender(asked: std::sync::Arc<std::sync::Mutex<Vec<Value>>>) -> u16 {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut said = Vec::new();
                let mut chunk = [0u8; 4096];
                let command: Value = loop {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    if read == 0 {
                        break Value::Null;
                    }
                    said.extend_from_slice(&chunk[..read]);
                    if let Ok(command) = serde_json::from_slice(&said) {
                        break command;
                    }
                };
                if command.is_null() {
                    continue;
                }
                asked.lock().unwrap().push(command.clone());
                let answer = match command["type"].as_str().unwrap_or("") {
                    "get_scene_info" => json!({"status": "success", "result": {"name": "Scene", "object_count": 1, "objects": [{"name": "Cube"}]}}),
                    "get_object_info" => json!({"status": "success", "result": {"name": command["params"]["name"]}}),
                    "execute_code" => json!({"status": "success", "result": {"executed": true, "result": "made\n"}}),
                    "get_viewport_screenshot" => {
                        std::fs::write(command["params"]["filepath"].as_str().unwrap(), b"\x89PNG fake").unwrap();
                        json!({"status": "success", "result": {"width": 800, "height": 450}})
                    }
                    // The Ai-telier's own view: one colour per side, half see-through.
                    "atelier_view" => {
                        let params = &command["params"];
                        let (w, h) = (params["width"].as_u64().unwrap() as usize, params["height"].as_u64().unwrap() as usize);
                        let pixel = [(params["yaw"].as_f64().unwrap() + 180.0) as u8, params["pitch"].as_f64().unwrap() as u8, 0, 128];
                        let rgba: Vec<u8> = pixel.iter().copied().cycle().take(w * h * 4).collect();
                        std::fs::write(params["filepath"].as_str().unwrap(), crate::view::png_from_rgba(w, h, &rgba)).unwrap();
                        json!({"status": "success", "result": {"width": w, "height": h, "changes": 7}})
                    }
                    _ => json!({"status": "error", "message": "Unknown command type"}),
                };
                let _ = stream.write_all(answer.to_string().as_bytes());
            }
        });
        port
    }

    #[test]
    fn every_session_reaches_blender() {
        for mcp in [Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: 1 },
                    Mcp { port: 1, task: Some("t".into()), mission: true, chief: false, subagent: false, blender_port: 1 },
                    Mcp { port: 1, task: Some("t".into()), mission: false, chief: false, subagent: true, blender_port: 1 },
                    Mcp { port: 1, task: Some("t".into()), mission: false, chief: true, subagent: false, blender_port: 1 }] {
            let names: Vec<String> = mcp.tools().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect();
            for name in BLENDER_TOOLS {
                assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
            }
        }
    }

    #[test]
    fn the_blender_tools_speak_to_its_addon() {
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mcp = Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: fake_blender(asked.clone()) };
        assert_eq!(mcp.run_tool("blender_scene", &json!({}))["objects"][0]["name"], "Cube");
        assert_eq!(mcp.run_tool("blender_object", &json!({"name": "Cube"}))["name"], "Cube");
        assert_eq!(mcp.run_tool("blender_run", &json!({"code": "print('made')"}))["result"], "made\n");
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked[2], json!({"type": "execute_code", "params": {"code": "print('made')"}}));
        assert_eq!(asked[1]["params"]["name"], "Cube");
    }

    #[test]
    fn blenders_view_comes_back_as_a_picture() {
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mcp = Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: fake_blender(asked.clone()) };
        let reply = mcp.handle(&json!({"id": 1, "method": "tools/call", "params": {"name": "blender_look", "arguments": {"max_size": 400}}}),
                               &|name, args| mcp.run_tool(name, args)).unwrap();
        let content = &reply["result"]["content"];
        assert_eq!(content[0]["type"], "image");
        assert_eq!(content[0]["mimeType"], "image/png");
        assert_eq!(content[0]["data"], crate::blender::base64(b"\x89PNG fake"));
        assert_eq!(content[1]["type"], "text", "what Blender said, without the picture in it");
        assert!(!content[1]["text"].as_str().unwrap().contains("iVBOR"));
        assert_eq!(reply["result"]["isError"], false);
        let file = asked.lock().unwrap()[0]["params"]["filepath"].as_str().unwrap().to_owned();
        assert_eq!(asked.lock().unwrap()[0]["params"]["max_size"], 400);
        assert!(!std::path::Path::new(&file).exists(), "the picture's file is not left behind");
    }

    #[test]
    fn the_model_is_seen_from_four_sides_in_one_picture() {
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mcp = Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: fake_blender(asked.clone()) };
        let reply = mcp.handle(&json!({"id": 1, "method": "tools/call", "params": {"name": "blender_look_around", "arguments": {"size": 200}}}),
                               &|name, args| mcp.run_tool(name, args)).unwrap();
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        let content = &reply["result"]["content"];
        assert_eq!(content[0]["type"], "image");
        let said = content[1]["text"].as_str().unwrap();
        assert!(said.contains("top left: front, top right: right side, bottom left: top, bottom right: three-quarter"), "{said}");

        // Four renders, from the four sides, each its own file, none left behind.
        let asked = asked.lock().unwrap().clone();
        let sides: Vec<(f64, f64)> = asked.iter().map(|c| (c["params"]["yaw"].as_f64().unwrap(), c["params"]["pitch"].as_f64().unwrap())).collect();
        assert_eq!(sides, vec![(-90.0, 0.0), (0.0, 0.0), (-90.0, 89.0), (-45.0, 22.0)]);
        assert!(asked.iter().all(|c| c["type"] == "atelier_view" && c["params"]["width"] == 200 && c["params"]["height"] == 200));
        assert!(asked.iter().all(|c| !std::path::Path::new(c["params"]["filepath"].as_str().unwrap()).exists()));

        // One picture of two by two, a line between, each side where it is said to be, on grey.
        let png = decode(content[0]["data"].as_str().unwrap());
        let (w, h, rgba) = crate::blender::rgba(&png).unwrap();
        assert_eq!((w, h), (402, 402));
        let at = |x: usize, y: usize| rgba[(y * 402 + x) * 4..][..4].to_vec();
        let over_grey = |c: u8| ((u32::from(c) * 128 + 176 * 127) / 255) as u8;
        assert_eq!(at(50, 50), vec![over_grey(90), over_grey(0), over_grey(0), 255], "front, top left");
        assert_eq!(at(300, 50), vec![over_grey(180), over_grey(0), over_grey(0), 255], "right side, top right");
        assert_eq!(at(50, 300), vec![over_grey(90), over_grey(89), over_grey(0), 255], "from above, bottom left");
        assert_eq!(at(300, 300), vec![over_grey(135), over_grey(22), over_grey(0), 255], "three-quarter, bottom right");
        assert_eq!(at(200, 50), vec![90, 90, 90, 255], "a line between");
        assert_eq!(at(50, 201), vec![90, 90, 90, 255]);
    }

    fn decode(text: &str) -> Vec<u8> {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut bits = 0u32;
        let mut count = 0;
        let mut out = Vec::new();
        for c in text.bytes().filter(|c| *c != b'=') {
            bits = (bits << 6) | alphabet.iter().position(|a| *a == c).unwrap() as u32;
            count += 6;
            if count >= 8 {
                count -= 8;
                out.push((bits >> count) as u8);
            }
        }
        out
    }

    #[test]
    fn a_closed_blender_is_an_error_that_says_what_to_do() {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mcp = Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: free };
        for (name, args) in [("blender_scene", json!({})), ("blender_run", json!({"code": "x"})), ("blender_look", json!({})), ("blender_look_around", json!({}))] {
            let reply = mcp.handle(&json!({"id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}}), &|n, a| mcp.run_tool(n, a)).unwrap();
            assert_eq!(reply["result"]["isError"], true, "{name}");
            assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("Ouvrir Blender"), "{name}");
        }
    }
}
