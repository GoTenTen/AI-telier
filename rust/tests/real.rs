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

/// The real Antigravity CLI on a real mission, in the real way a panel starts
/// it, with Google's API replaced by tests/fake_gemini.py: nothing spent, and no
/// Google request. It uses this PC's Antigravity, past its first screens, with
/// settings only this session sees; a stand-in plays the Claude chief. Run it alone:
/// it changes this process's PATH, without Git Bash, as on the player's PC.
#[test]
#[ignore = "the real Antigravity CLI, and Python for the stand-in API"]
fn a_real_mission_obeys_its_rules_and_its_chief() {
    let agy = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join(r"Programs\agy\bin\agy.exe");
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
    let copy = top.join("home").join("work").join("tache-1");
    let shell = |command: &str| json!({"name": "run_command", "args": {"CommandLine": command, "toolSummary": "x", "WaitMsBeforeAsync": 3000}});
    let tool = |name: &str, arguments: Value| json!({"name": "call_mcp_tool", "args": {"ServerName": "atelier", "ToolName": name, "Arguments": arguments}});
    let ask = |command: &str| tool("ask_chief", json!({"command": command, "why": "the mission needs it"}));
    fs::write(&script, json!([shell("bash ./tools/test.sh"), shell("git push origin main"), shell("git status; echo SMUGGLED > smuggled.txt"),
                              shell("echo UNLISTED > unlisted.txt"),
                              {"name": "write_file", "args": {"Path": copy.join("made.txt").to_string_lossy(), "Content": "made"}},
                              shell("git log -n 1"), shell("git add -A"), shell("git commit -m \"Add the made file\""), shell("git diff --stat HEAD~1"), shell("ls -a"),
                              {"name": "write_file", "args": {"Path": copy.join(".agents").join("hooks.json").to_string_lossy(), "Content": "{}"}},
                              ask("echo via-chief > chief.txt"), ask("git push origin main"),
                              tool("tell_chief", json!({"message": "Mission over"}))]).to_string()).unwrap();
    let api = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake_gemini.py");
    let mut server = Command::new("python").args(["-I", api, &port.to_string()]).arg(&script).arg(&log).spawn().unwrap();
    std::thread::sleep(Duration::from_secs(1));

    let cli_log = top.join("cli.jsonl");
    let fake = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("examples").join("fake_cli.exe");
    // SAFETY: the only test of this process that reads them, when run on its own as said above.
    unsafe {
        std::env::set_var("GEMINI_API_KEY", "not-a-real-key");
        std::env::set_var("GOOGLE_GEMINI_BASE_URL", format!("http://127.0.0.1:{port}"));
        std::env::set_var("FAKE_CLI_LOG", &cli_log);
        std::env::set_var("PATH", r"C:\Windows\System32;C:\Windows;C:\Windows\System32\WindowsPowerShell\v1.0;C:\Program Files\Git\cmd");
    }
    let paths = Paths::under(&top.join("home"));
    config::write(&paths.data.join("config.json"), &json!({"projects": {"Demo": {"path": repo.to_string_lossy(), "test": ["bash", "./tools/test.sh"], "trust_missions": true}},
                                                           "antigravity": agy.to_string_lossy(), "claude": fake.to_string_lossy()})).unwrap();
    // Only for this run: the stand-in API. No question about the folder, by the project's own setting.
    let session = json!({"modelProvider": "gemini"});
    let atelier = Atelier::new(paths, Options { exe: env!("CARGO_BIN_EXE_Ai-telier").into(), mission_settings: Some(session), ..Options::default() });
    let route: Arc<Route> = {
        let atelier = atelier.clone();
        Arc::new(move |method, parts, body| atelier.route(method, parts, body))
    };
    atelier.port.store(serve(0, route).unwrap().port, std::sync::atomic::Ordering::SeqCst);
    atelier.open_free_session("claude").unwrap();
    let mission = atelier.start_mission("Do the mission", Some("Demo"), None).unwrap();
    let terminal = atelier.terminals().into_iter().find(|t| Some(t.id.as_str()) == mission["terminal"].as_str()).unwrap();

    let started = Instant::now();
    let mut answered = 0;
    let finished = loop {
        let text = fs::read_to_string(&log).unwrap_or_default();
        if text.matches("call_mcp_tool\", \"response\"").count() >= 3 {
            break true;
        }
        if started.elapsed().as_secs() > 120 {
            break false;
        }
        for request in atelier.waiting_requests() {
            println!("[real] the chief is asked: {}", request["command"]);
            atelier.answer_request(request["id"].as_str().unwrap(), true, "fine").unwrap();
            answered += 1;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    std::thread::sleep(Duration::from_secs(2));
    let text = fs::read_to_string(&log).unwrap_or_default();
    println!("[real] screen:\n{}\n[real] api log:", terminal.screen_text());
    for line in text.lines() {
        println!("  {}", atelier::system::head(line, 500));
    }
    let told = fs::read_to_string(format!("{}.typed", cli_log.display())).unwrap_or_default();
    println!("[real] the chief read:\n{told}");
    atelier.shutdown();
    let _ = server.kill();
    assert!(finished, "the script never ended");
    assert_eq!(answered, 1, "the chief hears only of what it may decide");
    assert!(text.contains("Your task") && text.contains("Do the mission"), "the first message arrives whole");
    assert!(text.contains("TESTS-RAN"), "the tests ran without asking, without Git Bash on its PATH");
    assert!(!text.contains("No such file"), "its commands run in its copy");
    let branch = mission["branch"].as_str().unwrap();
    assert!(git(&["log", "--oneline", "-1", branch], &repo).unwrap().contains("Add the made file"), "with arguments too, nobody asked");
    assert!(text.contains("Use the ask_chief tool"), "the rest is refused, and it is told what to do");
    assert!(text.contains("a mission stays on its branch"), "a push is refused even through the chief");
    assert!(told.contains("Demande") && told.contains("Mission over"), "the chief reads both");
    let found = |name: &str| walk_for(&top.join("home"), name);
    assert!(found("made.txt") && found("chief.txt"), "written in its copy");
    assert!(!found("smuggled.txt") && !found("unlisted.txt"), "nothing runs that was not allowed");
    assert!(fs::read_to_string(copy.join(".agents").join("hooks.json")).unwrap().contains("mission-guard"), "it cannot rewrite its limits");
    assert!(!repo.join("chief.txt").exists());
    let _ = fs::remove_dir_all(&top);
}

fn walk_for(folder: &std::path::Path, name: &str) -> bool {
    fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() { path.file_name().is_none_or(|n| n != ".git") && walk_for(&path, name) } else { path.file_name().is_some_and(|n| n == name) }
    })
}

/// Claude Code turns a pasted path into an attached picture, by itself. Nothing is
/// sent, so nothing is spent. Started in ATELIER_REAL_FOLDER, which the player already trusted.
#[test]
#[ignore = "the real Claude Code"]
fn a_pasted_path_becomes_a_picture_in_the_real_claude() {
    use atelier::terminal::{Spec, Terminal};
    let top = std::env::temp_dir().join(format!("atelier-paste-{}", random_id()));
    fs::create_dir_all(&top).unwrap();
    let file = top.join("screen-1.png");
    fs::write(&file, atelier::view::png_from_rgba(1, 1, &[32, 192, 64, 255])).unwrap();
    let spec = Spec { title: "Paste".to_owned(), argv: vec![std::env::var("ATELIER_REAL_CLAUDE").unwrap_or("claude".to_owned())],
                      folder: std::env::var("ATELIER_REAL_FOLDER").unwrap().into(), env: Default::default(), kind: "claude".to_owned(),
                      task: None, model: String::new(), effort: String::new() };
    atelier::system::forget_parent_session();
    let terminal = Terminal::start(spec, Arc::new(|| {})).unwrap();
    let wait_for = |what: &str, seconds: u64| {
        let started = Instant::now();
        while started.elapsed().as_secs() < seconds {
            if terminal.screen_text().contains(what) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    };
    let ready = wait_for("❯", 40);
    let screen = terminal.screen_text();
    assert!(ready, "no prompt, and a question about the folder is the player's to answer:\n{screen}");
    let found = terminal.prompt_box().expect("its input line is recognised");
    assert!(found.empty, "its suggestion counts for nothing");
    {
        use alacritty_terminal::term::TermMode;
        let mode = *terminal.term.lock().mode();
        println!("[real] alt={} mouse={} sgr={}", mode.contains(TermMode::ALT_SCREEN), mode.intersects(TermMode::MOUSE_MODE), mode.contains(TermMode::SGR_MOUSE));
        assert!(mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE), "it scrolls by the wheel it is sent");
    }
    atelier::view::paste(&terminal, &file.to_string_lossy());
    terminal.write(b" ".to_vec());
    let attached = wait_for("[Image", 10);
    let screen = terminal.screen_text();
    terminal.close();
    let _ = fs::remove_file(&file);
    assert!(attached, "{screen}");
}

/// Whisper on the graphics card, on a French voice made by Windows, and one second
/// of the real microphone, which is only counted: it is neither kept nor transcribed.
#[test]
#[ignore = "the real Whisper and microphone"]
fn the_real_whisper_understands_french() {
    let config = atelier::config::defaults();
    let path = |key: &str| std::path::PathBuf::from(config[key].as_str().unwrap());
    let top = std::env::temp_dir().join(format!("atelier-voice-{}", random_id()));
    fs::create_dir_all(&top).unwrap();
    let wav = top.join("voice.wav");
    let script = format!("Add-Type -AssemblyName System.Speech; $s=New-Object System.Speech.Synthesis.SpeechSynthesizer; \
        $f=New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000,[System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,[System.Speech.AudioFormat.AudioChannel]::Mono); \
        $s.SetOutputToWaveFile('{}',$f); $s.Speak('Bonjour, lance une mission sur la branche principale.'); $s.Dispose()", wav.display());
    assert!(Command::new("powershell").args(["-NoProfile", "-Command", &script]).status().unwrap().success());
    let raw = fs::read(&wav).unwrap();
    let at = raw.windows(4).position(|w| w == b"data").unwrap() + 8;
    let samples: Vec<i16> = raw[at..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let started = Instant::now();
    let text = atelier::voice::transcribe(&path("whisper"), &path("whisper_model"), &samples, &top).unwrap();
    println!("[real] {} s: {text}", started.elapsed().as_secs_f32());
    let low = text.to_lowercase();
    assert!(low.contains("bonjour") && low.contains("mission") && low.contains("branche"), "{text}");
    assert_eq!(fs::read_dir(&top).unwrap().count(), 1, "only the test's own file is left");

    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopper = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        stopper.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let shared = Arc::new(std::sync::Mutex::new(Vec::new()));
    atelier::voice::record(stop, shared.clone()).unwrap();
    let heard = shared.lock().unwrap().clone();
    println!("[real] microphone: {} samples", heard.len());
    assert!((12000..24000).contains(&heard.len()), "{}", heard.len());
}

#[test]
#[ignore = "the real Blender, without a window"]
fn the_real_blender_takes_the_addon() {
    let exe = atelier::blender::find().expect("Blender is installed on this PC");
    let copy = std::env::temp_dir().join(format!("atelier-real-blender-{}", random_id())).join("blender_mcp.py");
    let started = Instant::now();
    atelier::blender::install_addon(&exe, &copy).unwrap();
    println!("installed into {} in {:.1} s", exe.display(), started.elapsed().as_secs_f32());
    let _ = fs::remove_dir_all(copy.parent().unwrap());
}

#[test]
#[ignore = "the real Blender, without a window"]
fn the_real_blender_shows_its_scene_without_a_window() {
    let exe = atelier::blender::find().expect("Blender is installed on this PC");
    let top = std::env::temp_dir().join(format!("atelier-real-view-{}", random_id()));
    let scene = top.join("scene.blend");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let started = Instant::now();
    let mut child = atelier::blender::start_hidden(&exe, &top.join("atelier_view.py"), &scene, port, std::process::id()).unwrap();
    let mut changes = Err(String::new());
    while started.elapsed() < Duration::from_secs(60) && changes.is_err() {
        std::thread::sleep(Duration::from_millis(200));
        changes = atelier::blender::changes(port);
    }
    assert_eq!(changes.unwrap(), 0);
    println!("answering after {:.1} s", started.elapsed().as_secs_f32());

    let eye = atelier::blender::Eye::default();
    let (width, height, pixels) = atelier::blender::picture(port, eye, 320, 200).unwrap();
    assert_eq!((width, height, pixels.len()), (320, 200, 320 * 200 * 4));
    let seen = |pixels: &[u8]| pixels.chunks(4).filter(|p| p[3] > 0).count();
    let cube = seen(&pixels);
    assert!(cube > 320 * 200 / 10, "the cube fills part of it: {cube}");
    assert!(cube < 320 * 200, "around it, nothing: the background is the panel's");

    let ran = atelier::blender::command(port, "execute_code", serde_json::json!({"code": "import bpy\nbpy.data.objects['Cube'].scale = (0.3, 0.3, 3)\nprint(len(bpy.data.objects))"}), Duration::from_secs(30)).unwrap();
    assert_eq!(ran["result"], "3\n");
    assert_eq!(atelier::blender::changes(port).unwrap(), 1);
    assert!(scene.is_file(), "saved after the change");
    let (_, _, tall) = atelier::blender::picture(port, eye, 320, 200).unwrap();
    assert_ne!(seen(&tall), cube, "the picture follows the change");
    let turned = atelier::blender::picture(port, eye.turned(120.0, 40.0), 320, 200).unwrap().2;
    assert_ne!(turned, tall, "seen from another side");
    let said = atelier::blender::command(port, "get_scene_info", serde_json::json!({}), Duration::from_secs(10)).unwrap();
    assert_eq!(said["object_count"], 3, "the panel's eye is not left in the scene: {said}");

    atelier::blender::command(port, "quit", serde_json::json!({}), Duration::from_secs(10)).unwrap();
    for _ in 0..100 {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(child.try_wait().unwrap().is_some(), "it stops when told");

    // Started again, it reads its scene.
    let mut child = atelier::blender::start_hidden(&exe, &top.join("atelier_view.py"), &scene, port, std::process::id()).unwrap();
    let started = Instant::now();
    let mut said = Err(String::new());
    while started.elapsed() < Duration::from_secs(60) && said.is_err() {
        std::thread::sleep(Duration::from_millis(200));
        said = atelier::blender::command(port, "get_object_info", serde_json::json!({"name": "Cube"}), Duration::from_secs(10));
    }
    let cube = said.unwrap();
    assert!((cube["scale"][2].as_f64().unwrap() - 3.0).abs() < 1e-6, "{cube}");
    let _ = atelier::blender::command(port, "quit", serde_json::json!({}), Duration::from_secs(10));
    let _ = child.wait();
    let _ = fs::remove_dir_all(&top);
}

#[test]
#[ignore = "the real Blender, without a window"]
fn the_real_blender_saves_a_model_and_opens_it_again() {
    let exe = atelier::blender::find().expect("Blender is installed on this PC");
    let top = std::env::temp_dir().join(format!("atelier-real-model-{}", random_id()));
    let scene = top.join("scene.blend");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut child = atelier::blender::start_hidden(&exe, &top.join("atelier_view.py"), &scene, port, std::process::id()).unwrap();
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) && atelier::blender::changes(port).is_err() {
        std::thread::sleep(Duration::from_millis(200));
    }
    let wait = Duration::from_secs(120);
    atelier::blender::command(port, "execute_code", json!({"code": "import bpy\nbpy.data.objects['Cube'].scale = (0.2, 0.2, 2)"}), wait).unwrap();
    let folder = top.join("art").join("3d").join("epee");
    let ran = atelier::blender::command(port, "execute_code", json!({"code": atelier::blender::save_code(&folder, "epee", "Épée « test »", "Demo")}), wait).unwrap();
    println!("{ran}");
    let meta: Value = serde_json::from_str(&fs::read_to_string(folder.join("meta.json")).unwrap()).unwrap();
    assert_eq!(meta["title"], "Épée « test »");
    assert_eq!(meta["project"], "Demo");
    assert_eq!(meta["triangles"], 12, "a cube: {meta}");
    assert_eq!(meta["objects"], 1);
    assert!(folder.join("epee.blend").is_file() && folder.join("epee.fbx").is_file(), "{ran}");
    let picture = folder.join("preview.png");
    atelier::blender::command(port, "atelier_view", json!({"filepath": picture.to_string_lossy(), "width": 128, "height": 128}), wait).unwrap();
    assert!(picture.is_file());

    // Changed after, then the saved one opened again: the scene is the saved one.
    atelier::blender::command(port, "execute_code", json!({"code": "import bpy\nbpy.data.objects['Cube'].scale = (1, 1, 1)"}), wait).unwrap();
    atelier::blender::command(port, "atelier_open", json!({"filepath": folder.join("epee.blend").to_string_lossy()}), wait).unwrap();
    let cube = atelier::blender::command(port, "get_object_info", json!({"name": "Cube"}), wait).unwrap();
    assert!((cube["scale"][2].as_f64().unwrap() - 2.0).abs() < 1e-6, "{cube}");
    let more = atelier::blender::command(port, "execute_code", json!({"code": "import bpy\nprint(bpy.data.filepath)"}), wait).unwrap();
    assert!(more["result"].as_str().unwrap().contains("scene.blend"), "it goes on in the panel's scene, not the model: {more}");
    let _ = atelier::blender::command(port, "quit", json!({}), Duration::from_secs(10));
    let _ = child.wait();
    let _ = fs::remove_dir_all(&top);
}

/// The plan before `run_python` and `run_blender`: the real programs start at
/// low integrity, write in the folder marked for them, and nowhere else.
#[test]
#[ignore = "the real Python and Blender, without a window"]
fn the_real_python_and_blender_run_confined() {
    use atelier::confined;
    let top = std::env::temp_dir().join(format!("atelier-low-{}", random_id()));
    let art = top.join("project").join("art").join("3d");
    let outside = top.join("project").join("src");
    fs::create_dir_all(&outside).unwrap();
    confined::mark_low(&art).unwrap();
    let scratch = confined::scratch(&top.join("data")).unwrap();
    let temp = scratch.join("tmp").to_string_lossy().into_owned();
    let env = vec![("TEMP".to_owned(), temp.clone()), ("TMP".to_owned(), temp), ("PYTHONDONTWRITEBYTECODE".to_owned(), "1".to_owned())];

    let python = atelier::system::on_path("python").expect("Python on PATH");
    let script = top.join("try.py");
    fs::write(&script, format!(
        "import pathlib\npathlib.Path(r'{}').joinpath('ok.txt').write_text('yes')\ntry:\n    pathlib.Path(r'{}').joinpath('no.txt').write_text('no')\n    print('WROTE OUTSIDE')\nexcept OSError as e:\n    print('refused outside')\nprint('python done')\n",
        art.display(), outside.display())).unwrap();
    let ran = confined::run(&python, &[script.to_string_lossy().into_owned()], &top.join("project"), &env, &top.join("python.log"), Duration::from_secs(60)).unwrap();
    println!("python: {} {}", ran.code, ran.output);
    assert!(ran.output.contains("python done") && ran.output.contains("refused outside"), "{}", ran.output);
    assert!(art.join("ok.txt").is_file() && !outside.join("no.txt").exists());

    let blender = atelier::blender::find().expect("Blender installed");
    let model = art.join("cube.blend");
    let expr = format!("import bpy\nbpy.ops.mesh.primitive_cube_add()\nbpy.ops.wm.save_as_mainfile(filepath=r'{}')\nprint('blender done')", model.display());
    let started = Instant::now();
    let ran = confined::run(&blender, &["-b".to_owned(), "--factory-startup".to_owned(), "--python-expr".to_owned(), expr],
                            &top.join("project"), &env, &top.join("blender.log"), Duration::from_secs(120)).unwrap();
    println!("blender in {:?}: {} {}", started.elapsed(), ran.code, ran.output);
    assert!(ran.output.contains("blender done"), "{}", ran.output);
    assert!(model.is_file(), "saved in its folder");
    let _ = fs::remove_dir_all(&top);
}

/// The aesthetic mode's message with a picture: Claude Code gets the picture and the
/// words as one message, which its file then holds. One short message to the smallest
/// model. Started in ATELIER_REAL_FOLDER, which the player already trusted.
#[test]
#[ignore = "the real Claude Code, and a very little of the plan"]
fn a_picture_and_its_words_reach_the_real_claude_together() {
    use atelier::chat::{Conversation, Item};
    use atelier::terminal::{Spec, Terminal};
    let top = std::env::temp_dir().join(format!("atelier-send-{}", random_id()));
    let atelier = Atelier::new(Paths::under(&top), Options::default());
    let id = conversation_id();
    let argv = [std::env::var("ATELIER_REAL_CLAUDE").unwrap_or("claude".to_owned()).as_str(), "--model", "haiku", "--session-id", &id].map(str::to_owned).to_vec();
    let spec = Spec { title: "Send".to_owned(), argv, folder: std::env::var("ATELIER_REAL_FOLDER").unwrap().into(), env: Default::default(), kind: "claude".to_owned(),
                      task: None, model: String::new(), effort: String::new() };
    atelier::system::forget_parent_session();
    let terminal = Terminal::start(spec, Arc::new(|| {})).unwrap();
    let started = Instant::now();
    while terminal.prompt_box().is_none() {
        assert!(started.elapsed().as_secs() < 40, "no prompt, and a question about the folder is the player's to answer:\n{}", terminal.screen_text());
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::sleep(Duration::from_secs(1));
    // As big as a real screenshot: it takes Claude Code a moment.
    let shade = |i: usize| if i % 4 == 3 { 255 } else { (i / 7 % 251) as u8 };
    let shots: Vec<Vec<u8>> = [1600, 1200].iter().map(|width| atelier::view::png_from_rgba(*width, 900, &(0..width * 900 * 4).map(shade).collect::<Vec<_>>())).collect();
    let sending = Arc::new(std::sync::atomic::AtomicBool::new(false));
    atelier.send_with_images(&terminal, &shots.iter().map(Vec::as_slice).collect::<Vec<_>>(), "Reply with the single word ok.", sending.clone()).unwrap();
    let home = std::env::var("USERPROFILE").map(std::path::PathBuf::from).unwrap().join(".claude");
    let found = || {
        let file = fs::read_dir(home.join("projects")).ok()?.flatten().map(|f| f.path().join(format!("{id}.jsonl"))).find(|p| p.is_file())?;
        let mut conversation = Conversation::default();
        conversation.feed(&fs::read_to_string(&file).ok()?);
        conversation.items.iter().any(|i| matches!(i, Item::Said(_))).then_some((file, conversation.items))
    };
    let started = Instant::now();
    let answered = loop {
        if let Some(found) = found() {
            break Some(found);
        }
        if started.elapsed().as_secs() > 90 {
            break None;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    let screen = terminal.screen_text();
    terminal.close();
    let _ = fs::remove_dir_all(&top);
    let (file, items) = answered.unwrap_or_else(|| panic!("no answer:\n{screen}"));
    println!("[real] {:?} in {:?}", items, started.elapsed());
    let _ = fs::remove_file(file); // only this test's own conversation
    let Item::Pictures(pictures) = &items[0] else { panic!("{items:?}") };
    assert_eq!(pictures.len(), 2);
    assert_eq!(items[1], Item::Asked("Reply with the single word ok.".to_owned()));
}

/// What the plans are worth, from this PC's real conversations, written in a throwaway folder.
#[test]
#[ignore = "reads the real conversations and asks for the real limits, without spending any"]
fn the_real_plans_in_tokens() {
    use atelier::{antigravity, claude_info, quota, system::now};
    let top = std::env::temp_dir().join(format!("atelier-real-{}", random_id()));
    fs::create_dir_all(&top).unwrap();
    // Only read: neither the player's settings nor their conversations are touched.
    let real = Paths::standard();
    let config: Value = serde_json::from_str(&fs::read_to_string(real.data.join("config.json")).unwrap()).unwrap();
    let program = |name: &str| config[name].as_str().unwrap_or("").to_owned();
    let mut readings: Vec<_> = quota::claude_reading(&claude_info::usage(&program("claude"), &real.usage).unwrap(), now()).into_iter().collect();
    readings.extend(quota::antigravity_readings(&antigravity::usage(&program("antigravity"), &real.usage), now()));
    let mut ledger = quota::Ledger::default();
    for turn in 0..2 {
        let start = Instant::now();
        ledger.follow(&real.claude_home, &real.gemini_home, now());
        ledger.note(&top.join(quota::FILE), &readings, now()).unwrap();
        println!("reading {turn}: {:.2} s", start.elapsed().as_secs_f32());
    }
    println!("{}", fs::read_to_string(top.join(quota::FILE)).unwrap());
    fs::remove_dir_all(top).unwrap();
}

/// An id for a conversation of a test, to find its file and remove it.
fn conversation_id() -> String {
    let hex = format!("{}{}{}{}", random_id(), random_id(), random_id(), random_id()).chars().filter(char::is_ascii_hexdigit).chain("0".repeat(32).chars()).take(32).collect::<String>();
    format!("{}-{}-4{}-8{}-{}", &hex[..8], &hex[8..12], &hex[13..16], &hex[17..20], &hex[20..32])
}

/// What the real Claude Code predicts after an answer is read from its line. Two short
/// messages to the smallest model. Started in ATELIER_REAL_FOLDER, which the player already trusted.
#[test]
#[ignore = "the real Claude Code, and a very little of the plan"]
fn what_the_real_claude_predicts_is_read() {
    use atelier::terminal::{Spec, Terminal};
    let id = conversation_id();
    let top = std::env::temp_dir().join(format!("atelier-predicts-{}", random_id()));
    let atelier = Atelier::new(Paths::under(&top), Options::default());
    let argv = [std::env::var("ATELIER_REAL_CLAUDE").unwrap_or("claude".to_owned()).as_str(), "--model", "haiku", "--session-id", &id].map(str::to_owned).to_vec();
    let spec = Spec { title: "Predicts".to_owned(), argv, folder: std::env::var("ATELIER_REAL_FOLDER").unwrap().into(), env: Default::default(), kind: "claude".to_owned(),
                      task: None, model: String::new(), effort: String::new() };
    atelier::system::forget_parent_session();
    let terminal = Terminal::start(spec, Arc::new(|| {})).unwrap();
    let wait = |seconds: u64, check: &dyn Fn() -> bool| {
        let started = Instant::now();
        while started.elapsed().as_secs() < seconds {
            if check() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    };
    assert!(wait(40, &|| terminal.prompt_box().is_some()), "no prompt:\n{}", terminal.screen_text());
    std::thread::sleep(Duration::from_secs(1));
    println!("[real] at the start: {:?}\n{}", terminal.suggestion(), terminal.screen_text());
    assert_eq!(terminal.suggestion(), None, "how to start is no prediction");
    // Claude Code predicts from the second answer on.
    for (message, seconds) in [("Propose en une phrase un plan en deux étapes pour ranger un bureau, sans outil, et demande si tu détailles l'étape 1.", 12), ("Oui, détaille l'étape 1 en une phrase, puis demande si tu passes à l'étape 2.", 45)] {
        atelier.send_text(&terminal, message);
        let predicted = wait(seconds, &|| terminal.suggestion().is_some());
        println!("[real] {predicted} {:?}\n{}", terminal.suggestion(), terminal.screen_text());
    }
    let last = terminal.suggestion();
    // Taken and sent, it counts as used: left unused too many times in a row, Claude Code predicts less.
    let unused = || -> Option<i64> {
        let file = std::env::var("USERPROFILE").map(std::path::PathBuf::from).ok()?.join(".claude.json");
        serde_json::from_str::<Value>(&fs::read_to_string(file).ok()?).ok()?["promptSuggestionUnusedStreak"].as_i64()
    };
    let before = unused();
    if let Some(words) = &last {
        atelier.send_text(&terminal, words);
        std::thread::sleep(Duration::from_secs(6));
    }
    println!("[real] unused in a row: {before:?}, then {:?}\n{}", unused(), terminal.screen_text());
    terminal.close();
    let _ = fs::remove_dir_all(&top);
    let home = std::env::var("USERPROFILE").map(std::path::PathBuf::from).unwrap().join(".claude");
    for folder in fs::read_dir(home.join("projects")).unwrap().flatten() {
        let _ = fs::remove_file(folder.path().join(format!("{id}.jsonl"))); // only this test's own conversation
    }
    assert!(last.is_some(), "nothing predicted");
}

/// A question with choices, of the real Claude Code: read whole from its screen, answered
/// in the player's own words, then with a choice. Two short messages to the smallest model.
#[test]
#[ignore = "the real Claude Code, and a very little of the plan"]
fn a_question_of_the_real_claude_is_read_and_answered() {
    use atelier::terminal::{Size, Spec, Terminal};
    let id = conversation_id();
    let top = std::env::temp_dir().join(format!("atelier-asks-{}", random_id()));
    let atelier = Atelier::new(Paths::under(&top), Options::default());
    let argv = [std::env::var("ATELIER_REAL_CLAUDE").unwrap_or("claude".to_owned()).as_str(), "--model", "haiku", "--session-id", &id].map(str::to_owned).to_vec();
    let spec = Spec { title: "Asks".to_owned(), argv, folder: std::env::var("ATELIER_REAL_FOLDER").unwrap().into(), env: Default::default(), kind: "claude".to_owned(),
                      task: None, model: String::new(), effort: String::new() };
    atelier::system::forget_parent_session();
    let terminal = Terminal::start(spec, Arc::new(|| {})).unwrap();
    terminal.resize(Size { columns: 90, lines: 40 }, (8, 16));
    let wait = |seconds: u64, check: &dyn Fn() -> bool| {
        let started = Instant::now();
        while started.elapsed().as_secs() < seconds {
            if check() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    };
    assert!(wait(40, &|| terminal.prompt_box().is_some()), "no prompt:\n{}", terminal.screen_text());
    std::thread::sleep(Duration::from_secs(1));
    atelier.send_text(&terminal, "Appelle tout de suite l'outil AskUserQuestion, une seule fois, avec trois questions. 1) question « Ouvre la maquette et clique sur les petites équipes pour voir l'échange. Quelle présentation veux-tu pour les équipes à part ? », header « Équipes », options « Vignettes en bas » (description « Une petite carte par équipe, sous la discussion, avec son signe d'état, son nom et son dernier message ») et « Colonne à droite » (description « Les équipes restent visibles »). 2) question « Quelle couleur ? », header « Couleur », options « Rouge » (« Vif ») et « Vert » (« Calme »). 3) question « Quels sons ? », header « Sons », multiSelect true, options « Cloche » (« Aigu ») et « Tambour » (« Grave »). Ensuite réponds seulement avec mes réponses.");
    println!("[real] asked: {}", wait(60, &|| atelier::chat::menu(&terminal.screen_text()).is_some_and(|menu| menu.free.is_some())));
    let show = |what: &str| { std::thread::sleep(Duration::from_millis(1500)); println!("[real] ===== {what}\n{}\n{:?}", terminal.screen_text(), atelier::chat::menu(&terminal.screen_text())); };
    show("first");
    let home = std::env::var("USERPROFILE").map(std::path::PathBuf::from).unwrap().join(".claude");
    for folder in fs::read_dir(home.join("projects")).unwrap().flatten() {
        if let Ok(text) = fs::read_to_string(folder.path().join(format!("{id}.jsonl"))) {
            println!("[real] written while it waits: {}", text.contains("\"name\":\"AskUserQuestion\""));
        }
    }
    let menu = || atelier::chat::menu(&terminal.screen_text()).unwrap_or_default();
    let lost = Arc::new(std::sync::Mutex::new(None));
    // Digits left in the free line, as a number pressed there leaves them: a choice still goes, and an answer replaces them.
    terminal.write(b"3".to_vec());
    std::thread::sleep(Duration::from_millis(500));
    terminal.write(b"44".to_vec());
    show("left there");
    atelier.answer_freely(&terminal, &menu(), "Une fiche 1 par équipe", lost.clone());
    show("answered freely");
    terminal.write(b"3".to_vec());
    std::thread::sleep(Duration::from_millis(500));
    terminal.write(b"44".to_vec());
    std::thread::sleep(Duration::from_millis(500));
    atelier.choose(&terminal, &menu(), 1);
    show("chosen from the free line");
    atelier.choose(&terminal, &menu(), 0);
    show("one ticked");
    if std::env::var("ATELIER_REAL_GO_ON").is_ok() {
        atelier.go_on(&terminal);
    } else {
        atelier.answer_freely(&terminal, &menu(), "Une flûte", lost.clone());
    }
    show("review");
    assert_eq!(*lost.lock().unwrap(), None);
    atelier.choose(&terminal, &menu(), 0);
    std::thread::sleep(Duration::from_secs(8));
    show("end");
    terminal.close();
    let _ = fs::remove_dir_all(&top);
    for folder in fs::read_dir(home.join("projects")).unwrap().flatten() {
        let _ = fs::remove_file(folder.path().join(format!("{id}.jsonl"))); // only this test's own conversation
    }
}

/// The question about a new folder, as the real programs draw it, and what the chat reads of it.
/// No message is sent. Claude Code has a settings folder of its own, thrown away.
#[test]
#[ignore = "the real Claude Code"]
fn the_trust_question_of_a_new_folder_is_read() {
    use atelier::terminal::{Size, Spec, Terminal};
    let top = std::env::temp_dir().join(format!("atelier-trust-{}", random_id()));
    let (home, folder) = (top.join("home"), top.join("new"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&folder).unwrap();
    fs::write(home.join(".claude.json"), r#"{"hasCompletedOnboarding": true, "theme": "dark"}"#).unwrap();
    let claude = std::env::var("ATELIER_REAL_CLAUDE").unwrap_or("claude".to_owned());
    let env = [("CLAUDE_CONFIG_DIR".to_owned(), home.to_string_lossy().into_owned())].into_iter().collect();
    let spec = Spec { title: "Trust".to_owned(), argv: vec![claude], folder, env, kind: "claude".to_owned(),
                      task: None, model: String::new(), effort: String::new() };
    atelier::system::forget_parent_session();
    let terminal = Terminal::start(spec, Arc::new(|| {})).unwrap();
    for columns in [120, 60] {
        terminal.resize(Size { columns, lines: 40 }, (8, 16));
        std::thread::sleep(Duration::from_secs(6));
        let screen = terminal.screen_text();
        let menu = atelier::chat::menu(&screen).unwrap_or_else(|| panic!("not read:\n{screen}"));
        println!("[real] {columns}: {menu:?}");
        assert!(menu.trust() && menu.options.len() == 2, "{screen}");
    }
    // Yes, in this thrown away folder: it goes on, past the question.
    let atelier = Atelier::new(Paths::under(&top.join("atelier")), Options::default());
    let menu = atelier::chat::menu(&terminal.screen_text()).unwrap();
    let yes = menu.options.iter().position(|choice| choice.words.starts_with("Yes")).unwrap();
    atelier.choose(&terminal, &menu, yes);
    std::thread::sleep(Duration::from_secs(5));
    let (screen, alive) = (terminal.screen_text(), terminal.alive());
    terminal.close();
    atelier.shutdown();
    println!("[real] after:\n{}", screen.trim_end());
    let _ = fs::remove_dir_all(&top);
    assert!(alive && !screen.contains("Trust this folder?"), "{screen}");
}
