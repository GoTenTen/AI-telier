//! The whole Atelier, without its window: real git, real consoles, real HTTP
//! and MCP, with stand-ins for OpenCode, Claude Code and Antigravity CLI.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use atelier::atelier::{Atelier, Options, Problem};
use atelier::config::{self, Paths};
use atelier::http::{Route, request, serve};
use atelier::mcp::Mcp;
use atelier::system::{git, random_id};
use serde_json::{Value, json};

// The fake OpenCode finds its scenario in the environment, which all tests share.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(())).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The finished lines of a log the fakes are still writing: one caught halfway
/// through a line would otherwise fail the test at random.
fn json_lines(path: impl AsRef<Path>) -> Vec<Value> {
    fs::read_to_string(path).unwrap_or_default().split_inclusive('\n')
        .filter(|line| line.ends_with('\n')).map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn example(name: &str) -> PathBuf {
    let test_exe = std::env::current_exe().unwrap(); // target/debug/deps/atelier-xxx.exe
    test_exe.parent().unwrap().parent().unwrap().join("examples").join(format!("{name}.exe"))
}

fn tool_use(tool: &str, output: &str, input: Value) -> Value {
    json!({"type": "tool_use", "part": {"tool": tool, "state": {"input": input, "output": output}}})
}

fn text(words: &str) -> Value {
    json!({"type": "text", "part": {"text": words}})
}

struct World {
    top: PathBuf,
    repo: PathBuf,
    atelier: Arc<Atelier>,
    scenario: PathBuf,
    cli_log: PathBuf,
    port: u16,
    helped: Arc<Mutex<Vec<String>>>,
}

impl World {
    fn new(extra: Value) -> Self {
        let top = std::env::temp_dir().join(format!("atelier-world-{}", random_id()));
        let repo = top.join("repo");
        fs::create_dir_all(&repo).unwrap();
        for args in [vec!["init", "-q", "-b", "main"], vec!["config", "user.name", "T"], vec!["config", "user.email", "t@t"]] {
            git(&args, &repo).unwrap();
        }
        fs::write(repo.join("readme.txt"), "hello").unwrap();
        git(&["add", "-A"], &repo).unwrap();
        git(&["commit", "-q", "-m", "start"], &repo).unwrap();
        let paths = Paths::under(&top.join("home"));
        let fake_cli = example("fake_cli");
        let mut stored = json!({
            "projects": {"Demo": {"path": repo.to_string_lossy(), "test": null}},
            "claude": fake_cli.to_string_lossy(),
            "antigravity": fake_cli.to_string_lossy(),
            "blender": "C:/nowhere/blender.exe",
        });
        for (key, value) in extra.as_object().into_iter().flatten() {
            stored[key] = value.clone();
        }
        config::write(&paths.data.join("config.json"), &stored).unwrap();
        let scenario = top.join("scenario.json");
        let cli_log = top.join("cli.jsonl");
        // SAFETY: the tests that use the environment run one at a time (one_at_a_time).
        unsafe {
            std::env::set_var("FAKE_OPENCODE", &scenario);
            std::env::set_var("FAKE_CLI_LOG", &cli_log);
        }
        let helped = Arc::new(Mutex::new(Vec::new()));
        let asked = helped.clone();
        let options = Options {
            opencode: Some(vec![example("fake_opencode").to_string_lossy().into_owned()]),
            helper: Some(Arc::new(move |question: &str| {
                asked.lock().unwrap().push(question.to_owned());
                Ok("look at line 3".to_owned())
            })),
            rojo_answers: Arc::new(|| false),
            studio_open: Arc::new(|| false),
            exe: PathBuf::from(r"C:\fake\atelier.exe"),
            mission_settings: None,
            sound: Arc::new(|_, _| {}),
            clipboard: Arc::new(atelier::view::Copied::default),
            microphone: Arc::new(|stop, heard| { while !stop.load(std::sync::atomic::Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(5)); } heard.lock().unwrap().extend(vec![100i16; 16000]); Ok(()) }),
            blender_port: std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(),
            titler: Some(std::sync::Arc::new(|asked: &str| if asked.contains("SLOW-TITLE") { std::thread::sleep(Duration::from_millis(400)); Ok("Too late".to_owned()) } else if asked.contains("SHORT-TITLE") { Ok("« Mobilier de rue. »
".to_owned()) } else { Err("no titles in tests".to_owned()) })),
        };
        let atelier = Atelier::new(paths, options);
        atelier.backend.pretend("llama.cpp", "http://127.0.0.1:8080");
        let route: Arc<Route> = {
            let atelier = atelier.clone();
            Arc::new(move |method, parts, body| atelier.route(method, parts, body))
        };
        let port = serve(0, route).unwrap().port;
        atelier.port.store(port, std::sync::atomic::Ordering::SeqCst);
        let world = Self { top, repo, atelier, scenario, cli_log, port, helped };
        world.scenario_is(&[json!([text("made it")])]);
        world
    }

    fn scenario_is(&self, runs: &[Value]) {
        fs::write(&self.scenario, Value::Array(runs.to_vec()).to_string()).unwrap();
        let _ = fs::remove_file(format!("{}.calls", self.scenario.display()));
    }

    fn calls(&self) -> Vec<Value> {
        json_lines(format!("{}.calls", self.scenario.display()))
    }

    fn cli_runs(&self) -> Vec<Value> {
        json_lines(&self.cli_log)
    }

    fn wait_cli_runs(&self, count: usize) -> Vec<Value> {
        wait_until("the program to start", || self.cli_runs().len() >= count);
        self.cli_runs()
    }

    fn call(&self, path: &str, body: Option<Value>) -> (u16, Value) {
        let text = body.map(|b| b.to_string());
        let (status, answer) = request(&format!("http://127.0.0.1:{}{path}", self.port), text.as_deref(), Duration::from_secs(30)).unwrap();
        (status, serde_json::from_str(&answer).unwrap())
    }

    fn spawn(&self, task: &str) -> String {
        let agent = self.atelier.spawn(task, Some("Demo"), None, Some("A title")).unwrap();
        agent.setup.ident.clone()
    }

    fn wait_agent(&self, ident: &str) -> String {
        let mut status = String::new();
        wait_until("the agent to end", || {
            status = self.atelier.agent(ident).unwrap().status();
            // Its commit comes a moment after its status: wait for the saved log too.
            !matches!(status.as_str(), "queued" | "running")
                && self.atelier.paths.data.join("agents").join(format!("{ident}.json")).is_file()
        });
        std::thread::sleep(Duration::from_millis(400));
        status
    }

    fn mcp(&self, task: Option<&str>) -> Mcp {
        Mcp { port: self.port, task: task.map(str::to_owned), mission: false, chief: false, subagent: false, blender_port: 1 }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.atelier.shutdown();
        let _ = fs::remove_dir_all(&self.top);
    }
}

fn wait_until(what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..600 {
        if check() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("never happened: {what}");
}

fn branches(repo: &Path) -> String {
    git(&["branch", "--list", "atelier/*"], repo).unwrap()
}

// --- Agents ------------------------------------------------------------------

#[test]
fn an_agent_works_on_its_own_branch() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.scenario_is(&[json!([tool_use("write", "ok", json!({"filePath": "made.txt"})), {"write": "made.txt", "content": "by the agent"}, text("made it")])]);
    let ident = world.spawn("make a file");
    assert_eq!(world.wait_agent(&ident), "done");
    let view = world.atelier.agent(&ident).unwrap().view();
    assert_eq!((view["title"].as_str(), view["summary"].as_str()), (Some("A title"), Some("made it")));
    let branch = format!("atelier/{ident}");
    assert!(branches(&world.repo).contains(&branch));
    assert!(git(&["show", "--stat", &branch], &world.repo).unwrap().contains("made.txt"));
    assert!(!world.repo.join("made.txt").exists(), "the project's own folder stays untouched");
    assert!(world.atelier.agent_diff(&ident).unwrap().contains("made.txt"));
    let call = &world.calls()[0];
    assert_eq!(call["pwd"].as_str().unwrap(), call["cwd"].as_str().unwrap(), "OpenCode takes its folder from PWD");
    assert_eq!(call["argv"].as_array().unwrap()[0..5], [json!("run"), json!("--model"), json!("local/agent"), json!("--format"), json!("json")]);
}

#[test]
fn discarding_an_agent_leaves_nothing() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let ident = world.spawn("make a file");
    world.wait_agent(&ident);
    let root = world.atelier.agent(&ident).unwrap().setup.root.clone();
    assert!(root.is_dir());
    let (status, _) = world.call(&format!("/api/agent/{ident}/discard"), Some(json!({})));
    assert_eq!(status, 200);
    assert_eq!(branches(&world.repo).trim(), "");
    assert!(!root.exists());
    assert_eq!(world.call(&format!("/api/agent/{ident}"), None), (404, json!({"error": "no such agent"})));
}

#[test]
fn going_round_in_circles_asks_for_help_then_carries_on() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let read = tool_use("read", "text", json!({"filePath": "C:/w/A.luau"}));
    world.scenario_is(&[json!([read, read, read, {"sleep": 30}]), json!([text("fixed it")])]);
    let ident = world.spawn("fix it");
    assert_eq!(world.wait_agent(&ident), "done");
    let agent = world.atelier.agent(&ident).unwrap();
    assert_eq!(agent.view()["helps"], 1);
    let questions = world.helped.lock().unwrap().clone();
    assert!(questions[0].contains("read A.luau 3 times"), "{}", questions[0]);
    assert!(questions[0].contains("fix it"), "the question holds the task");
    let calls = world.calls();
    assert_eq!(calls.len(), 2);
    let second: Vec<&str> = calls[1]["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    assert!(second.windows(2).any(|w| w == ["--session", "ses_fake"]), "the same session goes on: {second:?}");
    assert!(second.last().unwrap().contains("look at line 3"), "the advice is its next message");
}

#[test]
fn the_model_asking_for_help_gets_an_answer() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.scenario_is(&[json!([text("I tried.\nHELP: why nil?")]), json!([text("ok now")])]);
    let ident = world.spawn("fix it");
    assert_eq!(world.wait_agent(&ident), "done");
    assert!(world.helped.lock().unwrap()[0].contains("it asked: why nil?"));
}

#[test]
fn no_help_left_fails() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let ask = json!([text("HELP: again?")]);
    world.scenario_is(&[ask.clone(), ask.clone(), ask.clone(), ask]);
    let ident = world.spawn("fix it");
    assert_eq!(world.wait_agent(&ident), "failed");
    let agent = world.atelier.agent(&ident).unwrap();
    assert_eq!(agent.view()["helps"], 3, "three questions at most");
    assert!(agent.events().last().unwrap().text.contains("no help left"));
}

#[test]
fn opencode_crashing_fails_and_is_logged() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.scenario_is(&[json!(["not json at all", {"type": "error", "error": {"name": "Boom"}}, {"exit": 3}])]);
    let ident = world.spawn("x");
    assert_eq!(world.wait_agent(&ident), "failed");
    let log: Vec<String> = world.atelier.agent(&ident).unwrap().events().iter().map(|e| e.text.clone()).collect();
    assert!(log.iter().any(|l| l == "not json at all"));
    assert!(log.iter().any(|l| l.contains("Boom")));
    assert!(log.last().unwrap().contains("code 3"));
}

#[test]
fn stopping_an_agent_ends_it_at_once() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.scenario_is(&[json!([{"sleep": 60}])]);
    let ident = world.spawn("slow");
    wait_until("it to run", || !world.calls().is_empty());
    let started = std::time::Instant::now();
    assert_eq!(world.call(&format!("/api/agent/{ident}/stop"), Some(json!({}))).0, 200);
    assert_eq!(world.wait_agent(&ident), "stopped");
    assert!(started.elapsed().as_secs() < 20);
}

#[test]
fn agents_take_turns_on_the_card() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.scenario_is(&[json!([{"sleep": 1.5}, text("first")]), json!([text("second")])]);
    let first = world.spawn("one");
    wait_until("the first to run", || !world.calls().is_empty());
    let second = world.spawn("two");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(world.atelier.agent(&second).unwrap().status(), "queued", "one at a time");
    assert_eq!(world.wait_agent(&first), "done");
    assert_eq!(world.wait_agent(&second), "done");
}

#[test]
fn opencode_gets_the_local_model_and_little_else() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"projects": {"Game": {"path": "C:/x", "test": ["bash", "./tools/test.sh"], "serve": ["rojo", "serve"]}, "Notes": {"path": "C:/y", "test": null}}}));
    let env = world.atelier.opencode_env("x1", "Game");
    let config: Value = serde_json::from_str(&fs::read_to_string(&env["OPENCODE_CONFIG"]).unwrap()).unwrap();
    assert_eq!(config["model"], "local/agent");
    assert_eq!(config["provider"]["local"]["options"]["baseURL"], "http://127.0.0.1:8080/v1");
    assert_eq!(config["provider"]["local"]["models"]["agent"]["limit"]["context"], 81920 * 4 / 5, "a margin: OpenCode counts behind llama.cpp");
    assert_eq!(config["permission"]["bash"], json!({"*": "deny", "./tools/test.sh": "allow", "bash ./tools/test.sh": "allow"}));
    assert_eq!((&config["permission"]["webfetch"], &config["permission"]["external_directory"]), (&json!("deny"), &json!("deny")));
    let notes: Vec<&str> = config["instructions"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
    assert!(notes[0].ends_with("agent.md") && notes[1].ends_with("luau.md"));
    assert!(notes.iter().all(|n| Path::new(n).is_file()));
    assert!(!env.keys().any(|k| k.starts_with("CLAUDE")), "a Claude session's markers stay out");
    assert!(env["XDG_DATA_HOME"].starts_with(&*world.atelier.paths.data.to_string_lossy()));
    assert_eq!(env["OPENCODE_DISABLE_AUTOUPDATE"], "1");
    if let Some(bash) = atelier::system::git_bash() {
        // Without these OpenCode uses PowerShell, where `bash ./tools/test.sh` does not exist.
        assert_eq!(env["SHELL"], bash.to_string_lossy());
        assert_eq!(env["OPENCODE_GIT_BASH_PATH"], bash.to_string_lossy());
    }
    let env = world.atelier.opencode_env("x2", "Notes");
    let config: Value = serde_json::from_str(&fs::read_to_string(&env["OPENCODE_CONFIG"]).unwrap()).unwrap();
    assert_eq!(config["permission"]["bash"], json!({"*": "deny"}));
    assert_eq!(config["instructions"].as_array().unwrap().len(), 1, "the Luau notes only for a Roblox project");
}

// --- The model ---------------------------------------------------------------

#[test]
fn the_model_waits_for_the_players_choice() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.atelier.backend.pretend("off", "");
    assert_eq!(world.call("/api/state", None).1["model"]["kind"], "off");
    let (status, refused) = world.call("/api/agents", Some(json!({"task": "x", "project": "Demo"})));
    assert_eq!(status, 400);
    assert!(refused["error"].as_str().unwrap().contains("modèle local est arrêté"));
    assert!(world.atelier.agents().is_empty(), "no agent, no copy");
    assert_eq!(branches(&world.repo).trim(), "");
}

#[test]
fn the_model_does_not_stop_under_a_working_agent() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.scenario_is(&[json!([{"sleep": 1.5}, text("late")])]);
    let ident = world.spawn("slow");
    assert!(world.atelier.stop_model().unwrap_err().to_string().contains("agent local travaille"));
    assert!(world.atelier.backend.ready());
    world.wait_agent(&ident);
    assert_eq!(world.atelier.stop_model().unwrap()["kind"], "off");
}

// --- wait_agent, through the real tool ---------------------------------------

#[test]
fn wait_agent_returns_when_an_agent_fails() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.scenario_is(&[json!(["not json at all", {"exit": 3}])]);
    let ident = world.spawn("doomed");
    let started = std::time::Instant::now();
    let view = world.mcp(None).run_tool("wait_agent", &json!({"id": ident, "minutes": 0.5}));
    assert!(started.elapsed().as_secs() < 20, "as soon as it stops, not after the whole wait");
    assert_eq!(view["status"], "failed");
    assert!(view["last"].to_string().contains("code 3"), "the end of its log says why");
    assert!(view.get("note").is_none());
    let branch = format!("atelier/{ident}");
    assert_eq!(git(&["rev-parse", &branch], &world.repo), git(&["rev-parse", "HEAD"], &world.repo),
               "no commit on its branch: watching for one would never end");
}

#[test]
fn wait_agent_says_when_the_agent_still_works() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.scenario_is(&[json!([{"sleep": 4}, text("late")])]);
    let ident = world.spawn("slow");
    let mcp = world.mcp(None);
    let view = mcp.run_tool("wait_agent", &json!({"id": ident, "minutes": 0.02}));
    assert!(view["note"].as_str().unwrap().contains("call wait_agent again"));
    assert_eq!(mcp.run_tool("wait_agent", &json!({"id": ident, "minutes": 1}))["status"], "done");
    assert_eq!(mcp.run_tool("wait_agent", &json!({"id": "nope"})), json!({"error": "no such agent"}));
}

// --- Tasks -------------------------------------------------------------------

#[test]
fn tasks_run_side_by_side_on_their_own_branches() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let one = world.atelier.start_task("First task\nwith & details | \"quotes\"", Some("Demo"), Vec::new(), None).unwrap();
    let two = world.atelier.start_task("Second task", Some("Demo"), Vec::new(), None).unwrap();
    assert_eq!(one["title"], "First task");
    assert_eq!(one["base_branch"], "main");
    assert_eq!(one["running"], true);
    assert_ne!(one["branch"], two["branch"]);
    let runs = world.wait_cli_runs(2);
    let folders: Vec<&str> = runs.iter().map(|r| r["cwd"].as_str().unwrap()).collect();
    assert_ne!(folders[0], folders[1], "each its own copy");
    assert!(folders.iter().any(|f| f.ends_with("tache-1")) && folders.iter().any(|f| f.ends_with("tache-2")), "{folders:?}");
    let first: Vec<&str> = runs.iter().find(|r| r["cwd"].as_str().unwrap().ends_with("tache-1")).unwrap()["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    assert_eq!(*first.last().unwrap(), "First task\nwith & details | \"quotes\"", "the task arrives whole, whatever is in it");
    assert_eq!(first[first.len() - 2], "--", "after a marker: --add-dir would swallow it");
    let brief = first[first.iter().position(|a| *a == "--append-system-prompt").unwrap() + 1];
    assert!(brief.contains("spawn_agent") && brief.contains("paid quota") && brief.contains("Speak French"));
    assert!(!brief.contains("How you write, to spend few tokens"), "the player reads this one: whole sentences");
    let allowed = first[first.iter().position(|a| *a == "--allowedTools").unwrap() + 1];
    assert_eq!(allowed.split(',').count(), atelier::mcp::AGENT_TOOLS.len() + atelier::mcp::CHIEF_TOOLS.len() - 4 + atelier::mcp::BLENDER_LOOKING.len() + 1, "these tools only: {allowed}");
    assert!(allowed.contains("mcp__atelier__blender_look") && !allowed.contains("blender_run"), "a script in Blender is the player's to allow: {allowed}");
    assert!(!allowed.contains("start_mission") && !allowed.contains("start_subagent"), "the player allows those: {allowed}");
    assert!(allowed.contains("mcp__atelier__wait_agent"));
    let tools_file = first[first.iter().position(|a| *a == "--mcp-config").unwrap() + 1];
    let tools: Value = serde_json::from_str(&fs::read_to_string(tools_file).unwrap()).unwrap();
    assert_eq!(tools["mcpServers"]["atelier"]["command"], r"C:\fake\atelier.exe");
    let args: Vec<&str> = tools["mcpServers"]["atelier"]["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let blender_port = world.atelier.blender_port.to_string();
    assert_eq!(args, ["--mcp", "--port", &world.port.to_string(), "--task", one["id"].as_str().unwrap(), "--blender-port", &blender_port, "--chief"]);
}

#[test]
fn a_task_pauses_resumes_and_keeps_its_time() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let task = world.atelier.start_task("A task", Some("Demo"), Vec::new(), None).unwrap();
    let ident = task["id"].as_str().unwrap();
    world.wait_cli_runs(1);
    let terminal = task["terminal"].as_str().unwrap().to_owned();
    world.atelier.close_terminal(&terminal);
    let paused = world.atelier.task_view(ident).unwrap();
    assert_eq!((&paused["running"], &paused["terminal"]), (&json!(false), &Value::Null));
    let stored: Value = serde_json::from_str(&fs::read_to_string(world.atelier.paths.data.join("tasks.json")).unwrap()).unwrap();
    assert!(stored[0].get("terminal").is_none(), "a running panel is not for the next start");
    let resumed = world.atelier.resume_task(ident).unwrap();
    assert_eq!(resumed["running"], true);
    let runs = world.wait_cli_runs(2);
    let argv = runs[1]["argv"].to_string();
    assert!(argv.contains("--continue"), "{argv}");
    assert_eq!(runs[1]["argv"].as_array().unwrap().last().unwrap(), "--continue", "the task is not sent twice");
    world.atelier.resume_task(ident).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(world.cli_runs().len(), 2, "already open: no second session");
}

#[test]
fn a_task_survives_a_restart() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let task = world.atelier.start_task("A task", Some("Demo"), Vec::new(), None).unwrap();
    let again = Atelier::new(world.atelier.paths.clone(), Options { opencode: Some(vec![]), ..Options::default() });
    let view = again.task_view(task["id"].as_str().unwrap()).unwrap();
    assert_eq!((&view["task"], &view["running"]), (&json!("A task"), &json!(false)));
}

#[test]
fn deleting_a_task_removes_its_copy_branch_agents_and_images() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
    let task = world.atelier.start_task("Look", Some("Demo"), vec![png.clone()], None).unwrap();
    let ident = task["id"].as_str().unwrap().to_owned();
    let runs = world.wait_cli_runs(1);
    let argv = runs[0]["argv"].to_string();
    // No folder from outside: Claude Code would ask the player to trust it each time.
    assert!(!argv.contains("--add-dir"), "{argv}");
    let image = world.atelier.images_folder(&ident).join("image-1.png");
    assert_eq!(fs::read(&image).unwrap(), png);
    let copy = world.repo.parent().unwrap().join("home").join("work").join("tache-1");
    let seen = copy.join(".agents").join("screens").join("image-1.png");
    assert_eq!(fs::read(&seen).unwrap(), png, "a copy inside its folder, where it reads without asking");
    assert!(argv.contains("image-1.png") && argv.contains(".agents"), "the task names that one: {argv}");
    assert!(!git(&["status", "--porcelain"], &copy).unwrap().contains("image"), "the images stay out of git");
    let agent = world.call("/api/agents", Some(json!({"task": "help", "parent": ident, "title": "Helper"}))).1;
    assert_eq!(agent["parent"], ident.as_str());
    world.wait_agent(agent["id"].as_str().unwrap());
    assert!(branches(&world.repo).contains(agent["id"].as_str().unwrap()), "an agent's branch from the task's");
    world.atelier.discard_task(&ident).unwrap();
    assert_eq!(branches(&world.repo).trim(), "");
    assert!(!copy.exists() && !image.exists());
    assert!(world.atelier.agents().is_empty());
    assert_eq!(world.atelier.task_view(&ident), Err(Problem::NotFound));
}

#[test]
fn bad_images_make_no_copy() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    assert!(world.atelier.start_task("Look", Some("Demo"), vec![b"not an image".to_vec()], None).is_err());
    assert_eq!(branches(&world.repo).trim(), "");
}

#[test]
fn task_changes_show_commits_and_new_files() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let task = world.atelier.start_task("A task", Some("Demo"), Vec::new(), None).unwrap();
    let ident = task["id"].as_str().unwrap();
    let copy = world.repo.parent().unwrap().join("home").join("work").join("tache-1");
    fs::write(copy.join("committed.txt"), "one").unwrap();
    git(&["add", "-A"], &copy).unwrap();
    git(&["commit", "-q", "-m", "Add one"], &copy).unwrap();
    fs::write(copy.join("loose.txt"), "two").unwrap();
    let diff = world.call(&format!("/api/task/{ident}/diff"), None).1["diff"].as_str().unwrap().to_owned();
    assert!(diff.contains("Add one") && diff.contains("committed.txt") && diff.contains("loose.txt"), "{diff}");
    world.atelier.refresh_stats();
    let view = world.atelier.task_view(ident).unwrap();
    assert_eq!((view["commits"].as_i64(), view["changes"].as_i64()), (Some(1), Some(1)));
}

/// What a mission's session was first told, once its prompt showed.
fn first_message(world: &World) -> String {
    let typed = PathBuf::from(format!("{}.typed-agy", world.cli_log.display()));
    let mut text = String::new();
    for _ in 0..200 {
        text = fs::read_to_string(&typed).unwrap_or_default();
        if text.contains("Your task") {
            std::thread::sleep(Duration::from_millis(600));
            return fs::read_to_string(&typed).unwrap_or(text);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("it was never told: {text:?}");
}

#[test]
fn antigravity_gets_its_task_and_its_tools_out_of_git() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let task = world.atelier.start_task("Fix & test | this", Some("Demo"), Vec::new(), Some("antigravity")).unwrap();
    assert_eq!(task["account"], "antigravity");
    let runs = world.wait_cli_runs(1);
    let written = first_message(&world);
    assert!(written.contains("Fix & test | this") && written.contains("spawn_agent"));
    assert!(written.contains("/mcp"), "its tools get connected first: {written:?}");
    assert!(written.find("/mcp") < written.find("Your task"));
    assert!(!runs[0]["argv"].to_string().contains("\"-i\""), "not on its command line: its tools would not be there");
    let copy = PathBuf::from(runs[0]["cwd"].as_str().unwrap());
    let settings: Value = serde_json::from_str(&fs::read_to_string(copy.join(".agents").join("mcp_config.json")).unwrap()).unwrap();
    assert_eq!(settings["mcpServers"]["atelier"]["args"][0], "--mcp");
    assert_eq!(git(&["status", "--porcelain"], &copy).unwrap().trim(), "", "nothing to commit by mistake");
    world.atelier.close_terminal(task["terminal"].as_str().unwrap());
    world.atelier.resume_task(task["id"].as_str().unwrap()).unwrap();
    let runs = world.wait_cli_runs(2);
    assert!(runs[1]["argv"].to_string().contains("--continue"));
}

#[test]
fn antigravity_missing_says_so_before_making_a_copy() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": "C:/nowhere/agy.exe"}));
    let refused = world.atelier.start_task("x", Some("Demo"), Vec::new(), Some("antigravity")).unwrap_err();
    assert!(refused.to_string().contains("Antigravity n'est pas installé"));
    assert_eq!(branches(&world.repo).trim(), "");
}

#[test]
fn each_account_logs_in_from_its_own_folder() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let atelier = &world.atelier;
    assert_eq!(atelier.accounts().len(), 2);
    let second = atelier.add_account("Mon second", "claude").unwrap();
    assert!(second.home.as_ref().unwrap().is_dir());
    assert!(atelier.add_account("Mon second", "claude").is_err(), "the same name twice");
    assert!(atelier.add_account("x", "codex").is_err());
    assert!(atelier.add_account("", "claude").is_err());
    let claude = atelier.add_account("Claude bis", "claude").unwrap();
    let terminal = atelier.open_free_session(&claude.id).unwrap();
    let runs = world.wait_cli_runs(1);
    assert_eq!(runs[0]["home"].as_str().map(PathBuf::from), claude.home, "its own login");
    atelier.close_terminal(&terminal.id);
    atelier.open_free_session("claude").unwrap();
    assert_eq!(world.wait_cli_runs(2)[1]["home"], Value::Null, "the usual account: the usual login");
    let task = atelier.start_task("t", Some("Demo"), Vec::new(), Some(&second.id)).unwrap();
    assert_eq!(world.wait_cli_runs(3)[2]["home"].as_str().map(PathBuf::from), second.home);
    assert!(atelier.remove_account(&second.id).is_err(), "its tasks first");
    atelier.discard_task(task["id"].as_str().unwrap()).unwrap();
    let home = second.home.clone().unwrap();
    atelier.remove_account(&second.id).unwrap();
    assert!(!home.exists());
    assert!(atelier.remove_account("claude").is_err(), "the usual account stays");
    let stored = config::load(&atelier.paths);
    assert_eq!(stored["accounts"].as_array().unwrap().len(), 1, "kept for the next start");
}

#[test]
fn a_free_session_opens_with_the_conductors_instructions_and_tools() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"settings": {"claude_model": "sonnet", "claude_effort": "high", "agent_effort": "medium", "project": "", "account": "claude"}}));
    let terminal = world.atelier.open_free_session("claude").unwrap();
    assert_eq!(terminal.view()["model"], "sonnet");
    let runs = world.wait_cli_runs(1);
    assert_eq!(runs[0]["argv"].as_array().unwrap()[..4], json!(["--model", "sonnet", "--effort", "high"]).as_array().unwrap()[..]);
    assert_eq!(runs[0]["argv"][4], "--allowedTools");
    let allowed = runs[0]["argv"][5].as_str().unwrap();
    assert!(allowed.contains("mcp__atelier__answer_request") && !allowed.contains("start_mission"), "{allowed}");
    let folder = PathBuf::from(runs[0]["cwd"].as_str().unwrap());
    let rules = fs::read_to_string(folder.join("CLAUDE.md")).unwrap();
    assert!(rules.contains("chef d'orchestre") && rules.contains("wait_agent") && !rules.contains("Atelier.pyw"));
    let tools: Value = serde_json::from_str(&fs::read_to_string(folder.join(".mcp.json")).unwrap()).unwrap();
    assert_eq!(tools["mcpServers"]["atelier"]["args"][0], "--mcp");
    assert!(tools["mcpServers"]["atelier"]["args"].to_string().contains(&world.port.to_string()));
}

/// The value after a flag in a run's arguments.
fn after(run: &Value, flag: &str) -> Option<String> {
    let argv = run["argv"].as_array()?;
    let at = argv.iter().position(|a| a == flag)?;
    argv.get(at + 1)?.as_str().map(str::to_owned)
}

fn kept(world: &World) -> Vec<Value> {
    world.atelier.state()["free_sessions"].as_array().cloned().unwrap()
}

#[test]
fn a_free_session_is_kept_with_its_name_paused_and_taken_back_with_its_conversation() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let atelier = &world.atelier;
    // Its own login, to see the conversation Claude keeps.
    let account = atelier.add_account("Chef", "claude").unwrap();
    let first = atelier.open_free_session(&account.id).unwrap();
    world.wait_cli_runs(1); // the runs are read in the order they started
    let second = atelier.open_free_session("claude").unwrap();
    let runs = world.wait_cli_runs(2);
    let sessions = kept(&world);
    assert_eq!(sessions.len(), 2);
    assert_eq!((sessions[0]["name"].as_str(), sessions[1]["name"].as_str()), (Some("Session libre 1"), Some("Session libre 2")));
    assert!(sessions.iter().all(|s| s["running"] == true));
    assert_eq!(after(&runs[0], "-n").as_deref(), Some("Session libre 1"), "Claude shows the name too");
    let conversation = after(&runs[0], "--session-id").expect("a conversation of its own, by its id");
    assert_eq!(conversation.len(), 36, "{conversation}");
    assert_eq!(conversation.matches('-').count(), 4);
    assert_eq!(&conversation[14..15], "4", "a version 4 id, as Claude takes");
    assert_ne!(after(&runs[1], "--session-id"), Some(conversation.clone()), "each its own");
    assert_eq!(atelier.state()["terminals"][0]["title"], "Session libre 1");

    // Closing its panel pauses it: kept, with its time.
    atelier.close_terminal(&first.id);
    let sessions = kept(&world);
    assert_eq!((&sessions[0]["running"], &sessions[0]["terminal"]), (&json!(false), &Value::Null));
    assert_eq!(sessions[1]["running"], true, "the other one goes on");

    // Closed before a word: nothing to take back, the same id starts again.
    let id = sessions[0]["id"].as_str().unwrap().to_owned();
    let again = atelier.resume_free_session(&id).unwrap();
    let runs = world.wait_cli_runs(3);
    assert_eq!(after(&runs[2], "--session-id"), Some(conversation.clone()));
    assert!(after(&runs[2], "--resume").is_none());
    assert_eq!(runs[2]["home"].as_str().map(PathBuf::from), account.home, "with its own login");
    assert_eq!(atelier.resume_free_session(&id).unwrap().id, again.id, "running: just shown");

    // Once Claude keeps the conversation, it is taken back.
    let home = account.home.clone().unwrap();
    fs::create_dir_all(home.join("projects").join("C--x-conductor")).unwrap();
    fs::write(home.join("projects").join("C--x-conductor").join(format!("{conversation}.jsonl")), "{}").unwrap();
    atelier.close_terminal(&again.id);
    atelier.resume_free_session(&id).unwrap();
    let runs = world.wait_cli_runs(4);
    assert_eq!(after(&runs[3], "--resume"), Some(conversation.clone()), "{}", runs[3]);
    assert!(after(&runs[3], "--session-id").is_none());

    // Its name, chosen: tidied, never empty, shown on its panel.
    atelier.rename_free_session(&id, "  Mon   chef  ").unwrap();
    assert_eq!(kept(&world)[0]["name"], "Mon chef");
    assert!(atelier.rename_free_session(&id, "   ").is_err());
    assert!(atelier.rename_free_session("nope", "x").is_err());
    let titles: Vec<Value> = atelier.state()["terminals"].as_array().unwrap().iter().map(|t| t["title"].clone()).collect();
    assert!(titles.contains(&json!("Mon chef")), "{titles:?}");

    // Kept for the next start, all paused.
    atelier.shutdown();
    let next = Atelier::new(atelier.paths.clone(), Options { opencode: Some(vec![]), ..Options::default() });
    let sessions = next.state()["free_sessions"].as_array().cloned().unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0]["name"], "Mon chef");
    assert!(sessions.iter().all(|s| s["running"] == false && s["terminal"].is_null()));
    assert!(sessions[0]["worked"].is_i64());

    // Taken off the list: gone, its panel too.
    atelier.remove_free_session(&id).unwrap();
    assert_eq!(kept(&world).len(), 1);
    assert!(atelier.remove_free_session(&id).is_err());
    let _ = second;
    atelier.open_free_session("claude").unwrap();
    assert_eq!(kept(&world).last().unwrap()["name"], "Session libre 1", "the number is free again");
}

#[test]
fn an_antigravity_free_session_has_its_own_folder_and_continues_there() {
    let _guard = one_at_a_time();
    let history = std::env::temp_dir().join(format!("atelier-agy-history-{}.jsonl", random_id()));
    let world = World::new(json!({"antigravity_history": history.to_string_lossy()}));
    let atelier = &world.atelier;
    let first = atelier.open_free_session("antigravity").unwrap();
    atelier.open_free_session("antigravity").unwrap();
    let runs = world.wait_cli_runs(2);
    let folder = PathBuf::from(runs[0]["cwd"].as_str().unwrap());
    assert_ne!(runs[0]["cwd"], runs[1]["cwd"], "Antigravity names its conversations itself: one folder each");
    assert!(folder.join("GEMINI.md").is_file() && folder.join(".agents").join("mcp_config.json").is_file(), "the conductor's rules and tools");
    assert!(!runs[0]["argv"].to_string().contains("--continue"), "a new one");
    let id = kept(&world)[0]["id"].as_str().unwrap().to_owned();
    atelier.close_terminal(&first.id);
    atelier.resume_free_session(&id).unwrap();
    let runs = world.wait_cli_runs(3);
    assert_eq!(runs[2]["cwd"], runs[0]["cwd"]);
    assert!(!runs[2]["argv"].to_string().contains("--continue"), "closed before a word: a new one");

    // Once a message was written there, its conversation goes on.
    let elsewhere = json!({"display": "hi", "workspace": r"C:\somewhere\else"});
    let here = json!({"display": "salut", "workspace": folder.to_string_lossy().to_uppercase()});
    fs::write(&history, format!("{elsewhere}\nnot json\n{here}\n")).unwrap();
    atelier.close_terminal(&atelier.terminals().iter().find(|t| t.spec.folder == folder).unwrap().id.clone());
    atelier.resume_free_session(&id).unwrap();
    let runs = world.wait_cli_runs(4);
    assert_eq!(runs[3]["cwd"], runs[0]["cwd"]);
    assert!(runs[3]["argv"].to_string().contains("--continue"), "{}", runs[3]);
    fs::remove_file(&history).unwrap();
}

#[test]
fn a_shell_and_a_missing_claude() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"claude": "C:/no/such/claude.exe"}));
    assert!(world.atelier.open_free_session("claude").err().unwrap().to_string().contains("not installed"));
    assert!(world.atelier.start_task("x", Some("Demo"), Vec::new(), None).is_err());
    assert_eq!(branches(&world.repo).trim(), "");
    let shell = world.atelier.open_shell().unwrap();
    assert_eq!(shell.view()["kind"], "shell");
    assert_eq!(world.atelier.state()["terminals"].as_array().unwrap().len(), 1);
    world.atelier.close_terminal(&shell.id);
    assert!(world.atelier.terminals().is_empty());
}

// --- Settings and projects ---------------------------------------------------

#[test]
fn settings_are_checked_and_kept() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let atelier = &world.atelier;
    atelier.change_setting("claude_model", "sonnet").unwrap();
    atelier.change_setting("agent_effort", "low").unwrap();
    assert!(atelier.change_setting("claude_model", "gpt").is_err());
    assert!(atelier.change_setting("port", "1").is_err());
    assert!(atelier.change_setting("project", "Nope").is_err());
    assert!(atelier.change_setting("account", "nobody").is_err());
    let stored = config::load(&atelier.paths);
    assert_eq!(stored["settings"]["claude_model"], "sonnet");
    let ident = world.spawn("quick");
    assert_eq!(atelier.agent(&ident).unwrap().view()["limit"], 10, "effort low: 10 minutes");
    world.wait_agent(&ident);
}

#[test]
fn projects_are_any_folder() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let atelier = &world.atelier;
    let plain = world.top.join("plain");
    fs::create_dir_all(&plain).unwrap();
    fs::write(plain.join("file.txt"), "x").unwrap();
    let shown = plain.to_string_lossy().into_owned();
    assert!(matches!(atelier.add_project("Plain", &shown, "", false, false), Err(Problem::NeedsGit(_))), "asks first");
    assert!(!plain.join(".git").exists(), "nothing done before the answer");
    atelier.add_project("Plain", &format!("\"{shown}\""), "bash ./t.sh", true, true).unwrap();
    assert!(plain.join(".git").exists());
    assert!(git(&["log", "--oneline"], &plain).unwrap().contains("Start with the Ai-telier"));
    assert_eq!(atelier.active_project().as_deref(), Some("Plain"), "the new one is the current one");
    let stored = config::load(&atelier.paths);
    assert_eq!(stored["projects"]["Plain"]["test"], "bash ./t.sh");
    assert_eq!(stored["projects"]["Plain"]["serve"], json!(["rojo", "serve"]));
    assert!(atelier.add_project("Plain", &shown, "", false, false).unwrap_err().to_string().contains("already a project"));
    assert!(atelier.add_project("Other", &shown, "", false, false).unwrap_err().to_string().contains("already the project Plain"));
    assert!(atelier.add_project("Bad/Name", &shown, "", false, false).is_err());
    assert!(atelier.add_project("Nowhere", r"C:\no\such\folder", "", false, false).is_err());
    assert!(atelier.add_project("Relative", "some/folder", "", false, false).is_err());
    let inner = plain.join("inner");
    fs::create_dir_all(&inner).unwrap();
    assert!(atelier.add_project("Inner", &inner.to_string_lossy(), "", false, false).is_err(), "inside a repository: the repository");
    atelier.remove_project("Plain").unwrap();
    assert!(plain.join("file.txt").is_file(), "its folder is left as it is");
    assert_eq!(atelier.active_project().as_deref(), Some("Demo"));
    let task = atelier.start_task("t", Some("Demo"), Vec::new(), None).unwrap();
    assert!(atelier.remove_project("Demo").unwrap_err().to_string().contains("tâches"));
    atelier.discard_task(task["id"].as_str().unwrap()).unwrap();
    assert!(atelier.remove_project("Nope").is_err());
}

#[test]
fn the_project_card() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    fs::write(world.repo.join("new.txt"), "x").unwrap();
    let view = world.atelier.project_view("Demo").unwrap();
    assert_eq!((view["branch"].as_str(), view["changes"].as_i64(), view["roblox"].as_bool()), (Some("main"), Some(1), Some(false)));
    assert_eq!(view["rojo"]["running"], false);
    assert!(world.atelier.run_project_tests("Demo").is_err(), "no test command");
}

// --- The tools over HTTP and stdio -------------------------------------------

#[test]
fn bad_requests() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    assert_eq!(world.call("/api/nope", None).0, 404);
    assert_eq!(world.call("/api/agents", Some(json!({"task": "   ", "project": "Demo"}))).0, 400);
    assert_eq!(world.call("/api/agents", Some(json!({"task": "x", "project": "Nope"}))).0, 400);
    assert_eq!(world.call("/api/agents", Some(json!({"task": "x", "parent": "nope"}))).0, 400);
    assert_eq!(world.call("/api/agent/nope/status", None).0, 404);
    assert_eq!(world.call("/api/task/nope/diff", None).0, 404);
}

#[test]
fn a_task_only_sees_its_own_agents() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let task = world.atelier.start_task("t", Some("Demo"), Vec::new(), None).unwrap();
    let ident = task["id"].as_str().unwrap();
    let mine = world.mcp(Some(ident)).run_tool("spawn_agent", &json!({"title": "Mine", "task": "do it", "project": "Other"}));
    assert_eq!(mine["parent"], ident, "its project and its branch, whatever was asked");
    world.wait_agent(mine["id"].as_str().unwrap());
    let other = world.spawn("not for the task");
    world.wait_agent(&other);
    let seen = world.mcp(Some(ident)).run_tool("list_agents", &json!({}));
    assert_eq!(seen.as_array().unwrap().len(), 1);
    assert_eq!(seen[0]["title"], "Mine");
    assert_eq!(world.mcp(None).run_tool("list_agents", &json!({})).as_array().unwrap().len(), 2);
    assert!(world.mcp(None).run_tool("list_tasks", &json!({}))[0]["branch"].is_string());
}

#[test]
fn the_real_program_speaks_mcp_on_its_console_streams() {
    // The program has no console window of its own: its streams must still work,
    // or no conductor would ever get its tools.
    let _guard = one_at_a_time();
    let exe = env!("CARGO_BIN_EXE_Ai-telier");
    let mut child = Command::new(exe).args(["--mcp", "--port", "1", "--task", "t1"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-06-18"}}}}"#).unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#).unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"list_agents","arguments":{{}}}}}}"#).unwrap();
        writeln!(stdin, "not json").unwrap();
    }
    let output = child.wait_with_output().unwrap();
    let replies: Vec<Value> = String::from_utf8_lossy(&output.stdout).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(replies.len(), 4, "one reply per question, none for the notification");
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "atelier");
    assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), atelier::mcp::AGENT_TOOLS.len() + atelier::mcp::BLENDER_TOOLS.len() + 1);
    assert_eq!(replies[2]["result"]["isError"], true, "the Atelier is not running on port 1");
    assert_eq!(replies[3]["error"]["code"], -32603);
}

#[test]
fn asking_claude_uses_the_real_path_with_a_stand_in() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"helper_model": "opus"}));
    let answer = world.atelier.ask_claude("why nil?").unwrap();
    assert_eq!(answer.trim(), "answer to: why nil?", "the question goes on stdin");
    let run = &world.cli_runs()[0];
    assert_eq!(run["argv"], json!(["-p", "--model", "opus"]));
    assert!(run["cwd"].as_str().unwrap().ends_with("help"), "away from any CLAUDE.md");
    let broken = World::new(json!({"claude": "C:/no/such.exe"}));
    assert!(broken.atelier.ask_claude("x").unwrap_err().contains("not installed"));
}

#[test]
fn a_mission_gets_its_rules_and_its_own_branch() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let mission = world.atelier.start_mission("Build the shop & its tests", Some("Demo"), None).unwrap();
    assert_eq!(mission["super"], true);
    assert_eq!(mission["account"], "antigravity");
    let runs = world.wait_cli_runs(1);
    assert!(!runs[0]["argv"].to_string().contains("--dangerously-skip-permissions"), "the prompts stay for what is not allowed");
    let written = first_message(&world);
    assert!(written.contains("Build the shop & its tests"));
    assert!(written.contains("super agent") && written.contains("one single report") && written.contains("ask_chief") && written.contains("tell_chief"));
    assert!(written.contains("AGENTS.md") && written.contains("CLAUDE.md"), "the project's rules, whichever file has them");
    assert!(written.contains("How you write, to spend few tokens"), "it spares its words");
    assert!(branches(&world.repo).contains(mission["branch"].as_str().unwrap()));
}

#[test]
fn a_plain_task_has_no_mission_rules_and_does_not_count() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let task = world.atelier.start_task("A plain task", Some("Demo"), Vec::new(), Some("antigravity")).unwrap();
    assert_eq!(task["super"], false);
    assert_eq!(world.atelier.supers_running(), 0);
    assert!(!first_message(&world).contains("super agent"));
}

#[test]
fn the_limit_of_super_agents_holds_for_starts_and_resumes() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let atelier = &world.atelier;
    assert_eq!(atelier.super_limit(), 2, "2 unless the player says otherwise");
    let first = atelier.start_mission("One", Some("Demo"), None).unwrap();
    atelier.start_mission("Two", Some("Demo"), None).unwrap();
    let before = branches(&world.repo);
    let refused = atelier.start_mission("Three", Some("Demo"), None).unwrap_err();
    assert!(refused.to_string().contains("Déjà 2 super agents"), "{refused}");
    assert_eq!(branches(&world.repo), before, "no copy for a refused mission");

    // A pause frees a place, and taking it back needs one.
    atelier.close_terminal(first["terminal"].as_str().unwrap());
    assert_eq!(atelier.supers_running(), 1);
    let third = atelier.start_mission("Three", Some("Demo"), None).unwrap();
    assert!(atelier.resume_task(first["id"].as_str().unwrap()).is_err(), "full again");

    atelier.change_setting("super_limit", "3").unwrap();
    atelier.resume_task(first["id"].as_str().unwrap()).unwrap();
    assert_eq!(atelier.supers_running(), 3);
    assert!(atelier.start_mission("Four", Some("Demo"), None).is_err(), "3 is the most");
    assert!(atelier.change_setting("super_limit", "4").is_err());
    assert!(atelier.change_setting("super_limit", "1").is_err());
    atelier.close_terminal(third["terminal"].as_str().unwrap());
    atelier.resume_task(third["id"].as_str().unwrap()).unwrap();
}

#[test]
fn antigravity_has_one_account_and_the_rest_refuses_nonsense() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let atelier = &world.atelier;
    assert!(atelier.start_mission("  ", Some("Demo"), None).is_err());
    assert_eq!(branches(&world.repo).trim(), "");
    let refused = atelier.add_account("Second", "antigravity").unwrap_err();
    assert!(refused.to_string().contains("un seul compte Google"), "{refused}");
    assert!(atelier.add_account("Second", "gemini").is_err(), "no such program any more");
    assert_eq!(atelier.accounts().len(), 2);
    assert!(atelier.change_setting("agy_model", "gemini-4-argon-low").is_ok());
    assert!(atelier.change_setting("agy_model", "").is_ok(), "its own default");
    assert!(atelier.change_setting("agy_model", "x\" --dangerously-skip-permissions").is_err(), "a model and nothing else");
}

#[test]
fn a_missing_antigravity_refuses_a_mission_before_any_copy() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": "C:/nowhere/agy.exe"}));
    let refused = world.atelier.start_mission("x", Some("Demo"), None).unwrap_err();
    assert!(refused.to_string().contains("Antigravity n'est pas installé"));
    assert_eq!(branches(&world.repo).trim(), "");
}

#[test]
fn the_processor_is_read_and_reported() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    assert!(world.atelier.state()["processor"].is_null(), "nothing to compare yet");
    world.atelier.read_processor();
    assert!(world.atelier.state()["processor"].is_null(), "one reading says nothing");
    let started = std::time::Instant::now();
    while started.elapsed().as_millis() < 300 {
        std::hint::black_box(started.elapsed());
    }
    world.atelier.read_processor();
    let load = world.atelier.state()["processor"].as_f64().expect("a load after two readings");
    assert!((0.0..=100.0).contains(&load), "{load}");
}

#[test]
fn the_player_allows_a_command_for_good_and_a_running_mission_obeys_at_once() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let atelier = &world.atelier;
    let mission = a_mission(&world);
    let runs = world.wait_cli_runs(1);
    let argv: Vec<&str> = runs[0]["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let file = PathBuf::from(argv[argv.iter().position(|a| *a == "--settings").unwrap() + 1]);
    let guard = |line: &str| {
        let rules: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        atelier::antigravity::hook_answer(&json!({"toolCall": {"args": {"CommandLine": line}}}), &rules)["decision"].as_str().unwrap().to_owned()
    };
    assert_eq!(guard("python tools/check.py --fast"), "deny", "not yet");

    // Never what a mission must not do, nor any code at all.
    for wide in ["", "   ", "bash", "python", "git", "Python.exe", "git push origin main", "git reset --hard", "rm -rf x", "python -c print(1)",
                 "blender -b --python-expr x", "node -e x", "pwsh -Command x", "python tools/a.py; rm x", "python tools/a.py | sh", "python $(x)", "python a.py > out",
                 // A program by its full path is still that program.
                 r"C:\Python\python.exe", r#""C:/Program Files/Python/python.exe""#, r#""C:/Program Files/Python/python.exe" -c x"#,
                 r#""C:/Dev/tools-ext/blender-5.2.3-windows-x64/blender.exe" --background --factory-startup --python tools/kit/lab_export.py"#] {
        assert!(atelier.always_allow("Demo", wide).is_err(), "{wide:?}");
    }
    assert!(atelier.always_allow("Nope", "python tools/check.py").is_err(), "a known project");
    assert!(atelier.always_allowed("Demo").is_empty());

    assert_eq!(atelier.always_allow("Demo", "  python   tools/check.py ").unwrap(), "python tools/check.py", "tidied");
    atelier.always_allow("Demo", "python tools/check.py").unwrap();
    assert_eq!(atelier.always_allowed("Demo"), vec!["python tools/check.py"], "once");
    let rules = atelier.always_allowed("Demo");
    assert!(atelier::atelier::allowed_by(&rules, "python tools/check.py") && atelier::atelier::allowed_by(&rules, " python  tools/check.py --fast"), "the rule, and more words after");
    assert!(!atelier::atelier::allowed_by(&rules, "python tools/check.pyx") && !atelier::atelier::allowed_by(&rules, "python tools"), "not another command");
    assert_eq!(guard("python tools/check.py --fast"), "auto_approve", "the running mission, at once");
    assert_eq!(guard("python tools/check.py 2>&1 | tail -20"), "auto_approve");
    for line in ["python tools/check.py; rm x", "python tools/check.pyx", "python tools/other.py", "python tools/check.py > x"] {
        assert_eq!(guard(line), "deny", "{line}");
    }
    let stored = config::load(&atelier.paths);
    assert_eq!(stored["projects"]["Demo"]["always_allow"], json!(["python tools/check.py"]), "kept for the next start");

    // The next mission starts with it.
    atelier.always_allow("Demo", "cargo build").unwrap();
    atelier.change_setting("super_limit", "3").unwrap();
    atelier.start_mission("Another", Some("Demo"), None).unwrap();
    let runs = world.wait_cli_runs(2);
    let next = runs[1]["argv"].as_array().unwrap();
    let at = next.iter().position(|a| a == "--settings").unwrap();
    let rules = fs::read_to_string(next[at + 1].as_str().unwrap()).unwrap();
    assert!(rules.contains("command(cargo build)") && rules.contains("command(python tools/check.py)"), "{rules}");

    atelier.forget_allowed("Demo", "python tools/check.py").unwrap();
    assert_eq!(guard("python tools/check.py --fast"), "deny", "taken back at once");
    assert_eq!(atelier.always_allowed("Demo"), vec!["cargo build"]);

    // The request it is asked for keeps its project, for the window.
    let asked = atelier.ask_chief(mission["id"].as_str().unwrap(), "make all", "to build").unwrap();
    assert_eq!(asked["project"], "Demo");
    assert_eq!(atelier.recent_requests()[0]["command"], "make all");
}

#[test]
fn a_mission_runs_python_shut_in_art_3d_only_where_the_player_allows_it() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let atelier = &world.atelier;
    let mission = a_mission(&world);
    let ident = mission["id"].as_str().unwrap();
    let copy = PathBuf::from(world.wait_cli_runs(1)[0]["cwd"].as_str().unwrap());
    let refused = atelier.run_confined(ident, "python", "print(1)").unwrap_err().to_string();
    assert!(refused.contains("ask_chief"), "off unless the player says: {refused}");

    atelier.set_confined_code("Demo", true).unwrap();
    assert!(atelier.set_confined_code("Nope", true).is_err());
    assert_eq!(config::load(&atelier.paths)["projects"]["Demo"]["confined_code"], true, "kept");
    assert!(atelier.run_confined(ident, "ruby", "x").is_err());
    assert!(atelier.run_confined(ident, "python", "  ").is_err());
    let task = atelier.start_task("Plain", Some("Demo"), Vec::new(), None).unwrap();
    assert!(atelier.run_confined(task["id"].as_str().unwrap(), "python", "print(1)").is_err(), "a super agent's only");

    if atelier::system::on_path("python").is_none() {
        return; // the rest needs Python on this PC
    }
    let code = r#"
import os, pathlib
pathlib.Path(os.environ['ATELIER_ART'], 'mine.txt').write_text('copy')
pathlib.Path(os.environ['ATELIER_PROJECT_ART'], 'shared.txt').write_text('project')
for place in ['readme.txt', os.path.join(os.environ['ATELIER_ART'], '..', '..', 'escape.txt')]:
    try:
        open(place, 'w').write('no')
        print('WROTE', place)
    except OSError:
        print('refused', place)
print('cwd', os.getcwd())
"#;
    let ran = atelier.run_confined(ident, "python", code).unwrap();
    let output = ran["output"].as_str().unwrap();
    assert_eq!(ran["exit"], 0, "{ran}");
    assert!(!output.contains("WROTE"), "{output}");
    assert_eq!(output.matches("refused").count(), 2, "{output}");
    assert!(output.to_lowercase().contains(&copy.to_string_lossy().to_lowercase()), "in its copy: {output}");
    assert_eq!(fs::read_to_string(copy.join("art").join("3d").join("mine.txt")).unwrap(), "copy");
    assert_eq!(fs::read_to_string(world.repo.join("art").join("3d").join("shared.txt")).unwrap(), "project");
    assert_eq!(fs::read_to_string(copy.join("readme.txt")).unwrap(), "hello", "untouched");

    let failed = atelier.run_confined(ident, "python", "raise SystemExit(3)").unwrap();
    assert_eq!(failed["exit"], 3);
}

#[test]
fn a_test_script_passes_with_or_without_its_dot_slash() {
    let settings = atelier::antigravity::mission_settings(&["bash".to_owned(), "./tools/test.sh".to_owned()], &[]);
    for line in ["bash ./tools/test.sh", "bash tools/test.sh", "./tools/test.sh", "bash tools/test.sh 2>&1 | tail -30"] {
        assert_eq!(atelier::antigravity::hook_answer(&json!({"toolCall": {"args": {"CommandLine": line}}}), &settings)["decision"], "auto_approve", "{line}");
    }
}

fn a_mission(world: &World) -> Value {
    world.atelier.start_mission("Build the shop", Some("Demo"), None).unwrap()
}

fn wait_request(world: &World, ident: &str, wanted: &str) -> Value {
    for _ in 0..200 {
        let view = world.atelier.request_status(ident).unwrap();
        if view["status"] == wanted {
            return view;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the request never became {wanted}");
}

#[test]
fn a_mission_starts_under_its_rules_and_with_its_tool() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let mission = a_mission(&world);
    let runs = world.wait_cli_runs(1);
    let argv: Vec<&str> = runs[0]["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let at = argv.iter().position(|a| *a == "--settings").expect("the rules are given to it");
    let rules: Value = serde_json::from_str(&fs::read_to_string(argv[at + 1]).unwrap()).unwrap();
    assert!(rules["permissions"]["allow"].to_string().contains("mcp(atelier/ask_chief)"));
    assert!(rules["permissions"]["deny"].to_string().contains("command(git push)"));
    assert!(argv.windows(2).any(|pair| pair == ["--mode", "accept-edits"]));
    assert!(!argv.contains(&"--add-dir"), "a folder added there is where its commands would run");
    assert!(!argv.contains(&"--dangerously-skip-permissions"));
    let copy = PathBuf::from(runs[0]["cwd"].as_str().unwrap());
    let tools: Value = serde_json::from_str(&fs::read_to_string(copy.join(".agents").join("mcp_config.json")).unwrap()).unwrap();
    assert!(tools["mcpServers"]["atelier"]["args"].as_array().unwrap().contains(&json!("--mission")));
    let hooks = fs::read_to_string(copy.join(".agents").join("hooks.json")).unwrap();
    let settings: Value = serde_json::from_str(&hooks).unwrap();
    let place = settings["mission-guard"]["PreToolUse"][0]["hooks"][0]["command"].as_str().unwrap().replace("^ ", " ");
    assert!(!place.contains("tache-"), "out of its copy: {place}");
    let guard = fs::read_to_string(&place).unwrap();
    assert!(guard.contains("--mission-hook") && guard.contains(argv[at + 1]), "{guard}");
    assert!(runs[0]["path"].as_str().unwrap().contains(r"Git\bin"), "the project's bash is found");
    assert_eq!(git(&["status", "--porcelain"], &copy).unwrap().trim(), "", "nothing to commit by mistake");

    // A pause and a resume keep them.
    world.atelier.close_terminal(mission["terminal"].as_str().unwrap());
    world.atelier.resume_task(mission["id"].as_str().unwrap()).unwrap();
    assert!(world.wait_cli_runs(2)[1]["argv"].to_string().contains("--settings"));
}

#[test]
fn a_plain_antigravity_task_gets_neither_rules_nor_chief() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let task = world.atelier.start_task("Plain", Some("Demo"), Vec::new(), Some("antigravity")).unwrap();
    let runs = world.wait_cli_runs(1);
    assert!(!runs[0]["argv"].to_string().contains("--settings"));
    let copy = PathBuf::from(runs[0]["cwd"].as_str().unwrap());
    let tools: Value = serde_json::from_str(&fs::read_to_string(copy.join(".agents").join("mcp_config.json")).unwrap()).unwrap();
    assert!(!tools["mcpServers"]["atelier"]["args"].as_array().unwrap().contains(&json!("--mission")));
    assert!(!copy.join(".agents").join("hooks.json").exists());
    assert!(world.atelier.ask_chief(task["id"].as_str().unwrap(), "echo hi", "x").is_err());
}

#[test]
fn the_chosen_model_goes_to_its_sessions() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    world.atelier.open_free_session("antigravity").unwrap();
    assert!(!world.wait_cli_runs(1)[0]["argv"].to_string().contains("--model"), "its own default");
    world.atelier.change_setting("agy_model", "gemini-3.8-flash-high").unwrap();
    world.atelier.open_free_session("antigravity").unwrap();
    a_mission(&world);
    let runs = world.wait_cli_runs(3);
    for run in &runs[1..] {
        assert!(run["argv"].to_string().contains("\"--model\",\"gemini-3.8-flash-high\""), "{run}");
    }
    assert!(!runs[1]["argv"].to_string().contains("--continue"));
}

#[test]
fn its_quota_and_models_come_from_the_program() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    world.atelier.refresh_models();
    let state = world.atelier.state();
    assert_eq!(state["agy_models"].as_array().unwrap().len(), 4);
    assert_eq!(state["agy_models"][0]["effort"], "low");
    assert_eq!(login_of(&world, "antigravity")["connected"], false, "no quota, no sign-in");
    let marker = format!("{}.agy", world.cli_log.display());
    fs::write(&marker, "x").unwrap();
    assert_eq!(login_of(&world, "antigravity")["connected"], true);
    let usage = world.atelier.state()["agy_usage"].clone();
    assert_eq!(usage[0]["group"], "Gemini");
    assert_eq!(usage[0]["used"], 20.0, "what is used, from what remains");
    assert_eq!(usage[1]["used"], 75.0);
    world.atelier.logout("antigravity").unwrap();
    assert!(!PathBuf::from(&marker).exists());
    assert_eq!(world.atelier.logins().iter().find(|(a, _)| a.id == "antigravity").unwrap().1["connected"], false);
    assert_eq!(world.atelier.state()["agy_usage"].as_array().unwrap().len(), 0);
}

#[test]
fn a_task_from_gemini_cli_goes_on_with_antigravity() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let task = world.atelier.start_task("Old", Some("Demo"), Vec::new(), Some("gemini")).unwrap();
    assert_eq!(task["account"], "antigravity");
    first_message(&world);
}

#[test]
fn what_a_chief_can_never_approve() {
    use atelier::atelier::forbidden;
    for command in ["git push origin main", "git  push", "GIT PUSH", "git.exe push", "git -c a=b push", "cd x && git merge main", "git reset --hard", "git clean -fd",
                    "git checkout main", "git switch main", "git config user.name x", "git remote add o u", "git worktree add ../x", "git rebase main",
                    "rm -rf /", "echo ok; rm x", "(rm x)", "$(rm x)", "rmdir x", "del x", "shutdown /s", "format c:", "sudo x", "bash -c \"git push\""] {
        assert!(forbidden(command).is_some(), "{command}");
    }
    for command in ["npm test", "git rm old.txt", "python tools/check.py", "ls -la", "cat format.txt", "mkdir out", "git stash list", "rojo build"] {
        assert!(forbidden(command).is_none(), "{command}");
    }
}

#[test]
fn a_request_goes_to_the_chief_and_a_yes_runs_it_in_the_mission_copy() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let chief = world.atelier.open_free_session("claude").unwrap();
    let typed = PathBuf::from(format!("{}.typed", world.cli_log.display()));
    let mission = a_mission(&world);
    let task = mission["id"].as_str().unwrap();
    let asked = world.atelier.ask_chief(task, "echo hello > asked.txt; echo printed", "the mission needs it").unwrap();
    assert_eq!(asked["status"], "waiting");
    let ident = asked["id"].as_str().unwrap().to_owned();
    assert_eq!(world.atelier.waiting_requests().len(), 1);
    assert_eq!(world.atelier.state()["requests"], 1);

    let mut line = String::new();
    for _ in 0..100 {
        line = fs::read_to_string(&typed).unwrap_or_default();
        if line.contains('\n') { break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(line.contains(&ident) && line.contains("echo hello") && line.contains("answer_request"), "{line:?}");
    assert_eq!(line.lines().count(), 1, "one message, sent once");
    assert!(chief.alive());

    // Asked again: the same request, the chief is not told twice.
    assert_eq!(world.atelier.ask_chief(task, "echo hello > asked.txt; echo printed", "again").unwrap()["id"], ident.as_str());
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(fs::read_to_string(&typed).unwrap().lines().count(), 1);

    let copy = PathBuf::from(world.wait_cli_runs(2).iter().find(|r| r["cwd"].as_str().unwrap().contains("tache")).unwrap()["cwd"].as_str().unwrap());
    assert!(!copy.join("asked.txt").exists(), "nothing before the answer");
    world.atelier.answer_request(&ident, true, "fine").unwrap();
    let done = wait_request(&world, &ident, "done");
    assert_eq!(done["exit"], 0);
    assert!(done["output"].as_str().unwrap().contains("printed"));
    assert!(copy.join("asked.txt").is_file(), "it ran in the mission's copy");
    assert!(!world.repo.join("asked.txt").exists());
    assert!(world.atelier.answer_request(&ident, true, "again").is_err(), "never twice");
    assert_eq!(world.atelier.waiting_requests().len(), 0);
}

#[test]
fn a_no_is_explained_and_runs_nothing() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let mission = a_mission(&world);
    let task = mission["id"].as_str().unwrap();
    let asked = world.atelier.ask_chief(task, "echo x > nope.txt", "because").unwrap();
    let ident = asked["id"].as_str().unwrap();
    let refused = world.atelier.answer_request(ident, false, "out of scope").unwrap();
    assert_eq!(refused["status"], "refused");
    assert_eq!(refused["reason"], "out of scope");
    let runs = world.wait_cli_runs(1);
    assert!(!PathBuf::from(runs[0]["cwd"].as_str().unwrap()).join("nope.txt").exists());
    // Delivered once: the same command later is a new question.
    assert_eq!(world.atelier.ask_chief(task, "echo x > nope.txt", "again").unwrap()["status"], "refused");
    assert_eq!(world.atelier.ask_chief(task, "echo x > nope.txt", "again").unwrap()["status"], "waiting");
}

#[test]
fn a_forbidden_command_never_reaches_the_chief() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let mission = a_mission(&world);
    let refused = world.atelier.ask_chief(mission["id"].as_str().unwrap(), "git push origin main", "please").unwrap();
    assert_eq!(refused["status"], "refused");
    assert!(world.atelier.waiting_requests().is_empty());
    assert!(world.atelier.answer_request("nobody", true, "x").is_err());
    assert!(world.atelier.ask_chief("nobody", "ls", "x").is_err());
}

#[test]
fn a_request_cannot_type_in_the_chiefs_console() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    world.atelier.open_free_session("claude").unwrap();
    let typed = PathBuf::from(format!("{}.typed", world.cli_log.display()));
    let mission = a_mission(&world);
    let task = mission["id"].as_str().unwrap();
    world.atelier.ask_chief(task, "echo a\nsecond line\r\x1b[201~third", "why\nnew line\x1b[201~\x03").unwrap();
    let mut text = String::new();
    for _ in 0..100 {
        text = fs::read_to_string(&typed).unwrap_or_default();
        if text.contains('\n') { break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(400));
    let text = fs::read_to_string(&typed).unwrap_or(text);
    assert_eq!(text.lines().count(), 1, "line breaks and keys are gone: {text:?}");
    assert!(text.contains("second line") && !text.contains('\u{1b}'), "{text:?}");
}

#[test]
fn a_chief_opened_later_still_hears_of_it() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let mission = a_mission(&world);
    assert_eq!(world.atelier.state()["chief"], false);
    let asked = world.atelier.ask_chief(mission["id"].as_str().unwrap(), "ls", "to see").unwrap();
    let typed = PathBuf::from(format!("{}.typed", world.cli_log.display()));
    world.atelier.request_status(asked["id"].as_str().unwrap()).unwrap();
    assert!(!typed.exists(), "nobody to tell, and nothing runs");
    world.atelier.open_free_session("claude").unwrap();
    assert_eq!(world.atelier.state()["chief"], true);
    world.atelier.request_status(asked["id"].as_str().unwrap()).unwrap();
    let mut text = String::new();
    for _ in 0..100 {
        text = fs::read_to_string(&typed).unwrap_or_default();
        if text.contains('\n') { break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(text.contains(asked["id"].as_str().unwrap()), "{text:?}");
}

#[test]
fn the_tools_are_shared_out_by_role() {
    use atelier::mcp::Mcp;
    let names = |mcp: Mcp| mcp.tools().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let chief = names(Mcp { port: 1, task: None, mission: false, chief: false, subagent: false, blender_port: 1 });
    assert!(chief.contains(&"answer_request".to_owned()) && chief.contains(&"list_requests".to_owned()) && !chief.contains(&"ask_chief".to_owned()));
    let mission = names(Mcp { port: 1, task: Some("t".to_owned()), mission: true, chief: false, subagent: false, blender_port: 1 });
    assert!(mission.contains(&"ask_chief".to_owned()) && !mission.contains(&"answer_request".to_owned()));
    let plain = names(Mcp { port: 1, task: Some("t".to_owned()), mission: false, chief: false, subagent: false, blender_port: 1 });
    assert!(!plain.contains(&"ask_chief".to_owned()) && !plain.contains(&"answer_request".to_owned()));
    let mcp = Mcp { port: 1, task: Some("t".to_owned()), mission: true, chief: false, subagent: false, blender_port: 1 };
    assert!(mcp.run_tool("answer_request", &json!({"id": "x", "approve": true}))["error"].as_str().unwrap().contains("unknown"), "a mission never answers itself");
    assert!(mcp.run_tool("start_mission", &json!({"mission": "x"}))["error"].as_str().unwrap().contains("unknown"), "nor starts another");
    let task_as_chief = names(Mcp { port: 1, task: Some("t".to_owned()), mission: false, chief: true, subagent: false, blender_port: 1 });
    for name in atelier::mcp::CHIEF_TOOLS {
        assert!(task_as_chief.iter().any(|n| n == name), "{name}");
    }
    assert!(!task_as_chief.iter().any(|n| n == "ask_chief" || n == "start_task"));
    assert!(task_as_chief.iter().any(|n| n == "start_subagent"), "the chief a player picks can start one too");
    assert!(chief.iter().any(|n| n == "start_subagent"));
    assert!(!plain.iter().any(|n| n == "start_subagent"));
    for name in atelier::mcp::SUPER_TOOLS {
        assert!(mission.iter().any(|n| n == name), "a super agent leads its own sub agents: {name}");
    }
    assert!(!mission.iter().any(|n| ["start_mission", "start_task", "push_branch", "list_requests"].contains(&n.as_str())), "{mission:?}");
    let mcp = Mcp { port: 1, task: Some("t".to_owned()), mission: false, chief: false, subagent: false, blender_port: 1 };
    assert!(mcp.run_tool("ask_chief", &json!({"command": "ls"}))["error"].as_str().unwrap().contains("unknown"));
}

#[test]
fn ask_chief_over_the_real_tools_waits_for_the_answer() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let mission = a_mission(&world);
    let task = mission["id"].as_str().unwrap().to_owned();
    let mcp = atelier::mcp::Mcp { port: world.port, task: Some(task.clone()), mission: true, chief: false, subagent: false, blender_port: 1 };
    let chief = atelier::mcp::Mcp { port: world.port, task: None, mission: false, chief: false, subagent: false, blender_port: 1 };

    // Nobody answers: it comes back, saying so, and asking again goes on with the same request.
    let clock = std::cell::Cell::new(0.0);
    let waited = mcp.ask_chief(&task, &json!({"command": "echo via-http", "why": "test"}), 5.0, 2.0, &|| clock.get(), &|s| clock.set(clock.get() + s));
    assert_eq!(waited["status"], "waiting");
    assert!(waited["note"].as_str().unwrap().contains("call ask_chief again"));
    assert!(chief.run_tool("list_requests", &json!({})).to_string().contains("echo via-http"));

    let answer = chief.run_tool("answer_request", &json!({"id": waited["id"], "approve": true, "reason": "ok"}));
    assert_eq!(answer["status"], "running", "{answer}");
    let clock = std::cell::Cell::new(0.0);
    let done = mcp.ask_chief(&task, &json!({"command": "echo via-http", "why": "test"}), 30.0, 0.1, &|| clock.get(), &|s| {
        clock.set(clock.get() + s);
        std::thread::sleep(Duration::from_secs_f64(s));
    });
    assert_eq!(done["status"], "done", "{done}");
    assert!(done["output"].as_str().unwrap().contains("via-http"));
}

fn wait_for(what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("never happened: {what}");
}

fn login_of(world: &World, ident: &str) -> Value {
    world.atelier.refresh_logins();
    world.atelier.logins().into_iter().find(|(a, _)| a.id == ident).unwrap().1
}



#[test]
fn a_claude_account_signs_in_and_out_with_its_own_commands() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": "C:/nowhere/agy.exe"}));
    let account = world.atelier.add_account("Second Claude", "claude").unwrap();
    assert_eq!(login_of(&world, &account.id)["connected"], false);
    let marker = account.home.as_ref().unwrap().join("signed-in");
    let terminal = world.atelier.open_login(&account.id).unwrap();
    assert_eq!(terminal.spec.kind, "login", "never taken for a chief");
    wait_for("the login", || marker.exists());
    wait_for("the program's end", || !terminal.alive());
    let login = login_of(&world, &account.id);
    assert_eq!(login["connected"], true);
    assert_eq!(login["email"], "someone@example.test");
    assert_eq!(login_of(&world, "claude")["connected"], false, "the main account is another one");
    world.atelier.logout(&account.id).unwrap();
    assert!(!marker.exists());
    assert_eq!(login_of(&world, &account.id)["connected"], false);
}

#[test]
fn signing_out_waits_for_the_accounts_sessions() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": "C:/nowhere/agy.exe"}));
    let account = world.atelier.add_account("Second Claude", "claude").unwrap();
    let other = world.atelier.add_account("Autre Claude", "claude").unwrap();
    fs::write(account.home.as_ref().unwrap().join("signed-in"), "x").unwrap();
    fs::write(other.home.as_ref().unwrap().join("signed-in"), "x").unwrap();
    let session = world.atelier.open_free_session(&account.id).unwrap();
    let refused = world.atelier.logout(&account.id).unwrap_err();
    assert!(refused.to_string().contains("Ferme d'abord"), "{refused}");
    assert!(account.home.as_ref().unwrap().join("signed-in").exists());
    world.atelier.logout(&other.id).unwrap(); // another account's session does not count
    world.atelier.close_terminal(&session.id);
    world.atelier.logout(&account.id).unwrap();
    assert!(world.atelier.logout("nobody").is_err() && world.atelier.open_login("nobody").is_err());
}

#[test]
fn a_login_says_so_when_the_program_is_missing() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": "C:/nowhere/agy.exe"}));
    let refused = world.atelier.open_login("antigravity").err().unwrap();
    assert!(refused.to_string().contains("Antigravity n'est pas installé"));
    assert!(world.atelier.terminals().is_empty());
}

#[test]
fn signing_in_keeps_the_login_window_from_being_a_chief() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let login = world.atelier.open_login("antigravity").unwrap();
    assert_eq!(login.spec.argv.len(), 1, "its first screen asks");
    assert_eq!(world.atelier.state()["chief"], false);
    let run = world.wait_cli_runs(1);
    assert!(run[0]["cwd"].as_str().unwrap().ends_with("login"), "no project and no tools there");
    world.atelier.close_terminal(&login.id);
}

fn branch_with_file(world: &World, branch: &str, file: &str) {
    git(&["branch", branch], &world.repo).unwrap();
    git(&["switch", "-q", branch], &world.repo).unwrap();
    fs::write(world.repo.join(file), "x").unwrap();
    git(&["add", "-A"], &world.repo).unwrap();
    git(&["commit", "-q", "-m", &format!("Add {file}")], &world.repo).unwrap();
    git(&["switch", "-q", "-"], &world.repo).unwrap();
}

#[test]
fn a_mission_starts_from_the_branch_it_is_given() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    branch_with_file(&world, "army", "army.txt");
    let open_before = git(&["branch", "--show-current"], &world.repo).unwrap();

    let view = world.atelier.project_branches(Some("Demo")).unwrap();
    assert_eq!(view["branches"].as_array().unwrap().len(), 2);
    assert_eq!(view["open"], open_before.trim());
    assert!(view["branches"].to_string().contains("Add army.txt"), "with its last commit: {view}");
    assert!(world.atelier.project_branches(Some("Nope")).is_err());

    let refused = world.atelier.start_mission("x", Some("Demo"), Some("nope")).unwrap_err();
    assert!(refused.to_string().contains("pas de branche nope"), "{refused}");
    assert_eq!(world.atelier.state()["tasks"].as_array().unwrap().len(), 0, "no copy for that");

    let mission = world.atelier.start_mission("From the army", Some("Demo"), Some("army")).unwrap();
    assert_eq!(mission["base_branch"], "army");
    let copy = PathBuf::from(world.wait_cli_runs(1)[0]["cwd"].as_str().unwrap());
    assert!(copy.join("army.txt").is_file(), "it sees that branch");
    assert_eq!(git(&["branch", "--show-current"], &copy).unwrap().trim(), mission["branch"].as_str().unwrap(), "and works on its own");
    assert_eq!(git(&["branch", "--show-current"], &world.repo).unwrap(), open_before, "the project's folder does not move");
    assert!(!world.repo.join("army.txt").exists());
    assert_eq!(world.atelier.task_diff(mission["id"].as_str().unwrap()).unwrap().trim().lines().filter(|l| l.contains("army.txt")).count(), 0, "its diff starts from there");

    world.atelier.start_mission("From what is open", Some("Demo"), None).unwrap();
    let copy = PathBuf::from(world.wait_cli_runs(2)[1]["cwd"].as_str().unwrap());
    assert!(!copy.join("army.txt").exists(), "by default, what is open in the folder");
}

#[test]
fn a_mission_reports_to_its_chief_and_a_chief_to_its_mission() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let mission = a_mission(&world);
    let task = mission["id"].as_str().unwrap();
    first_message(&world);

    // No chief yet: kept for later, not lost.
    let waiting = world.atelier.report_to_chief(task, "All\ndone \x1b[201~now").unwrap();
    assert_eq!(waiting["told"], false);
    let typed = PathBuf::from(format!("{}.typed", world.cli_log.display()));
    assert!(!typed.exists());
    world.atelier.open_free_session("claude").unwrap();
    let told = world.atelier.report_to_chief(task, "A second one").unwrap();
    assert_eq!(told["told"], true);
    let mut text = String::new();
    for _ in 0..100 {
        text = fs::read_to_string(&typed).unwrap_or_default();
        if text.lines().count() >= 2 { break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(text.contains("All done") && text.contains("A second one") && text.contains(mission["branch"].as_str().unwrap()), "{text:?}");
    assert_eq!(text.lines().count(), 2, "one line each, and no key from the message: {text:?}");
    assert!(!text.contains('\u{1b}'));
    assert!(world.atelier.report_to_chief(task, "  ").is_err());

    let screen = world.atelier.mission_screen(task).unwrap();
    assert!(screen["screen"].as_str().unwrap().contains("a"), "{screen}");
    world.atelier.tell_mission(task, "Do the next step").unwrap();
    let agy = PathBuf::from(format!("{}.typed-agy", world.cli_log.display()));
    let mut told = String::new();
    for _ in 0..100 {
        told = fs::read_to_string(&agy).unwrap_or_default();
        if told.contains("Do the next step") { break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(told.contains("de la part de ton chef") && told.contains("Do the next step"), "{told:?}");

    world.atelier.close_terminal(mission["terminal"].as_str().unwrap());
    assert!(world.atelier.tell_mission(task, "x").is_err(), "paused: nobody to tell");
    assert!(world.atelier.mission_screen(task).is_err());
    let plain = world.atelier.start_task("Plain", Some("Demo"), Vec::new(), Some("antigravity")).unwrap();
    assert!(world.atelier.report_to_chief(plain["id"].as_str().unwrap(), "x").is_err());
}

/// An agent that stops has its last words sent to its chief, once, without its panel being opened.
#[test]
fn an_agent_that_stops_has_its_result_sent_to_its_chief() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let chief = world.atelier.open_free_session("claude").unwrap();
    world.wait_cli_runs(1);
    let folder_of = |task: &Value| {
        let kept: Value = serde_json::from_str(&fs::read_to_string(world.atelier.paths.data.join("tasks.json")).unwrap()).unwrap();
        let entry = kept.as_array().unwrap().iter().find(|t| t["id"] == task["id"]).unwrap().clone();
        let slug = atelier::chat::folder_slug(Path::new(entry["folder"].as_str().unwrap()));
        world.atelier.paths.claude_home.join("projects").join(slug)
    };
    let typed = PathBuf::from(format!("{}.typed", world.cli_log.display()));
    let heard = || fs::read_to_string(&typed).unwrap_or_default();
    // What the monitor does every two seconds.
    let turn = || { world.atelier.pass_on_results(); world.atelier.deliver_waiting_reports(); };
    let quiet = || std::thread::sleep(Duration::from_millis(3400));
    let user = |text: &str| format!("{}\n", json!({"type": "user", "message": {"content": text}}));
    let said = |text: &str| format!("{}\n", json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}));
    let used = |id: &str, name: &str| format!("{}\n{}\n", json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": id, "name": name, "input": {}}]}}),
                                              json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]}}));
    let add = |file: &Path, text: String| { use std::io::Write; fs::OpenOptions::new().create(true).append(true).open(file).unwrap().write_all(text.as_bytes()).unwrap(); };

    // The folder's earlier conversation belongs to a task removed since.
    let task = world.atelier.start_subagent("Write the shop", Some("Demo"), None).unwrap();
    let place = folder_of(&task);
    fs::create_dir_all(&place).unwrap();
    let stale = place.join("stale.jsonl");
    add(&stale, user("Another task") + &said("OLD-RESULT"));
    fs::File::options().write(true).open(&stale).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
    world.wait_cli_runs(2);
    quiet();
    turn();
    let file = place.join("mine.jsonl");
    add(&file, user("Write the shop") + &used("t1", "Edit"));
    turn();
    add(&file, said("Shop done.\n214 tests pass."));
    turn();
    turn();
    wait_until("the result", || heard().contains("214 tests pass"));
    std::thread::sleep(Duration::from_millis(500));
    let text = heard();
    assert!(text.contains("Résultat du sub agent") && text.contains("Shop done. 214") && text.contains(task["branch"].as_str().unwrap()), "{text:?}");
    assert_eq!(text.matches("214 tests pass").count(), 1, "once: {text:?}");
    assert!(!text.contains("OLD-RESULT"), "{text:?}");

    // The player's own talk with it stays between them; a word from the chief is answered to the chief.
    add(&file, user("What is a shop?") + &said("PLAYER-ANSWER"));
    turn();
    add(&file, user("[Ai-telier, de la part de ton chef] Add a price") + &said("Price added."));
    turn();
    wait_until("the second result", || heard().contains("Price added."));
    assert!(!heard().contains("PLAYER-ANSWER"));
    // It told its chief itself, then said so: nothing more to send. Work done after that is news.
    add(&file, user("[Ai-telier, de la part de ton chef] Next") + &used("t2", "mcp__atelier__tell_chief") + &said("TOLD-ALREADY"));
    turn();
    add(&file, user("[Ai-telier, de la part de ton chef] Again") + &used("t3", "mcp__atelier__tell_chief") + &used("t4", "Edit") + &said("Fixed after."));
    turn();
    wait_until("the work after", || heard().contains("Fixed after."));
    assert!(!heard().contains("TOLD-ALREADY"));

    // The chief stopped on a question: the Enter after a message would answer it. Kept until then.
    world.atelier.send_text(&chief, "show-menu");
    wait_until("the question", || chief.screen_text().contains("Do you want to proceed?"));
    add(&file, user("[Ai-telier, de la part de ton chef] More") + &said("HELD-BACK"));
    turn();
    std::thread::sleep(Duration::from_millis(600));
    assert!(!heard().contains("HELD-BACK"));
    world.atelier.send_text(&chief, "answered");
    wait_until("the question gone", || !chief.screen_text().contains("Do you want to proceed?"));
    turn();
    wait_until("what was held", || heard().contains("HELD-BACK"));

    // Kept across openings: nothing said twice.
    let kept: Value = serde_json::from_str(&fs::read_to_string(world.atelier.paths.data.join("tasks.json")).unwrap()).unwrap();
    assert_eq!(kept[0]["heard"]["file"], "mine.jsonl");
    // A plain task has no chief to tell.
    let plain = world.atelier.start_task("Plain", Some("Demo"), Vec::new(), Some("claude")).unwrap();
    let place = folder_of(&plain);
    fs::create_dir_all(&place).unwrap();
    quiet();
    add(&place.join("plain.jsonl"), user("Plain") + &said("PLAIN-RESULT"));
    turn();
    std::thread::sleep(Duration::from_millis(600));
    assert!(!heard().contains("PLAIN-RESULT"));
}

/// What was typed in the Claude sessions of a world, so far.
fn typed_in(world: &World) -> String {
    fs::read_to_string(format!("{}.typed", world.cli_log.display())).unwrap_or_default()
}

const QUESTION: &str = "Do you want to proceed?";

/// A request made while the chief is stopped on a question waits, then reaches it
/// once through the monitor alone: the asker may have stopped polling.
#[test]
fn a_request_waits_for_the_chiefs_question() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let atelier = &world.atelier;
    let chief = atelier.open_free_session("claude").unwrap();
    world.wait_cli_runs(1);
    let mission = atelier.start_mission("Build the hub", Some("Demo"), None).unwrap();
    world.wait_cli_runs(2);

    atelier.send_text(&chief, "show-menu");
    wait_until("the question", || chief.screen_text().contains(QUESTION));
    let asked = atelier.ask_chief(mission["id"].as_str().unwrap(), "echo held-request", "to see").unwrap();
    atelier.deliver_waiting_reports();
    std::thread::sleep(Duration::from_millis(600));
    assert!(!typed_in(&world).contains("held-request"));
    assert!(chief.screen_text().contains(QUESTION), "nothing answered it");
    let waiting = atelier.waiting_requests();
    assert!(waiting.len() == 1 && waiting[0]["id"] == asked["id"] && waiting[0]["told"] != true, "{waiting:?}");

    atelier.send_text(&chief, "answered");
    wait_until("the question gone", || !chief.screen_text().contains(QUESTION));
    atelier.deliver_waiting_reports();
    wait_until("the request", || typed_in(&world).contains("held-request"));
    atelier.deliver_waiting_reports();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(typed_in(&world).matches("held-request").count(), 1);
    assert_eq!(atelier.waiting_requests()[0]["told"], true);
}

/// A chief's message to an agent stopped on a question is kept, then sent once.
#[test]
fn a_message_waits_for_the_agents_question() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let atelier = &world.atelier;
    let agent = atelier.start_subagent("Write the shop", Some("Demo"), None).unwrap();
    let ident = agent["id"].as_str().unwrap();
    let terminal = atelier.terminals().into_iter().find(|t| agent["terminal"] == t.id.as_str()).unwrap();
    world.wait_cli_runs(1);

    atelier.send_text(&terminal, "show-menu");
    wait_until("the question", || terminal.screen_text().contains(QUESTION));
    let told = atelier.tell_mission(ident, "KEPT-MESSAGE").unwrap();
    assert!(told["ok"] == true && told["told"] == false && told["note"].as_str().unwrap().contains("do not send it again"), "{told}");
    atelier.deliver_waiting_reports();
    std::thread::sleep(Duration::from_millis(600));
    assert!(!typed_in(&world).contains("KEPT-MESSAGE"));
    assert!(terminal.screen_text().contains(QUESTION), "nothing answered it");

    atelier.send_text(&terminal, "answered");
    wait_until("the question gone", || !terminal.screen_text().contains(QUESTION));
    atelier.deliver_waiting_reports();
    wait_until("the message", || typed_in(&world).contains("KEPT-MESSAGE"));
    atelier.deliver_waiting_reports();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(typed_in(&world).matches("KEPT-MESSAGE").count(), 1);
    assert_eq!(atelier.tell_mission(ident, "Now").unwrap()["told"], true);
}

/// Kept messages arrive one a pass, in order, and a later one goes behind them.
#[test]
fn kept_messages_arrive_in_order() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let atelier = &world.atelier;
    let agent = atelier.start_subagent("Write the shop", Some("Demo"), None).unwrap();
    let ident = agent["id"].as_str().unwrap();
    let terminal = atelier.terminals().into_iter().find(|t| agent["terminal"] == t.id.as_str()).unwrap();
    world.wait_cli_runs(1);

    atelier.send_text(&terminal, "show-menu");
    wait_until("the question", || terminal.screen_text().contains(QUESTION));
    assert_eq!(atelier.tell_mission(ident, "ORDER-ONE").unwrap()["told"], false);
    assert_eq!(atelier.tell_mission(ident, "ORDER-TWO").unwrap()["told"], false);
    atelier.send_text(&terminal, "answered");
    wait_until("the question gone", || !terminal.screen_text().contains(QUESTION));
    // The question is gone, but two are still to be said before this one.
    assert_eq!(atelier.tell_mission(ident, "ORDER-THREE").unwrap()["told"], false);
    for (word, next) in [("ORDER-ONE", "ORDER-TWO"), ("ORDER-TWO", "ORDER-THREE")] {
        atelier.deliver_waiting_reports();
        wait_until(word, || typed_in(&world).contains(word));
        std::thread::sleep(Duration::from_millis(600));
        assert!(!typed_in(&world).contains(next), "one a pass: {}", typed_in(&world));
    }
    atelier.deliver_waiting_reports();
    wait_until("the last", || typed_in(&world).contains("ORDER-THREE"));
    let typed = typed_in(&world);
    let at = |word: &str| typed.find(word).unwrap();
    assert!(at("ORDER-ONE") < at("ORDER-TWO") && at("ORDER-TWO") < at("ORDER-THREE"), "{typed:?}");
}

/// The chief leads super agents, a super agent its own sub agents, a sub agent nobody.
#[test]
fn a_super_agent_leads_its_own_sub_agents() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let atelier = &world.atelier;
    atelier.change_setting("super_account", "claude").unwrap();
    let chief = atelier.open_free_session("claude").unwrap();
    world.wait_cli_runs(1);
    let mission = atelier.start_mission("Build the hub", Some("Demo"), None).unwrap();
    let other = atelier.start_subagent("Not its own", Some("Demo"), None).unwrap();
    let runs = world.wait_cli_runs(3);
    let argv = runs.iter().find(|r| r["argv"].to_string().contains("Build the hub")).unwrap()["argv"].as_array().unwrap().clone();
    let allowed = argv[argv.iter().position(|a| a == "--allowedTools").unwrap() + 1].as_str().unwrap();
    assert!(allowed.contains("mcp__atelier__merge_task") && !allowed.contains("start_subagent"), "the player allows each start: {allowed}");
    let folder = |id: &str| {
        let kept: Value = serde_json::from_str(&fs::read_to_string(atelier.paths.data.join("tasks.json")).unwrap()).unwrap();
        PathBuf::from(kept.as_array().unwrap().iter().find(|t| t["id"] == id).unwrap()["folder"].as_str().unwrap())
    };
    let terminal = |task: &Value| atelier.terminals().into_iter().find(|t| task["terminal"] == t.id.as_str()).unwrap();
    let (super_id, its_terminal) = (mission["id"].as_str().unwrap(), terminal(&mission));

    // From its own branch, with what it committed there.
    let its_copy = folder(super_id);
    fs::write(its_copy.join("hub.txt"), "hub").unwrap();
    git(&["add", "-A"], &its_copy).unwrap();
    git(&["commit", "-q", "-m", "hub"], &its_copy).unwrap();
    let lead = atelier::mcp::Mcp { port: world.port, task: Some(super_id.to_owned()), mission: true, chief: false, subagent: false, blender_port: 1 };
    let sub = lead.run_tool("start_subagent", &json!({"task": "Make the doors"}));
    assert_eq!((&sub["parent"], &sub["subagent"], &sub["base_branch"], &sub["project"]), (&mission["id"], &json!(true), &mission["branch"], &json!("Demo")), "{sub}");
    let sub_id = sub["id"].as_str().unwrap().to_owned();
    assert!(folder(&sub_id).join("hub.txt").is_file());
    world.wait_cli_runs(4);

    // It leads those, and no other task.
    let own = lead.run_tool("list_tasks", &json!({}));
    assert_eq!(own.as_array().unwrap().iter().map(|t| &t["id"]).collect::<Vec<_>>(), [&sub["id"]]);
    for name in ["task_diff", "mission_screen", "tell_mission", "close_task", "merge_task", "remove_task"] {
        for id in [&other["id"], &mission["id"]] {
            assert!(lead.run_tool(name, &json!({"id": id, "message": "x"}))["error"].as_str().unwrap().contains("not a sub agent you started"), "{name}");
        }
    }
    assert_eq!(lead.run_tool("tell_mission", &json!({"id": sub_id, "message": "Use wood"}))["ok"], true);
    // A sub agent starts nobody, whatever it says it is.
    assert!(atelier.start_subagent_of(&sub_id, "x").is_err());
    assert!(atelier.start_subagent_of("nobody", "x").is_err());

    // What it says goes to the super agent, not to the chief; the chief's own still reaches the chief.
    let mcp = |id: &str| atelier::mcp::Mcp { port: world.port, task: Some(id.to_owned()), mission: false, chief: false, subagent: true, blender_port: 1 };
    assert_eq!(mcp(&sub_id).run_tool("tell_chief", &json!({"message": "DOORS-DONE"}))["told"], true);
    assert_eq!(mcp(other["id"].as_str().unwrap()).run_tool("tell_chief", &json!({"message": "OTHER-DONE"}))["told"], true);
    wait_until("both reports", || its_terminal.screen_text().contains("DOORS-DONE") && chief.screen_text().contains("OTHER-DONE"));
    assert!(!chief.screen_text().contains("DOORS-DONE") && !its_terminal.screen_text().contains("OTHER-DONE"));

    // Its work goes into the super agent's branch; the project's own does not move.
    fs::write(folder(&sub_id).join("doors.txt"), "doors").unwrap();
    let merged = lead.run_tool("merge_task", &json!({"id": sub_id}));
    assert_eq!(merged["merged"], true, "{merged}");
    assert!(its_copy.join("doors.txt").is_file() && !world.repo.join("doors.txt").exists());
    assert_eq!(lead.run_tool("list_tasks", &json!({})), json!([]));

    // Three at once, no more. The super agent gone, what they say goes to the chief.
    let more: Vec<Value> = (0..3).map(|n| lead.run_tool("start_subagent", &json!({"task": format!("Part {n}")}))).collect();
    assert!(more.iter().all(|t| t["parent"] == super_id), "{more:?}");
    assert!(lead.run_tool("start_subagent", &json!({"task": "One more"}))["error"].as_str().unwrap().contains("already work for you"));
    atelier.refresh_stats();
    let view = atelier.task_view(super_id).unwrap();
    assert_eq!((view["added"].as_u64(), view["removed"].as_u64()), (Some(2), Some(0)), "{view}");
    atelier.close_terminal(&its_terminal.id);
    assert_eq!(mcp(more[0]["id"].as_str().unwrap()).run_tool("tell_chief", &json!({"message": "PART-DONE"}))["told"], true);
    wait_until("the chief has it", || chief.screen_text().contains("PART-DONE"));
}

/// The result of a super agent's sub agent goes to it by itself, and its own waits
/// until its sub agents are done.
#[test]
fn a_super_agent_ends_after_its_sub_agents() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let atelier = &world.atelier;
    atelier.change_setting("super_account", "claude").unwrap();
    let chief = atelier.open_free_session("claude").unwrap();
    let mission = atelier.start_mission("Build the hub", Some("Demo"), None).unwrap();
    let sub = atelier.start_subagent_of(mission["id"].as_str().unwrap(), "Make the doors").unwrap();
    world.wait_cli_runs(3);
    let terminal = |task: &Value| atelier.terminals().into_iter().find(|t| task["terminal"] == t.id.as_str()).unwrap();
    let (lead, helper) = (terminal(&mission), terminal(&sub));
    let user = |text: &str| format!("{}\n", json!({"type": "user", "message": {"content": text}}));
    let said = |text: &str| format!("{}\n", json!({"type": "assistant", "message": {"id": text, "model": "claude-sonnet-5-5", "usage": {"input_tokens": 10, "output_tokens": 5, "cache_read_input_tokens": 70}, "content": [{"type": "text", "text": text}]}}));
    std::thread::sleep(Duration::from_millis(3400));
    let write = |terminal: &atelier::terminal::Terminal, text: String| {
        let place = atelier.paths.claude_home.join("projects").join(atelier::chat::folder_slug(&terminal.spec.folder));
        fs::create_dir_all(&place).unwrap();
        use std::io::Write;
        fs::OpenOptions::new().create(true).append(true).open(place.join("talk.jsonl")).unwrap().write_all(text.as_bytes()).unwrap();
    };
    let now = atelier::system::now;
    let acts = |terminal: &atelier::terminal::Terminal, last: f64| *terminal.activity.lock().unwrap() = atelier::terminal::Activity { last_output: now() - last, seen: now() - 60.0, burst: Some(now() - 50.0), ..Default::default() };
    let turn = || { atelier.pass_on_results(); atelier.read_spent(); atelier.deliver_waiting_reports(); };

    // It only waits for its sub agent: nothing for the chief yet.
    write(&lead, user("Build the hub") + &said("WAITING-FOR-DOORS"));
    acts(&lead, 10.0);
    acts(&helper, 0.0);
    turn();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!chief.screen_text().contains("WAITING-FOR-DOORS"));
    assert_eq!((lead.view()["spent"]["read"].as_u64(), lead.view()["spent"]["written"].as_u64(), lead.view()["spent"]["again"].as_u64()), (Some(10), Some(5), Some(70)));

    // The sub agent is done: its leader hears it, alone.
    write(&helper, user("Make the doors") + &said("DOORS-RESULT"));
    acts(&helper, 10.0);
    acts(&lead, 10.0);
    turn();
    wait_until("its result", || lead.screen_text().contains("DOORS-RESULT"));
    assert!(!chief.screen_text().contains("DOORS-RESULT") && !chief.screen_text().contains("WAITING-FOR-DOORS"));
    // Then the super agent's own, to the chief.
    write(&lead, user("[Ai-telier] Résultat du sub agent : DOORS-RESULT") + &said("HUB-RESULT"));
    acts(&lead, 10.0);
    turn();
    wait_until("the end", || chief.screen_text().contains("HUB-RESULT"));
}

#[test]
fn a_chief_starts_a_claude_sub_agent_that_reports_back() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    branch_with_file(&world, "army", "army.txt");
    world.atelier.change_setting("account", "antigravity").unwrap();
    let chief_terminal = world.atelier.open_free_session("claude").unwrap();
    let chief_runs = world.wait_cli_runs(1);
    let chief_allows = chief_runs[0]["argv"].to_string();
    assert!(!chief_allows.contains("start_subagent") && !chief_allows.contains("start_mission"), "the player allows those: {chief_allows}");

    let chief = atelier::mcp::Mcp { port: world.port, task: None, mission: false, chief: false, subagent: false, blender_port: 1 };
    let started = chief.run_tool("start_subagent", &json!({"task": "Write the shop", "project": "Demo", "from_branch": "army"}));
    assert_eq!(started["account"], "claude", "Claude, whichever account new tasks use: {started}");
    assert_eq!(started["subagent"], true);
    assert_eq!(started["super"], false);
    assert_eq!(started["base_branch"], "army");
    let id = started["id"].as_str().unwrap().to_owned();
    assert!(branches(&world.repo).contains(started["branch"].as_str().unwrap()));
    assert_eq!(world.atelier.supers_running(), 0, "not a super agent: its limit does not count it");

    let runs = world.wait_cli_runs(2);
    let argv = runs[1]["argv"].as_array().unwrap();
    let after = |flag: &str| argv[argv.iter().position(|a| a == flag).unwrap() + 1].as_str().unwrap().to_owned();
    let tools = fs::read_to_string(after("--mcp-config")).unwrap();
    assert!(tools.contains("--subagent") && !tools.contains("--chief"), "{tools}");
    let allowed = after("--allowedTools");
    assert!(allowed.contains("mcp__atelier__tell_chief") && allowed.contains("mcp__atelier__wait_agent"), "{allowed}");
    assert!(!allowed.contains("answer_request") && !["start_mission", "start_subagent", "start_task"].iter().any(|t| allowed.contains(t)), "{allowed}");
    assert!(allowed.contains("mcp__atelier__start_local_model"), "it may start the model its agents need: {allowed}");
    let brief = after("--append-system-prompt");
    assert!(brief.contains("Claude sub agent") && brief.contains("tell_chief"), "{brief}");
    assert!(!brief.contains("start_mission("), "{brief}");
    assert!(brief.contains("How you write, to spend few tokens"), "it spares its words: {brief}");
    assert!(runs[1]["argv"].to_string().contains("Write the shop"));

    // Its tools: the local agents and a way to report, nothing to start more.
    let its = atelier::mcp::Mcp { port: world.port, task: Some(id.clone()), mission: false, chief: false, subagent: true, blender_port: 1 };
    let names: Vec<String> = its.tools().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect();
    assert!(names.contains(&"tell_chief".to_owned()) && names.contains(&"spawn_agent".to_owned()), "{names:?}");
    for name in ["start_subagent", "start_mission", "start_task", "answer_request", "ask_chief", "tell_mission"] {
        assert!(!names.iter().any(|n| n == name), "{name}");
        assert!(its.run_tool(name, &json!({"task": "x", "mission": "x", "id": "x", "command": "x"}))["error"].as_str().unwrap().contains("unknown"), "{name}");
    }

    // Never a chief, even when the chief goes away.
    assert_eq!(world.atelier.chief_candidates().len(), 1);
    assert_eq!(world.atelier.state()["chief_id"], chief_terminal.id.as_str());

    // Its report reaches the chief, and the chief reaches it.
    let told = its.run_tool("tell_chief", &json!({"message": "Shop done"}));
    assert_eq!(told["told"], true, "{told}");
    let typed = PathBuf::from(format!("{}.typed", world.cli_log.display()));
    let mut text = String::new();
    for _ in 0..100 {
        text = fs::read_to_string(&typed).unwrap_or_default();
        if text.contains("Shop done") { break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(text.contains("Message du sub agent") && text.contains("Shop done") && text.contains(started["branch"].as_str().unwrap()), "{text:?}");
    assert!(chief.run_tool("mission_screen", &json!({"id": id})).get("screen").is_some());
    assert_eq!(chief.run_tool("tell_mission", &json!({"id": id, "message": "Next step"}))["ok"], true);
    assert!(world.atelier.ask_chief(&id, "git status", "x").is_err(), "it has no way to ask for commands");

    world.atelier.close_terminal(&chief_terminal.id);
    assert_eq!(world.atelier.state()["chief"], false, "only a sub agent left: no chief");
    assert_eq!(its.run_tool("tell_chief", &json!({"message": "Later"}))["told"], false);

    // Picked up again, it is still a sub agent.
    world.atelier.close_terminal(started["terminal"].as_str().unwrap());
    world.atelier.resume_task(&id).unwrap();
    let again = world.wait_cli_runs(3);
    let argv = again[2]["argv"].as_array().unwrap();
    let tools = fs::read_to_string(argv[argv.iter().position(|a| a == "--mcp-config").unwrap() + 1].as_str().unwrap()).unwrap();
    assert!(tools.contains("--subagent") && !tools.contains("--chief"), "{tools}");
    assert_eq!(world.atelier.state()["chief"], false);
}

/// A sub agent on a lighter model than the session that starts it, kept when it is picked up again.
#[test]
fn a_sub_agent_runs_on_the_model_asked_for() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    world.atelier.change_setting("claude_model", "opus").unwrap();
    let chief = Mcp { port: world.port, task: None, mission: false, chief: false, subagent: false, blender_port: 1 };
    let model = |run: &Value| {
        let argv = run["argv"].as_array().unwrap();
        assert_eq!(argv.iter().filter(|a| *a == "--model").count(), 1, "{argv:?}");
        argv[argv.iter().position(|a| a == "--model").unwrap() + 1].as_str().unwrap().to_owned()
    };
    let started = chief.run_tool("start_subagent", &json!({"task": "Doors", "project": "Demo", "model": "sonnet"}));
    assert_eq!(model(&world.wait_cli_runs(1)[0]), "sonnet", "{started}");
    chief.run_tool("start_subagent", &json!({"task": "Windows", "project": "Demo"}));
    assert_eq!(model(&world.wait_cli_runs(2)[1]), "opus", "nothing asked: as new sessions");
    world.atelier.close_terminal(started["terminal"].as_str().unwrap());
    world.atelier.resume_task(started["id"].as_str().unwrap()).unwrap();
    assert_eq!(model(&world.wait_cli_runs(3)[2]), "sonnet");
    let refused = chief.run_tool("start_subagent", &json!({"task": "x", "project": "Demo", "model": "gpt"}));
    assert!(refused["error"].as_str().unwrap().contains("sonnet"), "{refused}");
    // A super agent chooses for its own too.
    let mission = a_mission(&world);
    let leader = Mcp { port: world.port, task: Some(mission["id"].as_str().unwrap().to_owned()), mission: true, chief: false, subagent: false, blender_port: 1 };
    assert!(leader.tools().iter().find(|t| t["name"] == "start_subagent").unwrap()["inputSchema"]["properties"]["model"].is_object());
    assert!(leader.run_tool("start_subagent", &json!({"task": "y", "model": "gpt"}))["error"].as_str().unwrap().contains("sonnet"));
}

/// The player asks a session that is not the chief: its sub agent answers to it, not to the chief.
#[test]
fn an_agent_answers_to_the_session_that_asked_for_it() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let task = world.atelier.start_task("Look at the code", Some("Demo"), Vec::new(), Some("claude")).unwrap();
    let asker = task["id"].as_str().unwrap().to_owned();
    let (terminal, chief) = (task["terminal"].as_str().unwrap().to_owned(), world.atelier.open_free_session("claude").unwrap());
    assert_eq!(world.atelier.state()["chief_id"], chief.id.as_str(), "another one is the chief");
    let mcp = |task: Option<String>, chief: bool, subagent: bool| atelier::mcp::Mcp { port: world.port, task, mission: false, chief, subagent, blender_port: 1 };
    let started = mcp(Some(asker.clone()), true, false).run_tool("start_subagent", &json!({"task": "Doors", "project": "Demo"}));
    let id = started["id"].as_str().unwrap().to_owned();
    assert_eq!(started["asked_by"], asker.as_str(), "{started}");
    let shown = |id: &str| world.atelier.state()["tasks"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap()["asked_by"].clone();
    assert_eq!(shown(&id), asker.as_str());

    let screen = |id: &str| world.atelier.terminals().iter().find(|t| t.id == id).map(|t| t.screen_text().replace(['\n', '\r'], "")).unwrap_or_default();
    let read = |terminal: &str, words: &str| (0..60).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        screen(terminal).contains(words)
    });
    let its = mcp(Some(id.clone()), false, true);
    assert_eq!(its.run_tool("tell_chief", &json!({"message": "Doors-are-done"}))["told"], true);
    assert!(read(&terminal, "Doors-are-done"), "whoever asked reads it");
    assert!(!screen(&chief.id).contains("Doors-are-done"), "the chief does not");

    // Gone, the chief reads for it. An agent, or an unknown session, never leads one.
    world.atelier.close_terminal(&terminal);
    assert_eq!(its.run_tool("tell_chief", &json!({"message": "Windows-too"}))["told"], true);
    assert!(read(&chief.id, "Windows-too"));
    for wrong in [id.as_str(), "nobody"] {
        let (code, other) = world.call("/api/subagents", Some(json!({"task": "x", "project": "Demo", "asked_by": wrong})));
        assert_eq!((code, &other["asked_by"]), (200, &Value::Null), "{wrong}");
    }
    // A free session can lead too.
    let lasting = world.atelier.lasting_id(&chief).unwrap();
    assert_eq!(chief.spec.env[atelier::atelier::SESSION_VAR], lasting);
    assert_eq!(world.call("/api/subagents", Some(json!({"task": "y", "project": "Demo", "asked_by": lasting}))).1["asked_by"], lasting.as_str());
}

#[test]
fn a_sub_agent_uses_the_second_claude_account_when_that_is_the_usual_one() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let second = world.atelier.add_account("Claude bis", "claude").unwrap();
    world.atelier.change_setting("account", &second.id).unwrap();
    let started = world.atelier.start_subagent("Go", Some("Demo"), None).unwrap();
    assert_eq!(started["account"], second.id.as_str());
    assert!(world.atelier.start_subagent("  ", Some("Demo"), None).is_err(), "a task is needed");
    assert!(world.atelier.start_subagent("Go", Some("Demo"), Some("no-such-branch")).is_err());
}

#[test]
fn the_chief_is_a_free_session_a_claude_task_or_the_one_chosen() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    assert_eq!(world.atelier.state()["chief"], false);
    let task = world.atelier.start_task("A Claude task", Some("Demo"), Vec::new(), Some("claude")).unwrap();
    let task_terminal = task["terminal"].as_str().unwrap().to_owned();
    assert_eq!(world.atelier.state()["chief_id"], task_terminal.as_str(), "a task will do");
    let runs = world.wait_cli_runs(1);
    let tools = runs[0]["argv"].to_string();
    assert!(tools.contains("mcp__atelier__answer_request") && !tools.contains("mcp__atelier__start_mission"), "asks first to start one: {tools}");
    let mcp_at = runs[0]["argv"].as_array().unwrap().iter().position(|a| a == "--mcp-config").unwrap();
    assert!(fs::read_to_string(runs[0]["argv"][mcp_at + 1].as_str().unwrap()).unwrap().contains("--chief"));

    let free = world.atelier.open_free_session("claude").unwrap();
    assert_eq!(world.atelier.state()["chief_id"], free.id.as_str(), "a free one first");
    world.atelier.choose_chief(&task_terminal);
    assert_eq!(world.atelier.state()["chief_id"], task_terminal.as_str(), "the player's choice wins");
    assert_eq!(world.atelier.chief_candidates().len(), 2);
    world.atelier.close_terminal(&task_terminal);
    assert_eq!(world.atelier.state()["chief_id"], free.id.as_str(), "closed: the next one");

    let mission = a_mission(&world);
    assert_eq!(world.atelier.chief_candidates().len(), 1, "a mission is never one");
    world.atelier.close_terminal(mission["terminal"].as_str().unwrap());
}

#[test]
fn the_chiefs_tools_work_over_the_real_route() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    branch_with_file(&world, "army", "army.txt");
    let chief = atelier::mcp::Mcp { port: world.port, task: None, mission: false, chief: false, subagent: false, blender_port: 1 };
    assert!(chief.run_tool("list_branches", &json!({"project": "Demo"})).to_string().contains("army"));
    let started = chief.run_tool("start_mission", &json!({"mission": "Go", "project": "Demo", "from_branch": "army"}));
    assert_eq!(started["base_branch"], "army", "{started}");
    let id = started["id"].as_str().unwrap().to_owned();
    first_message(&world);
    assert!(!chief.run_tool("mission_screen", &json!({"id": id}))["screen"].as_str().unwrap().trim().is_empty());
    assert_eq!(chief.run_tool("tell_mission", &json!({"id": id, "message": "Next"}))["ok"], true);
    let mission = atelier::mcp::Mcp { port: world.port, task: Some(id), mission: true, chief: false, subagent: false, blender_port: 1 };
    assert_eq!(mission.run_tool("tell_chief", &json!({"message": "Done"}))["told"], false);
}

#[test]
fn a_session_stopped_on_a_question_is_told_apart() {
    use atelier::terminal::asks_the_player;
    assert!(asks_the_player("Requesting permission for:\n  git log\nRun this command?"), "Antigravity");
    assert!(asks_the_player("Do you trust the contents of this directory?"));
    assert!(asks_the_player("Do you want to proceed?"), "Claude Code");
    assert!(!asks_the_player("? for shortcuts"));
    assert!(!asks_the_player("I ran the command and it passed."));
}

#[test]
fn a_pasted_picture_stays_with_its_task_and_goes_with_it() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
    let task = world.atelier.start_task("Look", Some("Demo"), Vec::new(), None).unwrap();
    let ident = task["id"].as_str().unwrap().to_owned();
    let runs = world.wait_cli_runs(1);
    let images = world.atelier.images_folder(&ident);
    let root = images.parent().unwrap().to_string_lossy().into_owned();
    let argv: Vec<String> = runs[0]["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_owned()).collect();
    assert!(!argv.iter().any(|a| a == "--add-dir" || *a == root), "no folder from outside: {argv:?}");

    let terminal = world.atelier.terminals()[0].clone();
    let first = world.atelier.attach_image(&terminal, &png).unwrap();
    let second = world.atelier.attach_image(&terminal, &png).unwrap();
    assert_eq!(first, images.join("screen-1.png"));
    assert_eq!(second, images.join("screen-2.png"));
    assert_eq!(fs::read(&first).unwrap(), png);

    for wrong in [b"words".to_vec(), Vec::new(), [b"\x89PNG\r\n\x1a\n".to_vec(), vec![0; 11 * 1024 * 1024]].concat()] {
        assert!(world.atelier.attach_image(&terminal, &wrong).is_err());
    }
    assert!(!images.join("screen-3.png").exists(), "nothing kept from a refusal");

    world.atelier.discard_task(&ident).unwrap();
    assert!(!images.exists(), "goes with its task");
    assert!(world.atelier.attach_image(&terminal, &png).is_err(), "a closed session takes nothing");
}

fn mission_rules(world: &World, run: usize) -> (Value, String) {
    let runs = world.wait_cli_runs(run + 1);
    let argv: Vec<&str> = runs[run]["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let at = argv.iter().position(|a| *a == "--settings").expect("the rules are given to it");
    (serde_json::from_str(&fs::read_to_string(argv[at + 1]).unwrap()).unwrap(), runs[run]["cwd"].as_str().unwrap_or("").to_owned())
}

#[test]
fn a_project_can_trust_its_missions_and_only_their_own_copies() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));

    // Off until the player says so.
    let first = a_mission(&world);
    let (rules, _) = mission_rules(&world, 0);
    assert!(rules.get("trustedWorkspaces").is_none(), "{rules}");

    world.atelier.set_project_trust("Demo", true).unwrap();
    let second = a_mission(&world);
    let (rules, _) = mission_rules(&world, 1);
    let trusted = rules["trustedWorkspaces"].as_array().unwrap();
    assert_eq!(trusted.len(), 1, "{rules}");
    assert!(trusted[0].as_str().unwrap().ends_with("tache-2"), "its own copy, not the first mission's: {rules}");
    assert_eq!(second["super"], true);
    assert_ne!(std::path::Path::new(trusted[0].as_str().unwrap()), world.repo, "not the project itself");

    // The rules are the same as without it.
    assert!(rules["permissions"]["deny"].to_string().contains("command(git push)"));
    assert!(rules["permissions"]["deny"].to_string().contains("write_file(.agents)"));

    // Kept for the next time, and for this project only.
    let again = Atelier::new(world.atelier.paths.clone(), Options { opencode: Some(vec![]), ..Options::default() });
    assert_eq!(again.config()["projects"]["Demo"]["trust_missions"], true);
    assert!(world.atelier.set_project_trust("Unknown", true).is_err());

    // And taken back.
    world.atelier.set_project_trust("Demo", false).unwrap();
    world.atelier.discard_task(first["id"].as_str().unwrap()).unwrap();
    a_mission(&world);
    let (rules, _) = mission_rules(&world, 2);
    assert!(rules.get("trustedWorkspaces").is_none(), "{rules}");
}

#[test]
fn a_chats_tools_cannot_turn_the_trust_on() {
    for tool in atelier::mcp::CHIEF_TOOLS.iter().chain(atelier::mcp::MISSION_TOOLS.iter()) {
        assert!(!tool.contains("trust"), "{tool}");
    }
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let (status, _) = world.call("/api/projects/Demo/trust", Some(json!({"trusted": true})));
    assert_ne!(status, 200);
    assert_ne!(world.atelier.config()["projects"]["Demo"]["trust_missions"], true);
}

#[test]
fn a_mission_sees_its_pictures_inside_its_copy() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let png = b"\x89PNG\r\n\x1a\nrest".to_vec();

    // What the chief was shown, passed on by its path when the mission starts.
    let shown = world.atelier.images_folder("chief").join("screen-1.png");
    fs::create_dir_all(shown.parent().unwrap()).unwrap();
    fs::write(&shown, &png).unwrap();
    let mission = world.atelier.start_mission(&format!("Fix what {} shows, please.", shown.display()), Some("Demo"), None).unwrap();
    world.wait_cli_runs(1);
    let copy = PathBuf::from(world.atelier.terminals().iter().find(|t| t.spec.kind == "antigravity").unwrap().spec.folder.clone());
    let screens = copy.join(".agents").join("screens");
    let written = first_message(&world);
    assert!(!written.contains(&*shown.to_string_lossy()), "not a path it cannot open: {written}");
    assert!(written.contains(&*screens.to_string_lossy()), "{written}");
    let copied: Vec<_> = fs::read_dir(&screens).unwrap().map(|f| f.unwrap().path()).collect();
    assert_eq!(copied.len(), 1);
    assert_eq!(fs::read(&copied[0]).unwrap(), png);

    // What the player pastes into it goes there too, and never into a commit.
    let terminal = world.atelier.terminals().into_iter().find(|t| t.spec.kind == "antigravity").unwrap();
    let pasted = world.atelier.attach_image(&terminal, &png).unwrap();
    assert!(pasted.starts_with(&screens), "{}", pasted.display());
    assert_eq!(git(&["status", "--porcelain"], &copy).unwrap().trim(), "", "out of git");

    // By message as well.
    world.atelier.tell_mission(mission["id"].as_str().unwrap(), &format!("Look at {}", shown.display())).unwrap();
    assert_eq!(fs::read_dir(&screens).unwrap().count(), 3);

    // Only the Ai-telier's own pictures: a mission cannot be handed anything else this way.
    let secret = world.repo.parent().unwrap().join("secret.png");
    fs::write(&secret, &png).unwrap();
    world.atelier.tell_mission(mission["id"].as_str().unwrap(), &format!("Look at {}", secret.display())).unwrap();
    let climbing = world.atelier.images_folder("chief").join("..").join("..").join("..").join("secret.png");
    world.atelier.tell_mission(mission["id"].as_str().unwrap(), &format!("Look at {}", climbing.display())).unwrap();
    assert_eq!(fs::read_dir(&screens).unwrap().count(), 3, "nothing from outside");
}

#[test]
fn a_sessions_screen_can_be_read_by_its_id() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let terminal = world.atelier.open_free_session("claude").unwrap();
    wait_until("its screen", || terminal.screen_text().contains("fake-cli-ready"));
    let (status, screen) = world.call(&format!("/api/terminal/{}/screen", terminal.id), None);
    assert_eq!(status, 200);
    assert!(screen["screen"].as_str().unwrap().contains("fake-cli-ready"));
    assert_ne!(world.call("/api/terminal/nobody/screen", None).0, 200);
}


#[test]
fn the_player_chooses_the_local_model() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let file = world.top.join("Mon-Modele-Q4.gguf");
    let server = world.top.join("llama-server.exe");
    fs::write(&file, b"gguf").unwrap();
    fs::write(&server, b"").unwrap();
    let (file, server) = (file.to_string_lossy().into_owned(), server.to_string_lossy().into_owned());
    world.atelier.backend.pretend("off", ""); // the world starts with one loaded

    assert!(world.atelier.set_local_model(&file, "", "").unwrap_err().to_string().contains("llama-server"), "a file needs its server");
    assert!(world.atelier.set_local_model(&server, &server, "").unwrap_err().to_string().contains(".gguf"));
    assert!(world.atelier.set_local_model("", "", "").is_err(), "something to run");

    world.atelier.set_local_model(&format!("\"{file}\""), &server, "").unwrap();
    assert_eq!(world.atelier.backend.model(), "Mon-Modele-Q4");
    let stored: Value = serde_json::from_str(&fs::read_to_string(Paths::under(&world.top.join("home")).data.join("config.json")).unwrap()).unwrap();
    assert_eq!(stored["llama"]["model"], json!(file.replace('\\', "/")), "kept for the next time");

    // Without a file, a model Ollama has.
    world.atelier.set_local_model("", "", "qwen3:14b").unwrap();
    assert_eq!(world.atelier.backend.model(), "qwen3:14b");

    // Not while one is loaded.
    world.atelier.backend.pretend("llama.cpp", "http://127.0.0.1:1");
    assert!(world.atelier.set_local_model(&file, &server, "").unwrap_err().to_string().contains("arrête"));
}

#[test]
fn a_mission_can_run_in_claude_under_the_same_guard() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    assert_eq!(world.atelier.super_account(), "antigravity", "Antigravity unless the player chooses");
    assert!(world.atelier.change_setting("super_account", "nobody").is_err());
    world.atelier.change_setting("super_account", "claude").unwrap();
    let mission = world.atelier.start_mission("Build the shop", Some("Demo"), None).unwrap();
    assert_eq!(mission["super"], true);
    assert_eq!(mission["account"], "claude");
    assert_eq!(world.atelier.supers_running(), 1, "it counts like any super agent");
    assert!(world.atelier.chief_candidates().is_empty(), "a Claude session, but a mission is never a chief");

    let runs = world.wait_cli_runs(1);
    let argv: Vec<String> = runs[0]["argv"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_owned()).collect();
    let after = |flag: &str| argv[argv.iter().position(|a| a == flag).unwrap_or_else(|| panic!("{flag} in {argv:?}")) + 1].clone();
    let brief = after("--append-system-prompt");
    assert!(brief.contains("a Claude Code session") && brief.contains("in Git Bash") && brief.contains("ask_chief"), "{brief}");
    assert!(!brief.contains("PowerShell") && !brief.contains("{shell}"), "in its own words");
    assert!(!brief.contains("You may be their chief"), "a mission is no chief");

    let tools: Value = serde_json::from_str(&fs::read_to_string(after("--mcp-config")).unwrap()).unwrap();
    let args = tools["mcpServers"]["atelier"]["args"].as_array().unwrap();
    assert!(args.contains(&json!("--mission")) && !args.contains(&json!("--chief")));
    let allowed = after("--allowedTools");
    assert!(allowed.contains("mcp__atelier__ask_chief") && allowed.contains("mcp__atelier__tell_chief") && !allowed.contains("answer_request"), "{allowed}");

    let settings: Value = serde_json::from_str(&fs::read_to_string(after("--settings")).unwrap()).unwrap();
    let hook = &settings["hooks"]["PreToolUse"][0];
    assert_eq!(hook["matcher"], "Bash");
    let guard = hook["hooks"][0]["command"].as_str().unwrap();
    assert!(guard.contains("--mission-hook") && guard.contains("--claude") && !guard.contains('\\'), "{guard}");
    let rules = guard.split('"').nth(3).unwrap();
    assert!(fs::read_to_string(rules).unwrap().contains("command(git status)"), "the same list as Antigravity's");
    assert!(settings["permissions"]["deny"].to_string().contains("WebFetch"));
    assert_eq!(after("--permission-mode"), "acceptEdits");
    assert!(!argv.iter().any(|a| a == "--dangerously-skip-permissions"));

    // A pause and a resume keep them.
    world.atelier.close_terminal(mission["terminal"].as_str().unwrap());
    world.atelier.resume_task(mission["id"].as_str().unwrap()).unwrap();
    let again = world.wait_cli_runs(2)[1]["argv"].to_string();
    assert!(again.contains("--settings") && again.contains("--continue"), "{again}");
}

#[test]
fn an_antigravity_session_can_be_the_chief_and_claude_comes_first() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    assert!(world.atelier.chief_candidates().is_empty());
    let agy = world.atelier.open_free_session("antigravity").unwrap();
    assert_eq!(world.atelier.state()["chief_id"], agy.id.as_str(), "the only one there is");
    let claude = world.atelier.open_free_session("claude").unwrap();
    assert_eq!(world.atelier.state()["chief_id"], claude.id.as_str(), "Claude first, when one is open");
    world.atelier.choose_chief(&agy.id);
    assert_eq!(world.atelier.state()["chief_id"], agy.id.as_str(), "the player's choice");

    // An Antigravity task has no chief's tools: it is none.
    let task = world.atelier.start_task("Plain", Some("Demo"), Vec::new(), Some("antigravity")).unwrap();
    let ids: Vec<String> = world.atelier.chief_candidates().iter().map(|t| t.id.clone()).collect();
    assert!(!ids.iter().any(|id| task["terminal"] == id.as_str()), "{ids:?}");
    assert_eq!(ids.len(), 2);
}

// --- Reading and keeping a task's work ---------------------------------------

/// A task that wrote in its copy: one file changed, one new, nothing committed.
fn task_with_work(world: &World) -> (String, PathBuf) {
    let task = world.atelier.start_task("Shop", Some("Demo"), Vec::new(), None).unwrap();
    let copy = PathBuf::from(world.wait_cli_runs(1)[0]["cwd"].as_str().unwrap());
    fs::write(copy.join("readme.txt"), "hello\nshop").unwrap();
    fs::write(copy.join("shop.txt"), "a\nb\nc\n").unwrap();
    (task["id"].as_str().unwrap().to_owned(), copy)
}

#[test]
fn a_tasks_work_is_read_file_by_file() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let (ident, _) = task_with_work(&world);
    let changes = world.atelier.task_changes(&ident).unwrap();
    assert_eq!(changes.base_branch, "main");
    assert!(changes.commits.is_empty());
    let files: Vec<(&str, char, usize, usize)> = changes.files.iter().map(|f| (f.path.as_str(), f.kind, f.added, f.removed)).collect();
    assert_eq!(files, [("readme.txt", 'M', 2, 1), ("shop.txt", 'A', 3, 0)]);
    assert!(changes.files[1].lines[0].starts_with("@@"), "from its first hunk: {:?}", changes.files[1].lines);
    assert!(world.atelier.task_changes("nope").is_err());
}

#[test]
fn git_diffs_split_into_files_whatever_happened_to_them() {
    let text = "diff --git a/old name.txt b/new name.txt\nsimilarity index 100%\nrename from old name.txt\nrename to new name.txt\n\
                diff --git a/gone.lua b/gone.lua\ndeleted file mode 100644\nindex 1..0\n--- a/gone.lua\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n--- b\n\
                diff --git a/pic.png b/pic.png\nnew file mode 100644\nBinary files /dev/null and b/pic.png differ\n";
    let files = atelier::atelier::split_diff(text);
    assert_eq!(files.len(), 3);
    assert_eq!((files[0].path.as_str(), files[0].kind, files[0].was.as_deref()), ("new name.txt", 'R', Some("old name.txt")));
    assert!(files[0].lines.is_empty());
    assert_eq!((files[1].path.as_str(), files[1].kind, files[1].removed, files[1].added), ("gone.lua", 'D', 2, 0), "a removed line can start with ---");
    assert!(files[2].binary && files[2].kind == 'A');
    assert!(atelier::atelier::split_diff("").is_empty());
}

#[test]
fn merging_a_task_keeps_its_work_in_the_project_and_clears_the_task() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let (ident, copy) = task_with_work(&world);
    world.atelier.merge_task(&ident).unwrap();
    assert_eq!(fs::read_to_string(world.repo.join("shop.txt")).unwrap().replace("\r\n", "\n"), "a\nb\nc\n");
    assert_eq!(fs::read_to_string(world.repo.join("readme.txt")).unwrap().replace("\r\n", "\n"), "hello\nshop");
    assert!(git(&["status", "--porcelain"], &world.repo).unwrap().trim().is_empty(), "committed, nothing left over");
    assert!(git(&["log", "-1", "--format=%s"], &world.repo).unwrap().contains("Shop"));
    assert_eq!(world.atelier.state()["tasks"].as_array().unwrap().len(), 0);
    assert!(!copy.exists(), "its copy is gone");
    assert!(git(&["branch", "--list", "atelier/*"], &world.repo).unwrap().trim().is_empty(), "and its branch");
}

#[test]
fn a_merge_that_cannot_be_made_changes_nothing() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let (ident, _) = task_with_work(&world);

    git(&["switch", "-q", "-c", "other"], &world.repo).unwrap();
    let refused = world.atelier.merge_task(&ident).unwrap_err().to_string();
    assert!(refused.contains("« other »") && refused.contains("« main »"), "{refused}");
    git(&["switch", "-q", "main"], &world.repo).unwrap();

    fs::write(world.repo.join("readme.txt"), "hello\nsomething else").unwrap();
    git(&["commit", "-q", "-am", "Meanwhile"], &world.repo).unwrap();
    let refused = world.atelier.merge_task(&ident).unwrap_err().to_string();
    assert!(refused.contains("rien n'a changé"), "{refused}");
    assert_eq!(fs::read_to_string(world.repo.join("readme.txt")).unwrap().replace("\r\n", "\n"), "hello\nsomething else");
    assert!(git(&["status", "--porcelain"], &world.repo).unwrap().trim().is_empty(), "no merge left halfway");
    assert!(!world.repo.join("shop.txt").exists());
    assert_eq!(world.atelier.state()["tasks"].as_array().unwrap().len(), 1, "the task stays, to be fixed");
}

#[test]
fn an_agents_work_is_read_and_merged_like_a_tasks() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.scenario_is(&[json!([tool_use("write", "ok", json!({"filePath": "made.txt"})), {"write": "made.txt", "content": "by the agent"}, text("made it")])]);
    let ident = world.spawn("make a file");
    assert_eq!(world.wait_agent(&ident), "done");
    let changes = world.atelier.agent_changes(&ident).unwrap();
    assert_eq!(changes.base_branch, "main", "where the player's own agent goes back");
    assert_eq!(changes.commits.len(), 1, "its commit at the end: {:?}", changes.commits);
    let files: Vec<(&str, char)> = changes.files.iter().map(|f| (f.path.as_str(), f.kind)).collect();
    assert_eq!(files, [("made.txt", 'A')]);
    world.atelier.merge_agent(&ident).unwrap();
    assert!(world.repo.join("made.txt").is_file());
    assert!(git(&["status", "--porcelain"], &world.repo).unwrap().trim().is_empty());
    assert!(world.atelier.agent(&ident).is_err(), "it goes away");
    assert!(branches(&world.repo).trim().is_empty(), "with its branch");
}

#[test]
fn a_tasks_agent_is_left_for_its_task_to_merge() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    world.scenario_is(&[json!([tool_use("write", "ok", json!({"filePath": "made.txt"})), {"write": "made.txt", "content": "by the agent"}, text("made it")])]);
    let task = world.atelier.start_task("t", Some("Demo"), Vec::new(), None).unwrap();
    let mine = world.mcp(task["id"].as_str()).run_tool("spawn_agent", &json!({"title": "Mine", "task": "do it"}));
    let ident = mine["id"].as_str().unwrap();
    world.wait_agent(ident);
    let changes = world.atelier.agent_changes(ident).unwrap();
    assert_eq!(changes.base_branch, "", "nowhere for the player to merge it");
    assert_eq!(changes.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["made.txt"], "counted from its task's branch");
    let refused = world.atelier.merge_agent(ident).unwrap_err().to_string();
    assert!(refused.contains("pour une tâche"), "{refused}");
    assert!(world.atelier.agent(ident).is_ok());
    assert!(!world.repo.join("made.txt").exists());
}

#[test]
fn the_chief_tidies_up_the_sessions_it_started() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let chief = world.mcp(None);
    let started = chief.run_tool("start_subagent", &json!({"task": "Write the shop", "project": "Demo"}));
    let id = started["id"].as_str().unwrap().to_owned();
    let branch = started["branch"].as_str().unwrap().to_owned();
    world.wait_cli_runs(1);
    let task = |world: &World| world.atelier.state()["tasks"].as_array().unwrap().iter().find(|t| t["id"] == id.as_str()).cloned();
    assert!(task(&world).unwrap()["terminal"].is_string(), "its session is open");

    // Closed: its session goes, the task stays, paused, to resume.
    let closed = chief.run_tool("close_task", &json!({"id": id}));
    assert_eq!(closed["closed"], true, "{closed}");
    assert!(task(&world).unwrap()["terminal"].is_null());
    assert!(world.atelier.terminals().is_empty());

    // Removed: refused while its copy has work not committed.
    let saved: Value = serde_json::from_str(&fs::read_to_string(world.atelier.paths.data.join("tasks.json")).unwrap()).unwrap();
    let folder = PathBuf::from(saved.as_array().unwrap().iter().find(|t| t["id"] == id.as_str()).unwrap()["folder"].as_str().unwrap());
    fs::write(folder.join("shop.lua"), "return {}").unwrap();
    let refused = chief.run_tool("remove_task", &json!({"id": id}));
    assert!(refused["error"].as_str().unwrap().contains("not committed"), "{refused}");
    assert!(task(&world).is_some() && folder.is_dir(), "nothing lost");

    // Committed, it goes: its copy too, its branch and commit stay.
    git(&["add", "-A"], &folder).unwrap();
    git(&["commit", "-q", "-m", "Add the shop"], &folder).unwrap();
    let removed = chief.run_tool("remove_task", &json!({"id": id}));
    assert_eq!(removed["removed"], true, "{removed}");
    assert!(task(&world).is_none(), "off the list");
    assert!(!folder.exists(), "its copy is gone");
    assert!(branches(&world.repo).contains(&branch), "its branch stays");
    assert_eq!(git(&["log", "-1", "--format=%s", &branch], &world.repo).unwrap().trim(), "Add the shop");
    assert!(chief.run_tool("remove_task", &json!({"id": id}))["error"].is_string(), "only once");
}

#[test]
fn the_chief_merges_and_pushes_when_asked() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    // A GitHub of its own, on the disk.
    let remote = world.top.join("remote.git");
    git(&["init", "-q", "--bare", &remote.to_string_lossy()], &world.top).unwrap();
    git(&["remote", "add", "origin", &remote.to_string_lossy()], &world.repo).unwrap();
    let open = git(&["branch", "--show-current"], &world.repo).unwrap().trim().to_owned();

    let chief = world.mcp(None);
    let started = chief.run_tool("start_subagent", &json!({"task": "Write the shop", "project": "Demo"}));
    let id = started["id"].as_str().unwrap().to_owned();
    world.wait_cli_runs(1);
    let saved: Value = serde_json::from_str(&fs::read_to_string(world.atelier.paths.data.join("tasks.json")).unwrap()).unwrap();
    let folder = PathBuf::from(saved.as_array().unwrap().iter().find(|t| t["id"] == id.as_str()).unwrap()["folder"].as_str().unwrap());
    fs::write(folder.join("shop.lua"), "return {}").unwrap();

    // Asked to the player each time: not among what the chief uses unasked.
    let chief_terminal = world.atelier.open_free_session("claude").unwrap();
    let runs = world.wait_cli_runs(2);
    let allowed = runs.iter().map(|r| r["argv"].to_string()).find(|a| a.contains("--allowedTools") && !a.contains("Write the shop")).unwrap();
    assert!(!allowed.contains("merge_task") && !allowed.contains("push_branch"), "{allowed}");
    assert!(allowed.contains("remove_task"), "{allowed}");
    world.atelier.close_terminal(&chief_terminal.id);

    // Merged into the branch it started from, even what was not committed.
    let merged = chief.run_tool("merge_task", &json!({"id": id}));
    assert_eq!(merged["merged"], true, "{merged}");
    assert_eq!(merged["into"], open.as_str());
    assert!(world.repo.join("shop.lua").is_file(), "in the project's folder");
    assert!(world.atelier.state()["tasks"].as_array().unwrap().is_empty());

    // Pushed: the branch open in the folder, by default.
    let pushed = chief.run_tool("push_branch", &json!({"project": "Demo"}));
    assert_eq!(pushed["pushed"], true, "{pushed}");
    let there = git(&["log", "-1", "--format=%H", &open], &remote).unwrap();
    assert_eq!(there.trim(), git(&["rev-parse", "HEAD"], &world.repo).unwrap().trim(), "GitHub has it");
    let nowhere = chief.run_tool("push_branch", &json!({"project": "Demo", "branch": "no-such-branch"}));
    assert!(nowhere["error"].as_str().unwrap().contains("nothing was sent"), "{nowhere}");
}

#[test]
fn a_short_title_is_what_the_model_said_cleaned() {
    use atelier::atelier::short_title;
    assert_eq!(short_title("« Mobilier de rue. »\n").as_deref(), Some("Mobilier de rue"));
    assert_eq!(short_title("\n  \"Fix the jump\"  \nbecause…").as_deref(), Some("Fix the jump"), "the first line only");
    assert_eq!(short_title("Titre : Corriger le saut.").as_deref(), Some("Corriger le saut"));
    assert_eq!(short_title("**Boutique d'armes**").as_deref(), Some("Boutique d'armes"));
    assert_eq!(short_title("  \n \"\" "), None, "nothing usable");
    let long = short_title(&"mot ".repeat(30)).unwrap();
    assert!(long.chars().count() <= 48 && long.ends_with('…'), "{long}");
}

#[test]
fn a_task_gets_a_short_title_written_from_its_text() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let long = "SHORT-TITLE Dans une autre discussion, dans la branche Street Props, on a commencé le mobilier de rue : finis les bancs et les lampadaires";
    let task = world.atelier.start_task(long, Some("Demo"), Vec::new(), None).unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    assert!(task["title"].as_str().unwrap().starts_with("SHORT-TITLE Dans une autre"), "its first words at once: {}", task["title"]);
    let title_of = |world: &World, id: &str| world.atelier.state()["tasks"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap()["title"].clone();
    wait_until("the short title", || title_of(&world, &id) == "Mobilier de rue");
    let saved = fs::read_to_string(world.atelier.paths.data.join("tasks.json")).unwrap();
    assert!(saved.contains("\"Mobilier de rue\""), "kept for the next start: {saved}");
    assert_eq!(task["task"], long, "the task itself is whole");

    // Nothing better said: the first words stay.
    let other = world.atelier.start_task("Second task, nothing to title", Some("Demo"), Vec::new(), None).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(title_of(&world, other["id"].as_str().unwrap()), "Second task, nothing to title");
}

#[test]
fn projects_are_put_in_categories() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let category = |world: &World| world.atelier.state()["project_list"][0]["category"].clone();
    assert_eq!(category(&world), "Autres", "a folder of anything");
    fs::write(world.repo.join("default.project.json"), "{}").unwrap();
    assert_eq!(category(&world), "Jeux", "a Roblox game, by itself");
    assert_eq!(world.atelier.state()["categories"], json!(["Jeux", "Outils", "Sites", "Autres"]));

    let (status, said) = world.call("/api/project/Demo/category", Some(json!({"category": "Outils"})));
    assert_eq!(status, 200, "{said}");
    assert_eq!(category(&world), "Outils", "the player's choice wins");
    world.atelier.set_project_category("Demo", " Prototypes ").unwrap();
    assert_eq!(category(&world), "Prototypes");
    assert_eq!(world.atelier.state()["categories"], json!(["Jeux", "Outils", "Sites", "Autres", "Prototypes"]), "a new one is kept");
    world.atelier.set_project_category("Demo", "Jeux").unwrap();
    assert!(world.atelier.categories().contains(&"Prototypes".to_owned()), "kept, even empty");
    assert!(world.atelier.set_project_category("Demo", "").is_err());
    assert!(world.atelier.set_project_category("Demo", "../bad").is_err());
    assert!(world.atelier.set_project_category("Nope", "Jeux").is_err());
    let config: Value = serde_json::from_str(&fs::read_to_string(world.atelier.paths.data.join("config.json")).unwrap()).unwrap();
    assert_eq!(config["projects"]["Demo"]["category"], "Jeux", "saved");
}

#[test]
fn a_models_name_makes_a_plain_folder_name() {
    use atelier::atelier::model_slug;
    assert_eq!(model_slug("Épée longue"), "epee_longue");
    assert_eq!(model_slug("  Banc public (v2) "), "banc_public_v2");
    assert_eq!(model_slug("../../Windows"), "windows");
    assert_eq!(model_slug("¿?"), "");
    assert!(model_slug(&"a".repeat(80)).len() <= 48);
}

#[test]
fn models_are_saved_in_the_project_listed_and_opened() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"blender": example("fake_blender").to_string_lossy()}));
    assert_eq!(world.atelier.models(None).unwrap()["models"], json!([]), "none yet");
    assert!(world.atelier.save_model("Épée", None, None).is_err(), "no Blender open: it says so");
    world.atelier.show_blender().unwrap();
    wait_until("Blender to answer", || atelier::blender::answers(world.atelier.blender_port));

    let sword = world.atelier.save_model("Épée longue", None, None).unwrap();
    let folder = world.repo.join("art").join("3d").join("epee_longue");
    assert_eq!(sword["name"], "epee_longue");
    assert_eq!(sword["title"], "Épée longue", "the name as said, to read");
    assert_eq!(sword["project"], "Demo");
    for file in ["epee_longue.blend", "epee_longue.fbx", "meta.json", "preview.png"] {
        assert!(folder.join(file).is_file(), "{file} in {}", folder.display());
    }
    assert_eq!(sword["preview"], json!(folder.join("preview.png").to_string_lossy()));
    assert_eq!(sword["triangles"], 12);

    // Through a session's tool, in its task's project; the same name again: updated.
    let task = world.atelier.start_task("Model a bench", Some("Demo"), Vec::new(), None).unwrap();
    let session = Mcp { blender_port: world.atelier.blender_port, ..world.mcp(task["id"].as_str()) };
    assert!(session.run_tool("blender_look_around", &json!({}))["image"].is_string());
    let bench = session.run_tool("blender_save_model", &json!({"name": "banc", "title": "Banc public"}));
    assert_eq!(bench["title"], "Banc public", "{bench}");
    let again = world.atelier.save_model("epee longue", Some("Épée longue v2"), Some("Demo")).unwrap();
    assert_eq!(again["name"], "epee_longue");
    let listed = session.run_tool("blender_models", &json!({}));
    let names: Vec<&str> = listed["models"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["epee_longue", "banc"], "newest first, once each: {listed}");
    assert_eq!(listed["models"][0]["title"], "Épée longue v2");
    assert_eq!(session.run_tool("blender_models", &json!({"all": true}))["models"].as_array().unwrap().len(), 2);
    assert!(world.atelier.models(Some("Nope")).is_err());

    // Opened: the panel's scene becomes a copy of it.
    let kept = fs::read_to_string(folder.join("epee_longue.blend")).unwrap();
    world.atelier.save_model("Lampe", None, None).unwrap();
    world.atelier.open_model("Demo", "epee_longue").unwrap();
    assert!(world.atelier.blender_pane(), "shown in its panel");
    assert_eq!(fs::read_to_string(world.atelier.blender_scene()).unwrap(), kept);
    assert!(world.atelier.open_model("Demo", "nothing").is_err());
    assert!(world.atelier.open_model("Demo", "../epee_longue").is_err(), "only a model's own folder");
    world.atelier.hide_blender();

    // Blender closed: opened all the same, from its file.
    world.atelier.open_model("Demo", "banc").unwrap();
    wait_until("Blender to answer", || atelier::blender::answers(world.atelier.blender_port));
    assert_eq!(fs::read_to_string(world.atelier.blender_scene()).unwrap(), fs::read_to_string(world.repo.join("art/3d/banc/banc.blend")).unwrap());
    world.atelier.hide_blender();
}

#[test]
fn a_session_saves_a_model_only_once_it_has_looked_at_it() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"blender": example("fake_blender").to_string_lossy()}));
    world.atelier.show_blender().unwrap();
    wait_until("Blender to answer", || atelier::blender::answers(world.atelier.blender_port));
    let task = world.atelier.start_task("Model a chair", Some("Demo"), Vec::new(), None).unwrap();
    let session = Mcp { blender_port: world.atelier.blender_port, ..world.mcp(task["id"].as_str()) };
    let chair = world.repo.join("art/3d/chaise");
    let save = || session.run_tool("blender_save_model", &json!({"name": "chaise"}));

    let refused = save();
    let said = refused["error"].as_str().unwrap_or_default();
    assert!(said.contains("not saved") && said.contains("blender_look_around"), "never looked: refused, and told how: {refused}");
    assert!(!chair.exists(), "nothing written");

    let seen = session.run_tool("blender_look_around", &json!({"size": 160}));
    assert!(seen["image"].is_string(), "{seen}");
    assert_eq!(save()["name"], "chaise", "looked at: saved");
    assert!(chair.join("chaise.blend").is_file());
    assert_eq!(save()["name"], "chaise", "the save itself is no change: saved again");

    session.run_tool("blender_run", &json!({"code": "move the leg"}));
    assert!(save()["error"].as_str().unwrap_or_default().contains("not saved"), "changed since: refused again");
    assert!(session.run_tool("blender_look", &json!({}))["error"].is_null());
    assert_eq!(save()["name"], "chaise", "one look from one side is a look too");

    // The player's own button is never held back.
    session.run_tool("blender_run", &json!({"code": "another change"}));
    assert_eq!(world.atelier.save_model("chaise", None, None).unwrap()["name"], "chaise");
    world.atelier.hide_blender();
}

#[test]
fn an_app_not_built_on_this_pc_does_not_update_itself() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    assert_eq!(world.atelier.app_source(), None);
    world.atelier.check_app_update();
    let state = world.atelier.app_update_state();
    assert_eq!(state["step"], "failed", "{state}");
    assert!(state["said"].as_str().unwrap().contains("pas été compilé"), "{state}");
    world.atelier.install_app_update();
    assert_eq!(world.atelier.app_update_state()["step"], "failed", "nothing to install either");
    assert!(!world.atelier.quitting.load(std::sync::atomic::Ordering::SeqCst));
}

#[test]
fn a_session_starts_the_local_model_itself() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let task = world.atelier.start_task("Use agents", Some("Demo"), Vec::new(), None).unwrap();
    let session = world.mcp(task["id"].as_str());
    let view = session.run_tool("start_local_model", &json!({}));
    assert_eq!(view["ready"], true, "already running: said at once: {view}");
    assert_eq!(view["kind"], "llama.cpp");
    let (status, model) = world.atelier.route("GET", &["api".to_owned(), "model".to_owned()], json!({}));
    assert_eq!((status, model["ready"].clone()), (200, json!(true)));
}

#[test]
fn the_requests_are_kept_after_a_restart_and_none_still_waits() {
    let _guard = one_at_a_time();
    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let mission = a_mission(&world);
    let task = mission["id"].as_str().unwrap();
    let done = world.atelier.ask_chief(task, "echo kept", "to see").unwrap()["id"].as_str().unwrap().to_owned();
    world.atelier.answer_request(&done, true, "fine").unwrap();
    wait_request(&world, &done, "done");
    let refused = world.atelier.ask_chief(task, "echo no", "because").unwrap()["id"].as_str().unwrap().to_owned();
    world.atelier.answer_request(&refused, false, "out of scope").unwrap();
    let waiting = world.atelier.ask_chief(task, "echo later", "soon").unwrap()["id"].as_str().unwrap().to_owned();
    // One that was running when the app closed: the file says so.
    let file = world.atelier.paths.data.join("requests.json");
    let mut written: Vec<Value> = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written.len(), 3, "each one on disk as soon as it is asked");
    written.push(json!({"id": "was-running", "task": task, "title": "x", "project": "Demo", "command": "make", "why": "", "status": "running", "asked": 1.0}));
    // And nonsense, dropped.
    written.push(json!({"status": "waiting"}));
    fs::write(&file, serde_json::to_string(&written).unwrap()).unwrap();

    let again = Atelier::new(world.atelier.paths.clone(), Options { opencode: Some(vec![]), ..Options::default() });
    let seen = again.recent_requests();
    assert_eq!(seen.len(), 4, "{seen:?}");
    assert_eq!(seen[0]["id"], "was-running", "the newest first");
    let find = |id: &str| seen.iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(find(&done)["status"], "done");
    assert!(find(&done)["output"].as_str().unwrap().contains("kept"));
    assert_eq!((&find(&refused)["status"], &find(&refused)["reason"]), (&json!("refused"), &json!("out of scope")));
    assert_eq!(find(&waiting)["status"], "lapsed");
    assert!(find(&waiting)["reason"].as_str().unwrap().contains("fermé avant la réponse"));
    assert_eq!(find("was-running")["status"], "lapsed");
    assert!(find("was-running")["reason"].as_str().unwrap().contains("pendant qu'elle tournait"));
    assert!(again.waiting_requests().is_empty(), "nothing waits for agents that stopped");
    assert_eq!(again.state()["requests"], 0);
    assert!(again.answer_request(&waiting, true, "late").is_err(), "a lapsed one never runs");
    // The same command asked again is a new question, not the old answer.
    let asked = again.ask_chief(task, "echo kept", "again").unwrap();
    assert_eq!(asked["status"], "waiting");
    assert_ne!(asked["id"], done.as_str());
    again.shutdown();
}

#[test]
fn only_the_newest_requests_are_kept() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let file = world.atelier.paths.data.join("requests.json");
    let many: Vec<Value> = (0..250).map(|n| json!({"id": format!("r{n}"), "command": "ls", "status": "done", "asked": n})).collect();
    fs::write(&file, serde_json::to_string(&many).unwrap()).unwrap();
    let again = Atelier::new(world.atelier.paths.clone(), Options { opencode: Some(vec![]), ..Options::default() });
    let seen = again.recent_requests();
    assert_eq!((seen.len(), &seen[0]["id"], &seen[39]["id"]), (40, &json!("r249"), &json!("r210")));
    again.shutdown();
    // A broken file is no request at all, and no crash.
    fs::write(&file, "{not json").unwrap();
    let broken = Atelier::new(world.atelier.paths.clone(), Options { opencode: Some(vec![]), ..Options::default() });
    assert!(broken.recent_requests().is_empty());
    broken.shutdown();
    assert_eq!(atelier::atelier::KEPT_REQUESTS, 200);
}

#[test]
fn the_files_of_tasks_that_are_gone_are_swept_and_nothing_else() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let task = world.atelier.start_task("Kept", Some("Demo"), Vec::new(), None).unwrap();
    let kept = task["id"].as_str().unwrap().to_owned();
    let data = world.atelier.paths.data.clone();
    for folder in ["policies", "mcp", "prompts"] {
        fs::create_dir_all(data.join(folder)).unwrap();
    }
    let gone = "1107-015949-c2c1";
    let leftovers = [format!("policies/{gone}.json"), format!("policies/{gone}-claude.json"), format!("policies/{gone}.cmd"), format!("mcp/{gone}.json"), format!("prompts/{gone}.md")];
    let mine = [format!("policies/{kept}.json"), format!("policies/{kept}.cmd"), format!("mcp/{kept}.json")];
    // Not named after a task, or not of a known kind: never touched.
    let others = ["policies/notes.json".to_owned(), format!("policies/{gone}.txt"), "mcp/chief.json".to_owned(), "prompts/readme.md".to_owned()];
    for file in leftovers.iter().chain(&mine).chain(&others) {
        fs::write(data.join(file), "x").unwrap();
    }
    fs::create_dir_all(data.join(format!("policies/{gone}.json.d"))).unwrap();
    assert_eq!(world.atelier.sweep_leftovers(), leftovers.len());
    for file in &leftovers {
        assert!(!data.join(file).exists(), "{file} swept");
    }
    for file in mine.iter().chain(&others) {
        assert!(data.join(file).exists(), "{file} kept");
    }
    assert_eq!(world.atelier.sweep_leftovers(), 0, "nothing more the second time");
    // A task removed takes its rules along.
    world.atelier.remove_task(&kept).unwrap();
    for file in &mine {
        assert!(!data.join(file).exists(), "{file} gone with its task");
    }
}

/// A group of commands the super agents ask again and again is offered, at
/// the tenth time, to allow for good; kept across openings.
#[test]
fn a_command_asked_ten_times_is_offered_to_allow_for_good() {
    use atelier::atelier::{OFTEN_ASKED, request_family};
    let _guard = one_at_a_time();
    for (command, family) in [("cargo test --release", "cargo test"), ("cargo  test", "cargo test"), ("cargo --quiet test", "cargo"),
                              ("python tools/check.py --fast", "python tools/check.py"), ("\"C:/Program Files/x.exe\" run it", "\"C:/Program Files/x.exe\" run"),
                              ("npm", "npm"), ("echo hi > out.txt", "echo hi"), ("make $(x)", "make"),
                              // A program that runs anything keeps its options up to what it runs.
                              ("python -u tools/check.py --fast", "python -u tools/check.py"), ("python -u", "python"),
                              ("blender.exe -b --python tools/kit/render.py -- after", "blender.exe -b --python tools/kit/render.py")] {
        assert_eq!(request_family(command), family, "{command}");
        assert!(atelier::atelier::allowed_by(&[family.to_owned()], command), "the group's rule lets {command:?} through");
    }

    let world = World::new(json!({"antigravity": example("fake_cli").to_string_lossy()}));
    let atelier = &world.atelier;
    let mission = a_mission(&world);
    let task = mission["id"].as_str().unwrap();
    let ask = |command: &str| atelier.ask_chief(task, command, "needed").unwrap();
    for n in 1..OFTEN_ASKED {
        ask(&format!("cargo test case{n}"));
    }
    ask("cargo test case1"); // the same, still waiting: asked once
    ask("git push"); // never allowed: not counted
    ask("make all");
    assert!(atelier.often_asked().is_empty(), "nine times is not yet often");
    assert_eq!(atelier.state()["often_asked"], 0);

    ask("cargo test --release");
    let often = atelier.often_asked();
    assert_eq!(often.len(), 1, "{often:?}");
    assert_eq!(often[0]["family"], "cargo test");
    assert_eq!(often[0]["project"], "Demo");
    assert_eq!(often[0]["count"], OFTEN_ASKED);
    assert_eq!(often[0]["example"], "cargo test --release");
    assert_eq!(atelier.state()["often_asked"], 1);

    // Kept for the next opening.
    let again = Atelier::new(atelier.paths.clone(), Options { opencode: Some(vec![]), ..Default::default() });
    assert_eq!(again.often_asked().len(), 1);
    again.shutdown();

    // Set aside: no longer offered, however often asked.
    atelier.ignore_often_asked("Demo", "cargo test");
    ask("cargo test more");
    assert!(atelier.often_asked().is_empty());

    // Allowed for good: no longer offered either.
    for n in 0..OFTEN_ASKED {
        ask(&format!("make -j{n}"));
    }
    assert_eq!(atelier.often_asked()[0]["family"], "make", "options left out: one group");
    atelier.always_allow("Demo", "make").unwrap();
    assert!(atelier.often_asked().is_empty());

    // What could never be allowed for good is never offered, however often asked.
    for n in 0..OFTEN_ASKED {
        ask(&format!("C:/Tools/blender/blender.exe -b --factory-startup --python tools/kit/render.py -- n{n}"));
        ask(&format!("python -c print({n})"));
    }
    assert!(atelier.often_asked().is_empty(), "{:?}", atelier.often_asked());
    assert_eq!(atelier.state()["often_asked"], 0);
}

/// A name given by hand stays: on the panel, in the file, and against the title written for it.
#[test]
fn a_task_renamed_by_hand_keeps_its_name() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let task = world.atelier.start_task("SLOW-TITLE help with the shop", Some("Demo"), Vec::new(), None).unwrap();
    let id = task["id"].as_str().unwrap();
    world.atelier.rename_task(id, "  Ma   boutique ").unwrap();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(world.atelier.task_view(id).unwrap()["title"], "Ma boutique");
    assert_eq!(world.atelier.state()["terminals"][0]["title"], "Ma boutique", "its panel too");
    assert!(fs::read_to_string(world.atelier.paths.data.join("tasks.json")).unwrap().contains("Ma boutique"));
    assert!(world.atelier.rename_task(id, "   ").is_err());
    assert_eq!(world.atelier.rename_task("nope", "x"), Err(Problem::NotFound));
}

#[test]
fn broken_kept_files_are_put_aside_and_never_overwritten() {
    let _guard = one_at_a_time();
    let world = World::new(json!({}));
    let data = world.atelier.paths.data.clone();
    world.atelier.shutdown();
    let names = ["tasks", "free_sessions", "requests", "request_counts", "drafts"];
    for name in names {
        fs::write(data.join(format!("{name}.json")), format!("[{{\"id\": \"{name} cut")).unwrap();
    }
    let again = Atelier::new(world.atelier.paths.clone(), Options { opencode: Some(vec![]), ..Options::default() });
    assert_eq!(again.kept_draft("anything"), "");
    assert!(again.recent_requests().is_empty());
    let aside = |name: &str| -> Vec<String> {
        fs::read_dir(&data).unwrap().map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(&format!("{name}.illisible-")))
            .map(|p| fs::read_to_string(p).unwrap()).collect()
    };
    let kept = |name: &str| vec![format!("[{{\"id\": \"{name} cut")];
    for name in names {
        assert_eq!(aside(name), kept(name), "{name}");
        assert!(!data.join(format!("{name}.json")).exists(), "{name}: nothing read from it, so none yet");
    }
    // Saved again, from empty lists.
    let task = again.start_task("After", Some("Demo"), Vec::new(), None).unwrap();
    let session = again.open_free_session("claude").unwrap();
    again.keep_draft(&again.lasting_id(&session).unwrap(), "hello");
    let list = |name: &str| -> Vec<Value> { serde_json::from_str(&fs::read_to_string(data.join(name)).unwrap()).unwrap() };
    assert_eq!(list("tasks.json").len(), 1);
    assert_eq!(list("tasks.json")[0]["id"], task["id"]);
    assert_eq!(list("free_sessions.json").len(), 1);
    for name in names {
        assert_eq!(aside(name), kept(name), "{name}: left alone");
    }
    again.shutdown();
}
