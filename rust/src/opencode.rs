//! One local agent: OpenCode working on one task in its own git working copy,
//! talking to the local model.
//!
//! OpenCode does the agent's work (its tools, its prompts, summing up a long
//! conversation). This module starts it, turns its JSON events into the
//! agent's log, and watches it: a small model that goes round in circles is
//! paused, one short question goes to Claude, and the answer is handed back
//! to the same OpenCode session.
//!
//!     stuck  = the same test failure twice in a row
//!            | the same file read three times with nothing written between
//!            | nothing written for QUIET seconds
//!            | the model itself ends with a line "HELP: <question>"

use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::system::{BELOW_NORMAL, NO_WINDOW, git, head, now, quiet, tail};

pub const QUIET: f64 = 7.0 * 60.0;
pub const MAX_HELPS: u32 = 3;
const READS_BEFORE_STUCK: u32 = 3;
const TEXT_LIMIT: usize = 1500;

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;
pub type Helper = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;
pub type OnChange = Arc<dyn Fn(&Agent) + Send + Sync>;

/// The ways an agent may write the test command: as given, and without a
/// leading `bash` (the model often runs `./tools/test.sh` directly).
pub fn test_forms(command: &str) -> BTreeSet<String> {
    let command = command.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut forms = BTreeSet::new();
    if command.is_empty() {
        return forms;
    }
    if let Some(rest) = command.strip_prefix("bash ") {
        forms.insert(rest.to_owned());
    }
    forms.insert(command);
    forms
}

fn has_word(text: &str, word: &str) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(is_word) && !text[at + word.len()..].chars().next().is_some_and(is_word)
    })
}

fn failing_line(line: &str) -> bool {
    let lower = line.to_lowercase();
    lower.contains("[fail]") || has_word(&lower, "fail") || has_word(&lower, "failed") || has_word(&lower, "error")
}

/// The failing lines of a test run, or "" when nothing failed. Temporary file
/// names change on every run: they must not make two runs look different.
pub fn failure_signature(output: &str) -> String {
    let mut lines = BTreeSet::new();
    for line in output.lines().filter(|line| failing_line(line)) {
        if has_word(line, "0 failed") {
            continue;
        }
        let clean: Vec<String> = line
            .split_whitespace()
            .map(|token| if token.contains("\\Temp\\") || token.contains("/Temp/") { "<tmp>".to_owned() } else { token.to_owned() })
            .collect();
        lines.insert(clean.join(" "));
    }
    lines.into_iter().collect::<Vec<_>>().join("\n")
}

fn asked_for_help(text: &str) -> Option<String> {
    text.lines()
        .filter_map(|line| line.trim_start().strip_prefix("HELP:").map(str::trim).filter(|q| !q.is_empty()))
        .last()
        .map(str::to_owned)
}

/// Reads the agent's tool calls and says when it is going round in circles.
pub struct Watch {
    tests: BTreeSet<String>,
    quiet: f64,
    clock: Clock,
    reads: HashMap<String, u32>,
    last_failure: String,
    last_write: f64,
}

impl Watch {
    pub fn new(test_command: &str, quiet: f64, clock: Clock) -> Self {
        let last_write = clock();
        Self { tests: test_forms(test_command), quiet, clock, reads: HashMap::new(), last_failure: String::new(), last_write }
    }

    pub fn reset(&mut self) {
        self.reads.clear();
        self.last_failure.clear();
        self.last_write = (self.clock)();
    }

    pub fn is_test(&self, args: &Value) -> bool {
        let command = args.get("command").and_then(Value::as_str).unwrap_or("");
        self.tests.contains(&command.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    /// A finished tool call; returns why the agent is stuck, or None.
    pub fn tool(&mut self, name: &str, args: &Value, output: &str) -> Option<String> {
        if matches!(name, "write" | "edit" | "patch" | "multiedit") {
            self.reads.clear();
            self.last_write = (self.clock)();
            return None;
        }
        if name == "read" {
            let path = args.get("filePath").and_then(Value::as_str).unwrap_or("");
            let count = self.reads.entry(path.to_lowercase()).or_insert(0);
            *count += 1;
            if *count >= READS_BEFORE_STUCK {
                let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
                return Some(format!("it read {file} {count} times without changing anything"));
            }
            return None;
        }
        if name == "bash" && self.is_test(args) {
            let failure = failure_signature(output);
            let again = !failure.is_empty() && failure == self.last_failure;
            self.last_failure = failure;
            if again {
                return Some("the same tests failed twice in a row".to_owned());
            }
        }
        None
    }

    pub fn idle(&self) -> Option<String> {
        ((self.clock)() - self.last_write >= self.quiet)
            .then(|| format!("it wrote nothing for {} minutes", (self.quiet / 60.0).round() as i64))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub kind: String,
    pub text: String,
    pub at: f64,
}

#[derive(Default)]
struct Progress {
    status: String,
    summary: String,
    events: Vec<Event>,
    tokens: u64,
    seconds: f64,
    steps: u64,
    helps: u32,
    started: Option<f64>,
    finished: Option<f64>,
    session: Option<String>,
    last_text: String,
    last_tests: String,
    step_started: Option<f64>,
    stuck: Option<String>,
}

pub struct AgentSetup {
    pub ident: String,
    pub task: String,
    pub root: PathBuf,
    pub test_command: Option<String>,
    pub command: Vec<String>,
    pub env: HashMap<String, String>,
    pub model: String,
    pub helper: Option<Helper>,
    pub on_change: Option<OnChange>,
    pub limit: f64,
    pub max_helps: u32,
    pub quiet: f64,
    pub project: String,
    pub parent: Option<String>,
    pub title: String,
    /// The commit it started from: its changes are counted from there.
    pub base: String,
    /// The branch it started from, where "Fusionner" puts its work; empty
    /// for a task's agent, which that task reviews and merges itself.
    pub base_branch: String,
}

/// Works on one task until OpenCode ends, the time runs out, or it is stopped.
pub struct Agent {
    pub setup: AgentSetup,
    progress: Mutex<Progress>,
    watch: Mutex<Watch>,
    pid: AtomicU32,
    stop: AtomicBool,
}

impl Agent {
    pub fn new(setup: AgentSetup) -> Arc<Self> {
        let clock: Clock = Arc::new(now);
        let watch = Watch::new(setup.test_command.as_deref().unwrap_or(""), setup.quiet, clock);
        Arc::new(Self {
            setup,
            progress: Mutex::new(Progress { status: "queued".to_owned(), ..Default::default() }),
            watch: Mutex::new(watch),
            pid: AtomicU32::new(0),
            stop: AtomicBool::new(false),
        })
    }

    pub fn status(&self) -> String {
        self.progress.lock().unwrap().status.clone()
    }

    pub fn working(&self) -> bool {
        matches!(self.status().as_str(), "queued" | "running")
    }

    pub fn summary(&self) -> String {
        self.progress.lock().unwrap().summary.clone()
    }

    pub fn events(&self) -> Vec<Event> {
        self.progress.lock().unwrap().events.clone()
    }

    pub fn speed(&self) -> f64 {
        let p = self.progress.lock().unwrap();
        if p.seconds > 0.0 { p.tokens as f64 / p.seconds } else { 0.0 }
    }

    pub fn elapsed(&self) -> f64 {
        let p = self.progress.lock().unwrap();
        p.started.map(|start| p.finished.unwrap_or_else(now) - start).unwrap_or(0.0)
    }

    pub fn view(&self) -> Value {
        let (speed, elapsed) = (self.speed(), self.elapsed());
        let p = self.progress.lock().unwrap();
        json!({"id": self.setup.ident, "task": self.setup.task, "status": p.status, "summary": p.summary,
               "steps": p.steps, "tokens": p.tokens, "speed": (speed * 10.0).round() / 10.0,
               "events": p.events.len(), "limit": (self.setup.limit / 60.0).round() as i64, "helps": p.helps,
               "max_helps": self.setup.max_helps, "elapsed": elapsed.round() as i64,
               "project": self.setup.project, "parent": self.setup.parent, "title": self.setup.title})
    }

    pub fn events_json(&self) -> Value {
        let p = self.progress.lock().unwrap();
        Value::Array(p.events.iter().enumerate()
            .map(|(n, e)| json!({"n": n, "kind": e.kind, "text": e.text, "at": e.at}))
            .collect())
    }

    fn event(&self, kind: &str, text: &str) {
        self.progress.lock().unwrap().events.push(Event { kind: kind.to_owned(), text: text.to_owned(), at: now() });
        if let Some(on_change) = &self.setup.on_change {
            on_change(self);
        }
    }

    fn set_status(&self, status: &str) {
        self.progress.lock().unwrap().status = status.to_owned();
    }

    /// A line in its log, from outside (its commit failed).
    pub fn note(&self, text: &str) {
        self.event("status", text);
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.kill();
    }

    fn kill(&self) {
        let pid = self.pid.load(Ordering::SeqCst);
        if pid != 0 {
            // OpenCode starts helpers of its own: the whole tree goes.
            let _ = quiet("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).output();
        }
    }

    pub fn run(self: &Arc<Self>) {
        if let Err(error) = self.work() {
            self.set_status("failed");
            self.event("status", &format!("failed: {error}"));
        }
        self.kill();
        self.progress.lock().unwrap().finished = Some(now());
    }

    fn work(self: &Arc<Self>) -> Result<(), String> {
        if self.stop.load(Ordering::SeqCst) {
            self.set_status("stopped");
            self.event("status", "stopped");
            return Ok(());
        }
        {
            let mut p = self.progress.lock().unwrap();
            p.status = "running".to_owned();
            p.started = Some(now());
        }
        self.watch.lock().unwrap().reset(); // waiting in the queue is not being stuck
        self.event("status", "started");
        let mut message = self.setup.task.clone();
        loop {
            let code = self.session(&message)?;
            if self.stop.load(Ordering::SeqCst) {
                self.set_status("stopped");
                self.event("status", "stopped");
                return Ok(());
            }
            if self.elapsed() >= self.setup.limit {
                return Err(format!("no result after {} minutes", (self.setup.limit / 60.0).round() as i64));
            }
            let (stuck, last_text, helps) = {
                let p = self.progress.lock().unwrap();
                (p.stuck.clone(), p.last_text.clone(), p.helps)
            };
            let reason = stuck.or_else(|| asked_for_help(&last_text).map(|asked| format!("it asked: {asked}")));
            let Some(reason) = reason else {
                if code != 0 {
                    return Err(format!("OpenCode stopped with code {code}"));
                }
                let summary = tail(last_text.trim(), 600);
                let summary = if summary.is_empty() { "(no summary)" } else { summary }.to_owned();
                {
                    let mut p = self.progress.lock().unwrap();
                    p.summary = summary.clone();
                    p.status = "done".to_owned();
                }
                self.event("status", &format!("done: {summary}"));
                return Ok(());
            };
            if helps >= self.setup.max_helps || self.setup.helper.is_none() {
                return Err(format!("stuck ({reason}) and no help left"));
            }
            message = self.ask(&reason)?;
            self.watch.lock().unwrap().reset();
        }
    }

    /// One OpenCode run, to its end or until it is found stuck.
    fn session(self: &Arc<Self>, message: &str) -> Result<i32, String> {
        self.progress.lock().unwrap().stuck = None;
        let (program, fixed) = self.setup.command.split_first().ok_or("no OpenCode")?;
        let mut command = Command::new(program);
        command.args(fixed).args(["run", "--model", &self.setup.model, "--format", "json"]);
        if let Some(session) = self.progress.lock().unwrap().session.clone() {
            command.args(["--session", &session]);
        }
        command
            .arg(message)
            .current_dir(&self.setup.root)
            .env_clear()
            .envs(&self.setup.env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(NO_WINDOW | BELOW_NORMAL);
        let mut child = command.spawn().map_err(|error| format!("OpenCode did not start: {error}"))?;
        self.pid.store(child.id(), Ordering::SeqCst);
        let (lines_out, lines) = mpsc::channel();
        let pump = |stream: Box<dyn Read + Send>, lines_out: mpsc::Sender<String>| {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let mut bytes = Vec::new();
                while matches!(reader.read_until(b'\n', &mut bytes), Ok(n) if n > 0) {
                    if lines_out.send(String::from_utf8_lossy(&bytes).into_owned()).is_err() {
                        break;
                    }
                    bytes.clear();
                }
            });
        };
        pump(Box::new(child.stdout.take().expect("piped above")), lines_out.clone());
        pump(Box::new(child.stderr.take().expect("piped above")), lines_out);
        let running = Arc::new(AtomicBool::new(true));
        let guard = {
            let (agent, running) = (self.clone(), running.clone());
            std::thread::spawn(move || agent.guard(&running))
        };
        for line in lines {
            self.read_line(&line);
            if self.progress.lock().unwrap().stuck.is_some() {
                self.kill();
                break;
            }
        }
        let code = child.wait().map_err(|e| e.to_string())?.code().unwrap_or(-1);
        running.store(false, Ordering::SeqCst);
        self.pid.store(0, Ordering::SeqCst);
        let _ = guard.join();
        Ok(code)
    }

    /// Stops a run that has gone quiet or past its time.
    fn guard(&self, running: &AtomicBool) {
        while running.load(Ordering::SeqCst) {
            if self.stop.load(Ordering::SeqCst) {
                return;
            }
            let idle = self.watch.lock().unwrap().idle();
            if idle.is_some() || self.elapsed() >= self.setup.limit {
                {
                    let mut p = self.progress.lock().unwrap();
                    if idle.is_some() && p.stuck.is_none() && p.helps < self.setup.max_helps && self.setup.helper.is_some() {
                        p.stuck = idle;
                    }
                }
                self.kill();
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn read_line(&self, line: &str) {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            if !line.trim().is_empty() {
                self.event("status", head(line.trim(), TEXT_LIMIT));
            }
            return;
        };
        let empty = json!({});
        let part = event.get("part").unwrap_or(&empty);
        let timestamp = event.get("timestamp").and_then(Value::as_f64);
        {
            let mut p = self.progress.lock().unwrap();
            if p.session.is_none() {
                p.session = event.get("sessionID").and_then(Value::as_str).map(str::to_owned);
            }
        }
        match event.get("type").and_then(Value::as_str).unwrap_or("") {
            "text" => {
                let text = part.get("text").and_then(Value::as_str).unwrap_or("").to_owned();
                self.progress.lock().unwrap().last_text = text.clone();
                if !text.trim().is_empty() {
                    self.event("think", tail(text.trim(), TEXT_LIMIT));
                }
            }
            "tool_use" => {
                let state = part.get("state").unwrap_or(&empty);
                let name = part.get("tool").and_then(Value::as_str).unwrap_or("?");
                let args = state.get("input").unwrap_or(&empty);
                let output = match state.get("output") {
                    Some(Value::String(text)) => text.clone(),
                    Some(other) => other.to_string(),
                    None => String::new(),
                };
                self.event("tool", &format!("{name} {}", head(&args.to_string(), 300)));
                self.event("result", tail(&output, TEXT_LIMIT));
                let mut watch = self.watch.lock().unwrap();
                if name == "bash" && watch.is_test(args) {
                    self.progress.lock().unwrap().last_tests = output.clone();
                }
                let stuck = watch.tool(name, args, &output);
                drop(watch);
                let mut p = self.progress.lock().unwrap();
                if stuck.is_some() && p.helps < self.setup.max_helps && self.setup.helper.is_some() {
                    p.stuck = stuck;
                }
            }
            "step_finish" => {
                let tokens = part.get("tokens").unwrap_or(&empty);
                let count = |key: &str| tokens.get(key).and_then(Value::as_u64).unwrap_or(0);
                let mut p = self.progress.lock().unwrap();
                p.tokens += count("output") + count("reasoning");
                p.steps += 1;
                if let (Some(start), Some(end)) = (p.step_started, timestamp) {
                    p.seconds += (end - start).max(0.0) / 1000.0;
                }
            }
            "step_start" => self.progress.lock().unwrap().step_started = timestamp,
            "error" => {
                let detail = event.get("error").unwrap_or(&event).to_string();
                self.event("status", &format!("error: {}", head(&detail, TEXT_LIMIT)));
            }
            _ => {}
        }
    }

    /// One question to the helper; its answer is the next message to the agent.
    fn ask(&self, reason: &str) -> Result<String, String> {
        let (helps, last_tests, last_text) = {
            let mut p = self.progress.lock().unwrap();
            p.helps += 1;
            (p.helps, p.last_tests.clone(), p.last_text.clone())
        };
        self.event("help", &format!("bloqué ({reason}) : question {helps}/{} à Claude", self.setup.max_helps));
        let test = self.setup.test_command.clone().unwrap_or_else(|| "no command".to_owned());
        let tests = if last_tests.is_empty() { "(none yet)" } else { tail(&last_tests, 3000) };
        let question = format!(
            "A small local coding model is stuck on a task and you are its senior reviewer. Why it was stopped: {reason}.\n\n\
             Its task:\n{}\n\nWhat it has changed so far (git diff):\n{}\n\nIts last test run (end):\n{tests}\n\n\
             Its last words:\n{}\n\nAnswer in at most 10 lines: what is wrong and how to fix it. Point at the exact line \
             when you can. Do not write the whole solution; the model does the work. It can only read, search and edit \
             files and run `{test}`: never tell it to run anything else.",
            self.setup.task, head(&self.workspace_diff(), 12000), tail(&last_text, 1500));
        let helper = self.setup.helper.as_ref().ok_or("no helper")?;
        let answer = helper(&question).map_err(|error| format!("stuck ({reason}) and the help failed: {error}"))?;
        let answer = answer.trim();
        self.event("help", &format!("Claude : {}", head(answer, TEXT_LIMIT)));
        Ok(format!("Advice from your senior reviewer, who looked at your work:\n{answer}\n\nApply it, run the tests again, and finish the task."))
    }

    pub fn workspace_diff(&self) -> String {
        let root = &self.setup.root;
        let _ = git(&["add", "-A"], root);
        match git(&["diff", "--cached"], root) {
            Ok(diff) if !diff.is_empty() => diff,
            Ok(_) => "(nothing changed yet)".to_owned(),
            Err(error) => format!("(no diff: {error})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    const TEST: &str = "bash ./tools/test.sh";
    const FAILING: &str = "[FAIL] compact 1000 - got 1K\n C:\\Users\\x\\Temp\\abc.lua:3: error\nT: 3 passed, 1 failed";
    const FAILING_AGAIN: &str = "[FAIL] compact 1000 - got 1K\n C:\\Users\\x\\Temp\\zzz.lua:3: error\nT: 3 passed, 1 failed";
    const PASSING: &str = "[PASS] compact\nT: 4 passed, 0 failed";

    fn clock_at(start: f64) -> (Clock, Arc<AtomicU64>) {
        let time = Arc::new(AtomicU64::new(start as u64));
        let read = time.clone();
        (Arc::new(move || read.load(Ordering::SeqCst) as f64), time)
    }

    fn watch() -> Watch {
        Watch::new(TEST, QUIET, clock_at(0.0).0)
    }

    #[test]
    fn reading_the_same_file_again_and_again() {
        let mut watch = watch();
        assert_eq!(watch.tool("read", &json!({"filePath": "C:/w/A.luau"}), ""), None);
        assert_eq!(watch.tool("read", &json!({"filePath": "C:/w/A.luau"}), ""), None);
        assert_eq!(watch.tool("read", &json!({"filePath": "C:/w/B.luau"}), ""), None);
        let stuck = watch.tool("read", &json!({"filePath": "C:/w/a.luau"}), "").unwrap();
        assert!(stuck.contains("a.luau 3 times"), "{stuck}: the same file, whatever its case");
    }

    #[test]
    fn writing_resets_the_reads() {
        let mut watch = watch();
        for name in ["read", "read", "edit", "read", "read"] {
            assert_eq!(watch.tool(name, &json!({"filePath": "C:/w/A.luau"}), ""), None, "{name}");
        }
    }

    #[test]
    fn the_same_failure_twice() {
        let mut watch = watch();
        assert_eq!(watch.tool("bash", &json!({"command": TEST}), FAILING), None);
        assert_eq!(watch.tool("bash", &json!({"command": TEST}), FAILING_AGAIN).as_deref(),
                   Some("the same tests failed twice in a row"), "the temporary file's name changes");
    }

    #[test]
    fn a_different_failure_or_a_pass_is_progress() {
        let mut watch = watch();
        let args = json!({"command": TEST});
        assert_eq!(watch.tool("bash", &args, FAILING), None);
        assert_eq!(watch.tool("bash", &args, "[FAIL] compact 2000 - wrong\nT: 3 passed, 1 failed"), None);
        assert_eq!(watch.tool("bash", &args, PASSING), None);
        assert_eq!(watch.tool("bash", &args, PASSING), None, "passing twice is not stuck");
        assert_eq!(watch.tool("bash", &json!({"command": "ls"}), FAILING), None);
        assert_eq!(watch.tool("bash", &json!({"command": "ls"}), FAILING), None, "only the project's tests count");
    }

    #[test]
    fn the_tests_without_bash_in_front_count_too() {
        let mut watch = watch();
        assert_eq!(watch.tool("bash", &json!({"command": "./tools/test.sh"}), FAILING), None);
        assert!(watch.tool("bash", &json!({"command": "  bash   ./tools/test.sh "}), FAILING_AGAIN).is_some());
        assert_eq!(watch.tool("bash", &json!({"command": "./tools/test.sh --keep"}), FAILING), None);
        assert_eq!(watch.tool("bash", &json!({"command": "./tools/test.sh --keep"}), FAILING), None);
    }

    #[test]
    fn the_forms_of_the_test_command() {
        assert_eq!(test_forms("bash ./tools/test.sh").into_iter().collect::<Vec<_>>(), ["./tools/test.sh", "bash ./tools/test.sh"]);
        assert_eq!(test_forms("python -m unittest").len(), 1);
        assert!(test_forms("").is_empty());
    }

    #[test]
    fn a_long_silence() {
        let (clock, time) = clock_at(100.0);
        let mut watch = Watch::new(TEST, 60.0, clock);
        assert_eq!(watch.idle(), None);
        time.store(159, Ordering::SeqCst);
        assert_eq!(watch.idle(), None);
        watch.tool("write", &json!({}), "");
        time.store(218, Ordering::SeqCst);
        assert_eq!(watch.idle(), None, "writing counts as news");
        time.store(219, Ordering::SeqCst);
        assert_eq!(watch.idle().as_deref(), Some("it wrote nothing for 1 minutes"));
    }

    #[test]
    fn signature_of_a_failure() {
        assert_eq!(failure_signature(PASSING), "");
        assert_eq!(failure_signature("AllTests: 40 suites, 10 passed, 0 failed\nerrors: none"), "");
        assert_eq!(failure_signature(FAILING), failure_signature(FAILING_AGAIN));
        assert!(failure_signature("T: 3 passed, 10 failed").contains("10 failed"), "10 failed is not 0 failed");
        assert!(failure_signature("attempt to index nil: ERROR").contains("ERROR"));
    }

    #[test]
    fn a_help_line_is_a_question() {
        assert_eq!(asked_for_help("I tried.\n  HELP: why nil?\n"), Some("why nil?".to_owned()));
        assert_eq!(asked_for_help("HELP: one\nHELP: two"), Some("two".to_owned()));
        assert_eq!(asked_for_help("HELP:   \nno help"), None);
        assert_eq!(asked_for_help("I need HELP: not at the start"), None);
    }
}
