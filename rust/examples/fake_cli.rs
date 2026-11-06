//! Stands in for Claude Code and Gemini CLI in the tests: writes what it was
//! started with to $FAKE_CLI_LOG, says so on its screen, and waits for its console to close.
//! With `-p`, answers the question on stdin instead, as Claude Code does.

use std::io::{Read, Write};

use serde_json::json;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    // Signed in or not: a marker in its login folder.
    if argv.first().map(String::as_str) == Some("auth") {
        let marker = std::env::var("CLAUDE_CONFIG_DIR").map(|home| format!("{home}/signed-in"))
            .or_else(|_| std::env::var("FAKE_CLI_LOG").map(|log| format!("{log}.signed-in"))).unwrap();
        match argv[1].as_str() {
            "login" => {
                std::fs::write(&marker, "x").unwrap();
                println!("signed in");
            }
            "logout" => std::fs::remove_file(&marker).unwrap(),
            _ => println!("{}", json!({"loggedIn": std::path::Path::new(&marker).exists(), "subscriptionType": "pro", "email": "someone@example.test"})),
        }
        return;
    }
    if let Ok(log) = std::env::var("FAKE_CLI_LOG") {
        let line = json!({"argv": argv, "cwd": std::env::current_dir().unwrap().to_string_lossy(),
                          "home": std::env::var("CLAUDE_CONFIG_DIR").ok(), "gemini_home": std::env::var("GEMINI_CLI_HOME").ok()});
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(log).unwrap();
        writeln!(file, "{line}").unwrap();
    }
    if argv.first().map(String::as_str) == Some("-p") {
        let mut question = String::new();
        std::io::stdin().read_to_string(&mut question).unwrap();
        println!("answer to: {}", question.trim());
        return;
    }
    // What arrives in its console, for the tests of a chief's session.
    if let Ok(log) = std::env::var("FAKE_CLI_LOG") {
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                let mut file = std::fs::OpenOptions::new().create(true).append(true).open(format!("{log}.typed")).unwrap();
                writeln!(file, "{line}").unwrap();
            }
        });
    }
    println!("fake-cli-ready");
    std::thread::sleep(std::time::Duration::from_secs(60));
}
