//! Stands in for `opencode run --format json` in the tests.
//!
//! The scenario file named by $FAKE_OPENCODE holds one list of steps per run:
//! each run takes the next list. A step is a JSON event to print, or one of
//!     {"write": "path", "content": "..."}  make a file in the working copy
//!     {"sleep": seconds}
//!     {"exit": code}
//!     "text"                               a line that is not JSON
//! Every run's arguments are appended to <scenario>.calls, one JSON line each.

use std::fs;
use std::io::Write;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

fn main() {
    let scenario = std::env::var("FAKE_OPENCODE").expect("FAKE_OPENCODE");
    let calls = format!("{scenario}.calls");
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let line = json!({"argv": argv, "cwd": std::env::current_dir().unwrap().to_string_lossy(),
                      "pwd": std::env::var("PWD").ok(), "config": std::env::var("OPENCODE_CONFIG").ok()});
    let mut file = fs::OpenOptions::new().create(true).append(true).open(&calls).unwrap();
    writeln!(file, "{line}").unwrap();
    drop(file);
    let run = fs::read_to_string(&calls).unwrap().lines().count() - 1;
    let runs: Vec<Value> = serde_json::from_str(&fs::read_to_string(&scenario).unwrap()).unwrap();
    let nothing = json!([{"type": "text", "part": {"text": "nothing more to do"}}]);
    let steps = runs.get(run).unwrap_or(&nothing).as_array().unwrap().clone();
    let mut code = 0;
    let mut out = std::io::stdout();
    for step in steps {
        if let Some(text) = step.as_str() {
            writeln!(out, "{text}").unwrap();
        } else if let Some(path) = step.get("write").and_then(Value::as_str) {
            let target = std::env::current_dir().unwrap().join(path);
            if let Some(folder) = target.parent() {
                fs::create_dir_all(folder).unwrap();
            }
            fs::write(target, step.get("content").and_then(Value::as_str).unwrap_or("")).unwrap();
        } else if let Some(seconds) = step.get("sleep").and_then(Value::as_f64) {
            std::thread::sleep(Duration::from_secs_f64(seconds));
        } else if let Some(exit) = step.get("exit").and_then(Value::as_i64) {
            code = exit as i32;
        } else {
            let mut event = step.clone();
            let millis = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
            event["timestamp"] = json!(millis);
            event["sessionID"] = json!("ses_fake");
            writeln!(out, "{event}").unwrap();
        }
        out.flush().unwrap();
    }
    std::process::exit(code);
}
