//! Stands in for Claude Code and Antigravity CLI in the tests: writes what it was
//! started with to $FAKE_CLI_LOG, says so on its screen, and waits for its console to close.
//! With `-p`, answers the question on stdin instead, as Claude Code does.

use std::io::{Read, Write};

use serde_json::json;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    // Antigravity CLI's quota and models, and its sign-in: a marker next to the log.
    let agy_marker = std::env::var("FAKE_CLI_LOG").map(|log| format!("{log}.agy")).unwrap_or_default();
    match argv.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["models"] => {
            println!("Fetching available models...\ngemini-4-argon-low\tGemini 4 Argon (Low)\ngemini-4-argon-medium\tGemini 4 Argon (Medium)\ngemini-3.8-flash-medium\tGemini 3.8 Flash (Medium)\ngemini-3.8-flash-high\tGemini 3.8 Flash (High)");
            return;
        }
        ["-p", "/usage", "--output-format", "json", "--no-session-persistence"] => {
            // An account added has its own figures, from its folder.
            if let Ok(home) = std::env::var("CLAUDE_CONFIG_DIR") {
                if let Ok(used) = std::fs::read_to_string(format!("{home}/used")) {
                    println!("{}", json!({"result": format!("Current session: {used}% used · resets Dec 4, 11pm (Europe/Paris)\nCurrent week (all models): 9% used · resets Dec 4, 8pm (Europe/Paris)")}));
                }
                return;
            }
            // Claude's plan, once a test asks for it: the session starts again tonight.
            if std::path::Path::new(&format!("{}.usage", std::env::var("FAKE_CLI_LOG").unwrap_or_default())).exists() {
                // SAFETY: GetLocalTime only fills the structure it is given.
                let today = unsafe {
                    let mut time = std::mem::zeroed();
                    windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time);
                    time
                };
                const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
                let result = format!("Current session: 12% used · resets {} {}, 11pm (Europe/Paris)\nCurrent week (all models): 24% used · resets Dec 4, 8pm (Europe/Paris)",
                                     MONTHS[usize::from(today.wMonth) - 1], today.wDay);
                println!("{}", json!({"result": result}));
            }
            return;
        }
        ["-p", "/usage"] => {
            if std::path::Path::new(&agy_marker).exists() {
                println!("Gemini Models\tWeekly Limit Remaining\t80%\t2026-11-13T22:55:33Z\nGemini Models\tFive Hour Limit Remaining\t25%\t2026-11-07T03:55:33Z\nClaude and GPT models\tWeekly Limit Remaining\t100%\t2026-11-13T23:00:49Z\nGemini 4 Argon\tGemini 4 Argon Weekly Limit\t100%\t2026-11-13T23:00:49Z");
            }
            return;
        }
        ["update"] => {
            // Each update asked for, with whether agy's own updater was left on.
            if let Ok(log) = std::env::var("FAKE_CLI_LOG") {
                let mut file = std::fs::OpenOptions::new().create(true).append(true).open(format!("{log}.updates")).unwrap();
                writeln!(file, "{}", std::env::var("AGY_CLI_DISABLE_AUTO_UPDATE").unwrap_or_default()).unwrap();
            }
            // Asked as Claude Code: what a test wants it to say.
            if let Some(said) = std::env::var("FAKE_CLI_LOG").ok().and_then(|log| std::fs::read_to_string(format!("{log}.claude-update")).ok()) {
                println!("{said}");
                return;
            }
            println!("\u{27f3} Checking for updates... (current version 1.5.3)\n\x1b[32m\u{2713} You are already on the latest version.\x1b[0m");
            return;
        }
        ["-p", "/logout"] => {
            let _ = std::fs::remove_file(&agy_marker);
            return;
        }
        _ => {}
    }
    // Signed in or not: a marker in its login folder.
    if argv.first().map(String::as_str) == Some("auth") {
        let marker = std::env::var("CLAUDE_CONFIG_DIR").map(|home| format!("{home}/signed-in"))
            .or_else(|_| std::env::var("FAKE_CLI_LOG").map(|log| format!("{log}.signed-in"))).unwrap();
        match argv[1].as_str() {
            "login" => {
                // A sign-in that takes its time, or one that fails, when the test says so.
                while std::path::Path::new(&format!("{marker}.wait")).exists() {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                if std::path::Path::new(&format!("{marker}.fail")).exists() {
                    println!("login failed");
                    return;
                }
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
                          "home": std::env::var("CLAUDE_CONFIG_DIR").ok(), "path": std::env::var("PATH").ok()});
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(log).unwrap();
        writeln!(file, "{line}").unwrap();
    }
    if argv.first().map(String::as_str) == Some("-p") {
        let mut question = String::new();
        std::io::stdin().read_to_string(&mut question).unwrap();
        // For pictures: the title asked for is the task itself, its first line.
        if std::env::var("FAKE_CLI_TITLES").is_ok() {
            println!("{}", question.lines().skip_while(|l| *l != "<task>").nth(1).unwrap_or_default());
            return;
        }
        println!("answer to: {}", question.trim());
        return;
    }
    // A question with choices, as Claude Code 2.1.358 draws it.
    fn ask() {
        print!("\x1b[2J\x1b[H{}\n  Ask  Équipes   Chef   Submit\n\n  │ Ouvre la maquette et clique sur les petites\n  │ équipes pour voir l'échange. Quelle présentation veux-tu ?\n\n\
                  \x20 ❯ 1. Vignettes en bas (Recommended)\n       Une petite carte par équipe, sous la discussion\n    2. Colonne à droite\n       Les équipes restent visibles sur le côté\n\
                  \x20   3. Barre compacte\n       Une seule ligne, on clique pour ouvrir\n    4. Type something else\n\n  ↑/↓ to navigate · ←/→ to switch · enter to select · esc to cancel\n", "─".repeat(50));
        let _ = std::io::stdout().flush();
    }
    // Its screen, with its input line as the real ones draw it. A line asking for a
    // menu takes the input line away until the next line.
    fn repaint(said: &str, with_box: bool) {
        let rule = "─".repeat(50);
        print!("\x1b[2J\x1b[Hfake-cli-ready ? for shortcuts\n{said}\n");
        if with_box {
            // The next message it predicts, as Claude Code draws it: the cursor on its first letter, the rest dim.
            let predicted = said.split_once("suggest:").map(|(_, words)| words.to_owned()).or_else(|| std::env::var("FAKE_CLI_SUGGESTS").ok()).unwrap_or_default();
            let mut letters = predicted.chars();
            let first = letters.next().map(|c| format!("\x1b[7m{c}\x1b[27m")).unwrap_or_default();
            print!("{rule}\n❯ {first}\x1b[2m{}\x1b[0m\n{rule}\nstatus line\n", letters.as_str());
        } else {
            print!("{rule}\nDo you want to proceed?\n❯ 1. Yes\n  2. No\n");
        }
        let _ = std::io::stdout().flush();
    }
    // What arrives in its console, for the tests of a chief's session.
    if let Ok(log) = std::env::var("FAKE_CLI_LOG") {
        // A chief's session and a mission's are told apart by how they start.
        let which = if argv.iter().any(|a| a == "--allowedTools") { "typed" } else { "typed-agy" };
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                let mut file = std::fs::OpenOptions::new().create(true).append(true).open(format!("{log}.{which}")).unwrap();
                writeln!(file, "{line}").unwrap();
                if line.contains("/mcp") {
                    println!("atelier Tools: ask_chief");
                } else if line.contains("show-question") {
                    ask();
                } else if line.contains("show-trust") {
                    // As Claude Code 2.1.358 asks it in a new folder.
                    print!("\x1b[2J\x1b[H{}\n Trust this folder?\n\n C:\\Dev\\Jeu\n\n Files here can run code without asking. Learn more\n\n ❯ No, exit\n   Yes, I trust this folder\n\n enter to confirm · esc to cancel\n", "─".repeat(50));
                    let _ = std::io::stdout().flush();
                } else {
                    repaint(&format!("received: {line}"), !line.contains("show-menu"));
                }
            }
        });
    }
    // For pictures: a question at once.
    if std::env::var("FAKE_CLI_ASKS").is_ok() {
        ask();
    } else {
        repaint("", true);
    }
    std::thread::sleep(std::time::Duration::from_secs(60));
}
