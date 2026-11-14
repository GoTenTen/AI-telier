//! What the app does as it opens, in a process of its own: its monitor runs until the end.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use atelier::atelier::{Atelier, Options};
use atelier::config::{self, Paths};
use serde_json::json;

fn fake_cli() -> PathBuf {
    let test_exe = std::env::current_exe().unwrap();
    test_exe.parent().unwrap().parent().unwrap().join("examples").join("fake_cli.exe")
}

#[test]
fn opening_the_app_updates_antigravity_once_with_its_own_updater_off() {
    let top = std::env::temp_dir().join(format!("atelier-startup-{}", std::process::id()));
    let paths = Paths::under(&top.join("home"));
    config::write(&paths.data.join("config.json"), &json!({"projects": {}, "claude": "C:/nowhere/claude.exe", "antigravity": fake_cli().to_string_lossy(), "blender": "C:/nowhere/blender.exe"})).unwrap();
    let log = top.join("cli.jsonl");
    // SAFETY: the only test in this process, before any thread starts.
    unsafe { std::env::set_var("FAKE_CLI_LOG", &log) };
    atelier::system::keep_updaters_quiet();
    let options = Options {
        opencode: Some(vec!["no-opencode-here".to_owned()]),
        helper: Some(Arc::new(|_: &str| Ok(String::new()))),
        rojo_answers: Arc::new(|| false),
        studio_open: Arc::new(|| false),
        exe: PathBuf::from(r"C:\fake\Ai-telier.exe"),
        mission_settings: None,
        sound: Arc::new(|_, _| {}),
        clipboard: Arc::new(atelier::view::Copied::default),
        microphone: Arc::new(|_, _| Ok(())),
        blender_port: std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(),
        titler: Some(std::sync::Arc::new(|_: &str| Err("no titles in tests".to_owned()))),
    };
    let atelier = Atelier::new(paths, options);
    assert!(atelier.agy_update_state().is_null(), "nothing before the app opens");
    atelier.start_monitor();
    let started = Instant::now();
    while atelier.agy_update_state()["ok"] != true {
        assert!(started.elapsed() < Duration::from_secs(20), "never updated: {}", atelier.agy_update_state());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(atelier.agy_update_state()["said"], "You are already on the latest version.");
    // A few rounds of the monitor later, still the one update.
    std::thread::sleep(Duration::from_secs(5));
    let updates = fs::read_to_string(top.join("cli.jsonl.updates")).unwrap();
    assert_eq!(updates.lines().collect::<Vec<_>>(), vec!["true"], "once, and agy's own updater off");
    atelier.shutdown();
    let _ = fs::remove_dir_all(&top);
}
