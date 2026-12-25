//! The project card: the branch, Rojo, Studio and the tests.
//!
//! Rojo started from here is the Atelier's own: it stops with the Atelier. A
//! Rojo started elsewhere (a terminal) still shows as running, and is left alone.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::http::get_ok;
use crate::system::{git_value, home, now, on_path, quiet, tail};

const OUTPUT_LIMIT: usize = 60_000; // characters of a test run kept to read later
const TEST_LIMIT: f64 = 1800.0;
pub const ROJO_PORT: u16 = 34872;

pub type Check = Arc<dyn Fn() -> bool + Send + Sync>;

pub fn rojo_answers() -> bool {
    get_ok(&format!("http://127.0.0.1:{ROJO_PORT}/api/rojo"), Duration::from_secs(1))
}

pub fn studio_open() -> bool {
    quiet("tasklist")
        .args(["/FI", "IMAGENAME eq RobloxStudioBeta.exe", "/NH"])
        .output()
        .map(|done| String::from_utf8_lossy(&done.stdout).contains("RobloxStudioBeta.exe"))
        .unwrap_or(false)
}

/// The line shown for a test run: the suite's own count when it prints one
/// ("headless: 246526 passed, 0 failed").
pub fn summarise(output: &str) -> String {
    let count = output.lines().rev().find_map(|line| {
        let at = line.rfind(" passed, ")?;
        let passed = line[..at].rsplit(|c: char| !c.is_ascii_digit()).next()?;
        let rest = &line[at + " passed, ".len()..];
        let failed = rest.strip_suffix(" failed").or_else(|| rest.split_once(" failed").map(|(n, _)| n))?;
        (!passed.is_empty() && !failed.is_empty() && failed.chars().all(|c| c.is_ascii_digit())).then(|| (passed.to_owned(), failed.to_owned()))
    });
    if let Some((passed, failed)) = count {
        let digits: Vec<char> = passed.parse::<u64>().unwrap_or(0).to_string().chars().collect();
        let mut grouped = String::new();
        for (index, digit) in digits.iter().enumerate() {
            if index > 0 && (digits.len() - index) % 3 == 0 {
                grouped.push(' ');
            }
            grouped.push(*digit);
        }
        return format!("{grouped} ok, {failed} en échec");
    }
    output.lines().rev().find(|line| !line.trim().is_empty()).map(|line| crate::system::head(line, 120).to_owned()).unwrap_or_default()
}

#[derive(Clone)]
pub struct TestRun {
    pub state: String, // running, passed, failed
    pub started: f64,
    pub seconds: f64,
    pub summary: String,
    pub output: String,
}

impl TestRun {
    pub fn view(&self) -> Value {
        json!({"state": self.state, "started": self.started, "seconds": self.seconds, "summary": self.summary})
    }
}

pub struct Projects {
    data: PathBuf,
    rojo: Mutex<HashMap<String, Child>>,
    tests: Arc<Mutex<HashMap<String, TestRun>>>,
    rojo_answers: Check,
    studio_open: Check,
    studio: Mutex<(f64, bool)>, // tasklist is slow to ask every second
}

impl Projects {
    pub fn new(data: &Path, rojo_answers: Check, studio_open: Check) -> Self {
        Self {
            data: data.to_path_buf(),
            rojo: Mutex::new(HashMap::new()),
            tests: Arc::new(Mutex::new(HashMap::new())),
            rojo_answers,
            studio_open,
            studio: Mutex::new((0.0, false)),
        }
    }

    pub fn studio(&self) -> bool {
        let mut studio = self.studio.lock().unwrap();
        if now() - studio.0 > 5.0 {
            *studio = (now(), (self.studio_open)());
        }
        studio.1
    }

    pub fn start_rojo(&self, name: &str, settings: &Value) -> Result<(), String> {
        let command = command_of(settings.get("serve"));
        let Some((program, args)) = command.split_first() else { return Err(format!("no Rojo for {name}")) };
        if self.rojo_running(name) {
            return Ok(());
        }
        // Rokit puts Rojo in the profile; a window started from the taskbar
        // may not have that folder on its PATH.
        let rokit = home().join(".rokit").join("bin").join(format!("{program}.exe"));
        let program = on_path(program).or_else(|| rokit.is_file().then_some(rokit)).unwrap_or_else(|| PathBuf::from(program));
        fs::create_dir_all(&self.data).map_err(|e| e.to_string())?;
        let log = fs::OpenOptions::new().create(true).append(true).open(self.data.join("rojo.log")).map_err(|e| e.to_string())?;
        let log_err = log.try_clone().map_err(|e| e.to_string())?;
        let child = quiet(program)
            .args(args)
            .current_dir(settings.get("path").and_then(Value::as_str).unwrap_or("."))
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(log_err)
            .spawn()
            .map_err(|error| format!("Rojo did not start: {error}"))?;
        self.rojo.lock().unwrap().insert(name.to_owned(), child);
        Ok(())
    }

    pub fn stop_rojo(&self, name: &str) {
        if let Some(mut child) = self.rojo.lock().unwrap().remove(name) {
            // With what it started: the Rojo of Rokit is a program that runs the real one.
            if matches!(child.try_wait(), Ok(None)) {
                let _ = quiet("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).output();
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn stop_all(&self) {
        let names: Vec<String> = self.rojo.lock().unwrap().keys().cloned().collect();
        for name in names {
            self.stop_rojo(&name);
        }
    }

    /// The project whose Rojo the Ai-telier runs, if any: there is room for one at a time.
    pub fn rojo_serving(&self) -> Option<String> {
        self.rojo.lock().unwrap().iter_mut().find_map(|(name, child)| matches!(child.try_wait(), Ok(None)).then(|| name.clone()))
    }

    /// Rojo was started here and stopped without being asked to: its last words, told once.
    pub fn rojo_gone(&self, name: &str) -> Option<String> {
        let mut all = self.rojo.lock().unwrap();
        if !matches!(all.get_mut(name)?.try_wait(), Ok(Some(_))) {
            return None;
        }
        all.remove(name);
        let log = fs::read(self.data.join("rojo.log")).unwrap_or_default();
        let log = String::from_utf8_lossy(&log[log.len().saturating_sub(2000)..]).into_owned();
        Some(log.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or("").chars().take(200).collect())
    }

    /// Whether the Rojo serving this project is the one the Ai-telier started.
    pub fn rojo_ours(&self, name: &str) -> bool {
        self.ours(name)
    }

    fn ours(&self, name: &str) -> bool {
        self.rojo.lock().unwrap().get_mut(name).is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    pub fn rojo_running(&self, name: &str) -> bool {
        self.ours(name) || (self.rojo_answers)()
    }

    /// Runs a test command in the background, once at a time per key (a
    /// project, or a task's copy).
    pub fn run_tests_at(&self, key: &str, path: &Path, command: Vec<String>) {
        let mut tests = self.tests.lock().unwrap();
        if tests.get(key).is_some_and(|run| run.state == "running") {
            return;
        }
        let started = now();
        tests.insert(key.to_owned(), TestRun { state: "running".to_owned(), started, seconds: 0.0, summary: String::new(), output: String::new() });
        let (tests, key, path) = (self.tests.clone(), key.to_owned(), path.to_path_buf());
        std::thread::spawn(move || {
            let (output, ok) = run_command(&path, &command);
            let run = TestRun {
                state: if ok { "passed" } else { "failed" }.to_owned(),
                started,
                seconds: ((now() - started) * 10.0).round() / 10.0,
                summary: summarise(&output),
                output: tail(&output, OUTPUT_LIMIT).to_owned(),
            };
            tests.lock().unwrap().insert(key, run);
        });
    }

    pub fn run_view(&self, key: &str) -> Value {
        self.tests.lock().unwrap().get(key).map(TestRun::view).unwrap_or(Value::Null)
    }

    pub fn output_of(&self, key: &str) -> String {
        self.tests.lock().unwrap().get(key).map(|run| run.output.clone()).unwrap_or_default()
    }

    pub fn view(&self, name: &str, settings: &Value) -> Value {
        let path = settings.get("path").and_then(Value::as_str).unwrap_or("");
        let folder = Path::new(path);
        let changes = git_value(&["status", "--porcelain"], folder);
        let serve = !command_of(settings.get("serve")).is_empty();
        json!({
            "name": name,
            "path": path,
            "roblox": serve,
            "branch": git_value(&["branch", "--show-current"], folder),
            "changes": changes.lines().count(),
            "rojo": {"available": serve, "running": self.rojo_running(name), "ours": self.ours(name)},
            "studio": self.studio(),
            "tests": self.run_view(name),
        })
    }
}

impl Drop for Projects {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// A command in config.json: a list, or one string to split on spaces.
pub fn command_of(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        Some(Value::String(text)) => text.split_whitespace().map(str::to_owned).collect(),
        _ => Vec::new(),
    }
}

/// (output, passed). Never lets a stuck suite run for ever.
fn run_command(path: &Path, command: &[String]) -> (String, bool) {
    let Some((program, args)) = command.split_first() else { return (String::new(), false) };
    let program = if program == "bash" { crate::system::git_bash().unwrap_or_else(|| PathBuf::from("bash")) } else { PathBuf::from(program) };
    let mut child = match quiet(program).args(args).current_dir(path).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(error) => return (error.to_string(), false),
    };
    let pid = child.id();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let read = |stream: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut stream) = stream {
                let _ = stream.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let out = read(stdout.map(|s| Box::new(s) as _));
    let err = read(stderr.map(|s| Box::new(s) as _));
    std::thread::spawn(move || {
        let _ = done_tx.send(child.wait().map(|status| status.success()).unwrap_or(false));
    });
    let ok = match done_rx.recv_timeout(Duration::from_secs_f64(TEST_LIMIT)) {
        Ok(ok) => ok,
        Err(_) => {
            let _ = quiet("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).output();
            false
        }
    };
    let mut output = out.join().unwrap_or_default();
    output.push_str(&err.join().unwrap_or_default());
    (output, ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for_end(projects: &Projects, key: &str) -> TestRun {
        for _ in 0..600 {
            let run = projects.tests.lock().unwrap().get(key).cloned().unwrap();
            if run.state != "running" {
                return run;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the tests never ended");
    }

    fn projects(rojo: bool) -> (Projects, PathBuf) {
        let top = std::env::temp_dir().join(format!("atelier-projects-{}", crate::system::random_id()));
        fs::create_dir_all(&top).unwrap();
        (Projects::new(&top, Arc::new(move || rojo), Arc::new(|| false)), top)
    }

    #[test]
    fn tests_run_and_report_their_count() {
        let (projects, top) = projects(false);
        let command = vec!["bash".to_owned(), "-c".to_owned(), "echo 'headless: 246526 passed, 0 failed'".to_owned()];
        projects.run_tests_at("Game", &top, command);
        let run = wait_for_end(&projects, "Game");
        assert_eq!((run.state.as_str(), run.summary.as_str()), ("passed", "246 526 ok, 0 en échec"));
        assert!(run.output.contains("246526"));
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn failing_tests_say_so() {
        let (projects, top) = projects(false);
        let command = vec!["bash".to_owned(), "-c".to_owned(), "echo 'x: 3 passed, 2 failed'; exit 1".to_owned()];
        projects.run_tests_at("Game", &top, command);
        let run = wait_for_end(&projects, "Game");
        assert_eq!((run.state.as_str(), run.summary.as_str()), ("failed", "3 ok, 2 en échec"));
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn a_program_that_does_not_exist_is_a_failure() {
        let (projects, top) = projects(false);
        projects.run_tests_at("Game", &top, vec!["no-such-program-here".to_owned()]);
        assert_eq!(wait_for_end(&projects, "Game").state, "failed");
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn a_summary_without_a_count() {
        assert_eq!(summarise("first\nlast line\n\n"), "last line");
        assert_eq!(summarise(""), "");
        assert_eq!(summarise("a: 1 passed, 0 failed\nb: 2 passed, 1 failed\nBuilt"), "2 ok, 1 en échec", "the last count");
    }

    #[test]
    fn rojo_starts_and_stops_with_the_atelier() {
        let (projects, top) = projects(false);
        let settings = json!({"path": top.to_string_lossy(), "serve": ["cmd.exe", "/c", "ping -n 30 127.0.0.1"]});
        assert!(!projects.rojo_running("Game"));
        projects.start_rojo("Game", &settings).unwrap();
        assert!(projects.rojo_running("Game") && projects.ours("Game"));
        projects.stop_rojo("Game");
        assert!(!projects.rojo_running("Game"));
        assert!(projects.start_rojo("Game", &json!({"path": "."})).is_err(), "no Rojo for this project");
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn a_rojo_started_elsewhere_is_left_alone() {
        let (projects, top) = projects(true);
        let settings = json!({"path": top.to_string_lossy(), "serve": ["no-such-program"]});
        projects.start_rojo("Game", &settings).unwrap();
        assert!(projects.rojo_running("Game"));
        assert!(!projects.ours("Game"), "already running: nothing started");
        fs::remove_dir_all(top).unwrap();
    }
}
