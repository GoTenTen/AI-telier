//! Stands in for whisper-cli in the tests. The model file says what it does: its
//! text is what was "heard", and FAIL-GPU: or FAIL: first makes it fail like the real one.

use std::fs;
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|a| a == name).map(|at| args[at + 1].clone()).unwrap_or_default();
    let model = value("-m");
    let mut log = fs::OpenOptions::new().create(true).append(true).open(format!("{model}.log")).unwrap();
    let sound = fs::read(value("-f")).unwrap_or_default();
    writeln!(log, "{} sound={}", args.join(" "), sound.starts_with(b"RIFF")).unwrap();
    // A test that wants to see it at work leaves a "<model>.slow" file next to the model.
    if std::path::Path::new(&format!("{model}.slow")).exists() {
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
    let text = fs::read_to_string(&model).unwrap();
    if text.starts_with("FAIL:") {
        std::process::exit(1);
    }
    let text = match text.strip_prefix("FAIL-GPU:") {
        Some(_) if !args.iter().any(|a| a == "-ng") => std::process::exit(1),
        Some(rest) => rest.to_owned(),
        None => text,
    };
    fs::write(format!("{}.txt", value("-of")), text).unwrap();
}
