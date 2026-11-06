//! The real programs, on a throwaway project: OpenCode, the local model on the
//! graphics card, and Claude Code talking to the Atelier's tools. Slow, and it
//! spends a little of the plan, so only on demand:
//!
//!     cargo test --test real -- --ignored --nocapture

use std::fs;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use atelier::atelier::{Atelier, Options};
use atelier::config::{self, Paths};
use atelier::http::{Route, serve};
use atelier::system::{git, random_id};
use serde_json::{Value, json};

#[test]
#[ignore = "real programs, the graphics card and a little of the plan"]
fn the_whole_chain_with_the_real_programs() {
    let top = std::env::temp_dir().join(format!("atelier-real-{}", random_id()));
    let repo = top.join("repo");
    fs::create_dir_all(&repo).unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["config", "user.name", "T"], vec!["config", "user.email", "t@t"]] {
        git(&args, &repo).unwrap();
    }
    fs::write(repo.join("test.sh"), "#!/usr/bin/env bash\ntest \"$(cat hello.txt)\" = hi && echo 'T: 1 passed, 0 failed'\n").unwrap();
    git(&["add", "-A"], &repo).unwrap();
    git(&["commit", "-q", "-m", "start"], &repo).unwrap();
    let paths = Paths::under(&top.join("home"));
    config::write(&paths.data.join("config.json"), &json!({"projects": {"Demo": {"path": repo.to_string_lossy(), "test": ["bash", "./test.sh"]}}})).unwrap();
    let exe = env!("CARGO_BIN_EXE_Ai-telier");
    let atelier = Atelier::new(paths, Options { exe: exe.into(), ..Options::default() });
    let route: Arc<Route> = {
        let atelier = atelier.clone();
        Arc::new(move |method, parts, body| atelier.route(method, parts, body))
    };
    let port = serve(0, route).unwrap().port;
    atelier.port.store(port, std::sync::atomic::Ordering::SeqCst);

    println!("[real] loading the model");
    atelier.start_model();
    let started = Instant::now();
    while atelier.backend.starting() {
        assert!(started.elapsed().as_secs() < 180, "the model never loaded");
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(atelier.backend.ready(), "{}", atelier.backend.view());
    println!("[real] model ready in {} s: {}", started.elapsed().as_secs(), atelier.backend.view());

    let agent = atelier.spawn("Create a file named hello.txt whose whole content is the word hi. Then run the project's tests with `bash ./test.sh` and stop.",
                              Some("Demo"), None, Some("Hello file")).unwrap();
    let started = Instant::now();
    while agent.working() {
        assert!(started.elapsed().as_secs() < 600, "the agent never ended");
        std::thread::sleep(Duration::from_secs(1));
    }
    std::thread::sleep(Duration::from_secs(1));
    println!("[real] agent {} in {} s", agent.status(), started.elapsed().as_secs());
    for event in agent.events() {
        println!("[real]   {}: {}", event.kind, atelier::system::head(&event.text, 160).replace('\n', " "));
    }
    assert_eq!(agent.status(), "done");
    assert_eq!(fs::read_to_string(agent.setup.root.join("hello.txt")).unwrap().trim(), "hi");
    let ran_tests = agent.events().iter().any(|e| e.kind == "result" && e.text.contains("1 passed, 0 failed"));
    assert!(ran_tests, "the agent could run the project's tests");
    let branch = format!("atelier/{}", agent.setup.ident);
    assert!(git(&["show", "--stat", &branch], &repo).unwrap().contains("hello.txt"), "its work is on its branch");
    atelier.stop_model().unwrap();
    assert_eq!(atelier.backend.kind(), "off");

    // Claude Code starts the real program for its tools, and uses them.
    let tools = top.join("tools.json");
    config::write(&tools, &json!({"mcpServers": {"atelier": {"command": exe, "args": ["--mcp", "--port", port.to_string()]}}})).unwrap();
    let claude = atelier.config()["claude"].as_str().unwrap().to_owned();
    let folder = top.join("claude");
    fs::create_dir_all(&folder).unwrap();
    println!("[real] asking Claude Code to use the tools");
    let mut command = Command::new(claude);
    command.args(["-p", "--model", "haiku", "--strict-mcp-config", "--mcp-config", &tools.to_string_lossy(),
                  "--allowedTools", "mcp__atelier__list_agents", "--output-format", "json"])
        .current_dir(&folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (key, _) in std::env::vars() {
        if key.starts_with("CLAUDE_CODE_") || key == "CLAUDECODE" {
            command.env_remove(key);
        }
    }
    let mut child = command.spawn().unwrap();
    {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(b"Call the list_agents tool once. Reply with only the title of the first agent it returns.").unwrap();
    }
    let done = child.wait_with_output().unwrap();
    let answer: Value = serde_json::from_slice(&done.stdout).unwrap_or(Value::Null);
    println!("[real] Claude Code said: {}", answer["result"]);
    assert!(answer["result"].as_str().unwrap_or("").contains("Hello file"), "{}", String::from_utf8_lossy(&done.stderr));

    atelier.shutdown();
    let _ = fs::remove_dir_all(&top);
}

/// The real Gemini CLI opens on its own login folder and accepts how it is
/// started. Nothing is signed in or accepted here: it stops at its first screen.
#[test]
#[ignore = "the real Gemini CLI"]
fn the_real_gemini_starts_on_a_mission() {
    let top = std::env::temp_dir().join(format!("atelier-gemini-{}", random_id()));
    let repo = top.join("repo");
    fs::create_dir_all(&repo).unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["config", "user.name", "T"], vec!["config", "user.email", "t@t"]] {
        git(&args, &repo).unwrap();
    }
    fs::write(repo.join("readme.txt"), "hello").unwrap();
    git(&["add", "-A"], &repo).unwrap();
    git(&["commit", "-q", "-m", "start"], &repo).unwrap();
    let paths = Paths::under(&top.join("home"));
    config::write(&paths.data.join("config.json"), &json!({"projects": {"Demo": {"path": repo.to_string_lossy(), "test": null}}})).unwrap();
    let atelier = Atelier::new(paths, Options { exe: env!("CARGO_BIN_EXE_Ai-telier").into(), ..Options::default() });
    let account = atelier.add_account("Essai", "gemini").unwrap();
    let mission = atelier.start_mission("Say hello", Some("Demo"), &account.id).unwrap();
    let terminal = atelier.terminals().into_iter().find(|t| Some(t.id.as_str()) == mission["terminal"].as_str()).unwrap();
    let started = Instant::now();
    let mut screen = String::new();
    while started.elapsed().as_secs() < 60 {
        std::thread::sleep(Duration::from_secs(2));
        screen = terminal.screen_text();
        if started.elapsed().as_secs() > 25 && !screen.trim().is_empty() {
            break;
        }
    }
    println!("[real] Gemini's screen:\n{screen}");
    assert!(!screen.contains("Unknown argument") && !screen.contains("Not enough arguments"), "how it is started");
    assert!(!screen.trim().is_empty());
    assert!(terminal.alive(), "it waits for its first answer");
    atelier.shutdown();
    let _ = fs::remove_dir_all(&top);
}

/// The real Gemini CLI on a real mission, in its real panel, with Google's API
/// replaced by tests/fake_gemini.py: no account and nothing spent. The rules,
/// the tools and a chief's answer all go through the real programs.
#[test]
#[ignore = "the real Gemini CLI, and Python for the stand-in API"]
fn a_real_mission_obeys_its_rules_and_its_chief() {
    let top = std::env::temp_dir().join(format!("atelier-mission-{}", random_id()));
    let repo = top.join("repo");
    fs::create_dir_all(repo.join("tools")).unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["config", "user.name", "T"], vec!["config", "user.email", "t@t"]] {
        git(&args, &repo).unwrap();
    }
    fs::write(repo.join("tools/test.sh"), "#!/usr/bin/env bash\necho TESTS-RAN\n").unwrap();
    git(&["add", "-A"], &repo).unwrap();
    git(&["commit", "-q", "-m", "start"], &repo).unwrap();

    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (script, log) = (top.join("script.json"), top.join("api.jsonl"));
    let shell = |command: &str| json!({"name": "run_shell_command", "args": {"command": command}});
    let ask = |command: &str| json!({"name": "mcp_atelier_ask_chief", "args": {"command": command, "why": "the mission needs it"}});
    fs::write(&script, json!([shell("bash ./tools/test.sh"), shell("git push origin main"), shell("git status; echo SMUGGLED > smuggled.txt"),
                              {"name": "write_file", "args": {"file_path": "made.txt", "content": "made"}},
                              {"name": "read_file", "args": {"file_path": ".gemini/mission.md"}},
                              ask("echo via-chief > chief.txt"), ask("git push origin main")]).to_string()).unwrap();
    let api = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake_gemini.py");
    let mut server = Command::new("python").args(["-I", api, &port.to_string()]).arg(&script).arg(&log).spawn().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    // SAFETY: the only test of this process that reads them, when run on its own as the header says.
    unsafe {
        std::env::set_var("GEMINI_API_KEY", "not-a-real-key");
        std::env::set_var("GOOGLE_GEMINI_BASE_URL", format!("http://127.0.0.1:{port}"));
        std::env::set_var("GEMINI_CLI_TRUST_WORKSPACE", "true"); // a throwaway folder, for this run only
    }

    let paths = Paths::under(&top.join("home"));
    config::write(&paths.data.join("config.json"), &json!({"projects": {"Demo": {"path": repo.to_string_lossy(), "test": ["bash", "./tools/test.sh"]}}})).unwrap();
    let atelier = Atelier::new(paths, Options { exe: env!("CARGO_BIN_EXE_Ai-telier").into(), ..Options::default() });
    let route: Arc<Route> = {
        let atelier = atelier.clone();
        Arc::new(move |method, parts, body| atelier.route(method, parts, body))
    };
    atelier.port.store(serve(0, route).unwrap().port, std::sync::atomic::Ordering::SeqCst);
    let account = atelier.add_account("Essai", "gemini").unwrap();
    config::write(&account.home.clone().unwrap().join(".gemini").join("settings.json"), &json!({"security": {"auth": {"selectedType": "gemini-api-key"}}})).unwrap();
    let mission = atelier.start_mission("Do the mission", Some("Demo"), &account.id).unwrap();
    let terminal = atelier.terminals().into_iter().find(|t| Some(t.id.as_str()) == mission["terminal"].as_str()).unwrap();

    let started = Instant::now();
    let mut answered = 0;
    let finished = loop {
        let text = fs::read_to_string(&log).unwrap_or_default();
        if text.matches("\"result_of\": \"mcp_atelier_ask_chief\"").count() >= 2 && text.contains("\"result_of\"") && started.elapsed().as_secs() > 5 {
            break true;
        }
        if started.elapsed().as_secs() > 150 {
            break false;
        }
        for request in atelier.waiting_requests() {
            println!("[real] the chief is asked: {}", request["command"]);
            atelier.answer_request(request["id"].as_str().unwrap(), true, "fine").unwrap();
            answered += 1;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    let text = fs::read_to_string(&log).unwrap_or_default();
    println!("[real] screen:\n{}\n[real] api log:", terminal.screen_text());
    for line in text.lines().filter(|l| !l.starts_with("{\"tools\"")) {
        println!("  {}", atelier::system::head(line, 240));
    }
    atelier.shutdown();
    let _ = server.kill();
    assert!(finished, "the script never ended");
    assert_eq!(answered, 1, "the chief hears only of what it may decide");
    assert!(text.contains("TESTS-RAN"), "the tests ran without asking");
    assert!(text.contains("Do the mission"), "it can read its brief");
    assert!(!terminal.screen_text().contains("being added to this workspace"), "no question about a folder");
    assert!(text.contains("Use the ask_chief tool"), "the rest is refused, and it is told what to do");
    assert!(text.contains("via-chief") || text.contains("\"exit\""), "a yes comes back with the result");
    assert!(text.contains("a mission stays on its branch"), "a push is refused even through the chief");
    let found = |name: &str| walk_for(&top.join("home"), name);
    assert!(found("made.txt") && found("chief.txt"), "written in its copy");
    assert!(!found("smuggled.txt"), "nothing slips in behind an allowed command");
    assert!(!repo.join("chief.txt").exists());
    let _ = fs::remove_dir_all(&top);
}

fn walk_for(folder: &std::path::Path, name: &str) -> bool {
    fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() { path.file_name().is_none_or(|n| n != ".git") && walk_for(&path, name) } else { path.file_name().is_some_and(|n| n == name) }
    })
}
