//! What the Ai-telier knows of Antigravity CLI: its models, its quota, and the
//! rules a super agent's mission runs under.

use std::io::Read;
use std::path::Path;
use std::process::Stdio;

use serde_json::{Value, json};

use crate::system::quiet;

/// What a mission does without asking anyone, besides reading and editing in its copy.
const MISSION_COMMANDS: [&str; 13] = ["git status", "git diff", "git log", "git show", "git add", "git commit", "git rev-parse", "git branch --show-current",
                                     "ls", "dir", "pwd", "Get-ChildItem", "Get-Location"];
/// Refused in every mode, whatever else allows them.
const MISSION_DENIED: [&str; 11] = ["git push", "git merge", "git rebase", "git reset", "git clean", "git checkout", "git switch",
                                    "git worktree", "git remote", "git config", "rm"];
/// Outside quotes, these run or write something the start of the line does not say.
const NOT_PLAIN: &str = ";&|<>\r\n";
/// Anywhere, even in quotes: they run something inside the line (bash's and PowerShell's `$(...)`, backquotes).
const NEVER: &str = "$`";
/// What may read an allowed command's output after a `|`: they only read and print.
const FILTERS: [&str; 8] = ["tail", "head", "grep", "wc", "sort", "findstr", "Select-String", "Select-Object"];
const ASK_INSTEAD: &str = "Not allowed directly. Use the ask_chief tool with this exact command and your reason.";

/// One line of `agy models`: "gemini-4-argon-medium\tGemini 4 Argon (Medium)".
pub fn parse_models(text: &str) -> Vec<Value> {
    text.lines().filter_map(|line| {
        let (id, label) = line.split_once('\t')?;
        let (name, effort) = match label.trim().rsplit_once(" (") {
            Some((name, effort)) => (name, effort.trim_end_matches(')').to_lowercase()),
            None => (label.trim(), String::new()),
        };
        Some(json!({"id": id.trim(), "name": name, "effort": effort}))
    }).collect()
}

pub fn models(agy: &str) -> Vec<Value> {
    if !Path::new(agy).is_file() {
        return Vec::new();
    }
    let Ok(done) = quiet(agy).arg("models").stdin(Stdio::null()).output() else { return Vec::new() };
    parse_models(&String::from_utf8_lossy(&done.stdout))
}

/// What `agy update` ends on, without its colours and signs:
/// "✓ You are already on the latest version." gives "You are already on the latest version.".
pub fn update_answer(out: &str, err: &str) -> String {
    let plain = |text: &str| -> Vec<String> {
        let mut clean = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\u{1b}' {
                // An escape: up to its final letter.
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else if c == '\r' {
                clean.push('\n');
            } else {
                clean.push(c);
            }
        }
        clean.lines()
            .map(|line| line.trim_start_matches(|c: char| !c.is_alphanumeric()).trim().to_owned())
            .filter(|line| !line.is_empty())
            .collect()
    };
    let lines = [plain(out), plain(err)].concat();
    lines.last().cloned().unwrap_or_default()
}

/// Brings Antigravity CLI up to date, without a window: Ok with what it said, or why not.
pub fn update(agy: &str) -> Result<String, String> {
    if !Path::new(agy).is_file() {
        return Err("Antigravity n'est pas installé.".to_owned());
    }
    run_update(agy)
}

/// Has a program bring itself up to date, without a window: the last thing it said.
pub fn run_update(program: &str) -> Result<String, String> {
    let done = quiet(program).arg("update").stdin(Stdio::null()).output().map_err(|error| error.to_string())?;
    let said = update_answer(&String::from_utf8_lossy(&done.stdout), &String::from_utf8_lossy(&done.stderr));
    if done.status.success() { Ok(said) } else { Err(if said.is_empty() { format!("code {}", done.status.code().unwrap_or(-1)) } else { said }) }
}

/// One line of `agy -p /usage`: "Gemini Models\tWeekly Limit Remaining\t100%\t2026-11-13T22:55:33Z".
/// It says what remains; the window shows what is used, as it does for Claude.
pub fn parse_usage(text: &str) -> Vec<Value> {
    text.lines().filter_map(|line| {
        let fields: Vec<&str> = line.split('\t').collect();
        let [group, name, remaining, resets] = fields.as_slice() else { return None };
        let remaining: f64 = remaining.trim().strip_suffix('%')?.parse().ok()?;
        let lower = name.to_lowercase();
        let window = if lower.contains("five hour") { "5 h" } else if lower.contains("week") { "sem." } else { name };
        let group = group.trim().trim_end_matches(" Models").trim_end_matches(" models").replace(" and ", "/");
        Some(json!({"group": group.strip_prefix("Gemini 4 ").unwrap_or(&group), "window": window,
                    "used": 100.0 - remaining, "resets": resets.trim().replace('T', " ").replace('Z', " UTC")}))
    }).collect()
}

/// The quota, without using any: a sign-in that Google really accepts.
pub fn usage(agy: &str, folder: &Path) -> Vec<Value> {
    if !Path::new(agy).is_file() || std::fs::create_dir_all(folder).is_err() {
        return Vec::new();
    }
    let Ok(done) = quiet(agy).args(["-p", "/usage"]).current_dir(folder).stdin(Stdio::null()).output() else { return Vec::new() };
    parse_usage(&String::from_utf8_lossy(&done.stdout))
}

/// The settings a mission starts with. Everything not allowed here asks, so
/// without the hook below a command waits for the player: it never just runs.
pub fn mission_settings(test: &[String], always: &[String]) -> Value {
    let mut allow: Vec<String> = MISSION_COMMANDS.iter().map(|c| format!("command({c})")).collect();
    if !test.is_empty() {
        // The same script, with or without its "./", and started directly.
        let other = |word: &str| word.strip_prefix("./").map(str::to_owned).unwrap_or_else(|| format!("./{word}"));
        let mut forms = vec![test.to_vec()];
        if test[0] == "bash" && test.len() > 1 {
            forms.push(test[1..].to_vec());
            let mut bare = test.to_vec();
            bare[1] = other(&test[1]);
            forms.push(bare);
        } else if test[0].contains('/') {
            let mut bare = test.to_vec();
            bare[0] = other(&test[0]);
            forms.push(bare);
        }
        for form in forms {
            let rule = format!("command({})", form.join(" "));
            if !allow.contains(&rule) {
                allow.push(rule);
            }
        }
    }
    // What the player allowed for good, from the window: a mission never adds to it.
    for rule in always {
        let rule = format!("command({})", rule.trim());
        if rule != "command()" && !allow.contains(&rule) {
            allow.push(rule);
        }
    }
    // Starting a sub agent spends the Claude quota: the player allows each one.
    for tool in crate::mcp::AGENT_TOOLS.iter().chain(&crate::mcp::MISSION_TOOLS).chain(crate::mcp::SUPER_TOOLS.iter().filter(|t| **t != "start_subagent")) {
        allow.push(format!("mcp(atelier/{tool})"));
    }
    for tool in [crate::mcp::STEPS_TOOL, crate::mcp::MOCKUP_TOOL] {
        allow.push(format!("mcp(atelier/{tool})"));
    }
    let mut deny: Vec<String> = MISSION_DENIED.iter().map(|c| format!("command({c})")).collect();
    // Its tools and hook are read from there: a mission never rewrites its own limits.
    deny.extend(["write_file(.agents)".to_owned(), "write_file(.git)".to_owned()]);
    json!({"permissions": {"allow": allow, "deny": deny}, "artifactReviewPolicy": "always-proceed"})
}

/// The hook's answer for one command: only a plain allowed command goes on, the
/// others go to the chief. It never allows what the settings do not.
pub fn hook_answer(input: &Value, settings: &Value) -> Value {
    let command = input["toolCall"]["args"]["CommandLine"].as_str().unwrap_or("");
    if runs_alone(command, settings) {
        // Not "allow": a rule of the settings only covers a command alone, and with its arguments the player would be asked.
        return json!({"decision": "auto_approve"});
    }
    json!({"decision": "deny", "reason": ASK_INSTEAD})
}

/// Whether a mission runs this command without asking: on its list, and plain,
/// or only read by filters after it.
fn runs_alone(command: &str, settings: &Value) -> bool {
    let Some(parts) = plain_parts(command) else { return false };
    let Some((first, filters)) = parts.split_first() else { return false };
    let allowed = settings["permissions"]["allow"].as_array().into_iter().flatten()
        .filter_map(|rule| rule.as_str()?.strip_prefix("command(")?.strip_suffix(')'))
        .any(|prefix| allowed_by(first, prefix));
    // Git writes wherever --output says.
    allowed && !first.contains("--output") && filters.iter().all(|filter| only_reads(filter))
}

/// A command matches a rule when it is the rule, or the rule and more words.
fn allowed_by(command: &str, rule: &str) -> bool {
    let rule = rule.trim();
    !rule.is_empty() && (command == rule || command.strip_prefix(rule).is_some_and(|rest| rest.starts_with(char::is_whitespace)))
}

/// A line cut at its pipes, each part trimmed; None when anything in it would
/// run or write more than its words say. Quotes may hold anything but `$` and
/// backquotes: a commit message on several lines, a `|` in a pattern.
/// Only `2>&1`, alone, sends anything anywhere: the errors with the rest.
pub fn plain_parts(command: &str) -> Option<Vec<String>> {
    // A quote after a backslash opens or closes nothing in bash: where quotes
    // end would then be read wrong, so none.
    if command.contains(|c| NEVER.contains(c)) || command.contains("\\\"") || command.contains("\\'") {
        return None;
    }
    let chars: Vec<char> = command.trim().chars().collect();
    let mut parts = vec![String::new()];
    let mut quote: Option<char> = None;
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        match quote {
            Some(open) => {
                if c == open {
                    quote = None;
                }
                parts.last_mut()?.push(c);
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                parts.last_mut()?.push(c);
            }
            None if chars[at..].starts_with(&['2', '>', '&', '1'])
                && (at == 0 || chars[at - 1].is_whitespace())
                && chars.get(at + 4).is_none_or(|next| next.is_whitespace() || *next == '|') => {
                at += 4;
                continue;
            }
            None if c == '|' => parts.push(String::new()),
            None if NOT_PLAIN.contains(c) => return None,
            None => parts.last_mut()?.push(c),
        }
        at += 1;
    }
    if quote.is_some() {
        return None;
    }
    let parts: Vec<String> = parts.iter().map(|part| part.trim().to_owned()).collect();
    if parts.iter().any(String::is_empty) { None } else { Some(parts) }
}

/// A filter after a `|`: one that only reads what comes in, and never writes a file.
fn only_reads(filter: &str) -> bool {
    let mut words = filter.split_whitespace();
    let Some(name) = words.next() else { return false };
    if !FILTERS.iter().any(|known| known.eq_ignore_ascii_case(name)) {
        return false;
    }
    // sort writes where -o says.
    !(name.eq_ignore_ascii_case("sort") && words.any(|word| word.starts_with("-o") || word.starts_with("--output")))
}

/// The same guard, for a mission in Claude Code: its Bash tool, its words for yes and no.
pub fn claude_hook_answer(input: &Value, settings: &Value) -> Value {
    let command = input["tool_input"]["command"].as_str().unwrap_or("");
    let alone = input["tool_name"] == "Bash" && runs_alone(command, settings);
    json!({"hookSpecificOutput": {"hookEventName": "PreToolUse",
        "permissionDecision": if alone { "allow" } else { "deny" },
        "permissionDecisionReason": if alone { "a command the mission runs on its own" } else { ASK_INSTEAD }}})
}

/// `Ai-telier.exe --mission-hook <settings file> [--claude]`, started by Antigravity CLI,
/// or Claude Code, before each command.
pub fn hook_main(args: &[String]) {
    let path = args.iter().position(|a| a == "--mission-hook").and_then(|at| args.get(at + 1));
    let settings: Value = path.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null);
    let mut text = String::new();
    let _ = std::io::stdin().read_to_string(&mut text);
    let input: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let answer = if args.iter().any(|a| a == "--claude") { claude_hook_answer(&input, &settings) } else { hook_answer(&input, &settings) };
    println!("{answer}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(line: &str) -> Value {
        json!({"toolCall": {"name": "run_command", "args": {"CommandLine": line}}})
    }

    #[test]
    fn what_an_update_said() {
        assert_eq!(update_answer("\u{27f3} Checking for updates... (current version 1.5.3)\n\u{2713} You are already on the latest version.\n", ""), "You are already on the latest version.");
        assert_eq!(update_answer("\x1b[32m\u{2713} Updated to 1.6.0\x1b[0m\r\n", ""), "Updated to 1.6.0");
        assert_eq!(update_answer("Checking...\n", "\u{2717} could not reach the server\n"), "could not reach the server", "its error comes last");
        assert_eq!(update_answer("", ""), "");
    }

    #[test]
    fn no_update_without_the_program() {
        assert!(update("C:/nowhere/agy.exe").is_err());
    }

    #[test]
    fn the_models_as_listed() {
        let models = parse_models("Fetching available models...\ngemini-4-argon-medium\tGemini 4 Argon (Medium)\ngpt-oss-120b-medium\tGPT-OSS 120B (Medium)\nnope\tNo effort\n");
        assert_eq!(models.len(), 3);
        assert_eq!(models[0], json!({"id": "gemini-4-argon-medium", "name": "Gemini 4 Argon", "effort": "medium"}));
        assert_eq!(models[1]["name"], "GPT-OSS 120B");
        assert_eq!(models[2]["effort"], "");
    }

    #[test]
    fn the_quota_as_listed() {
        let usage = parse_usage("Gemini Models\tWeekly Limit Remaining\t100%\t2026-11-13T22:55:33Z\nGemini Models\tFive Hour Limit Remaining\t75%\t2026-11-07T03:55:33Z\nClaude and GPT models\tWeekly Limit Remaining\t40%\t2026-11-13T23:00:49Z\nGemini 4 Argon\tGemini 4 Argon Weekly Limit\t10%\t2026-11-13T23:00:49Z\nnot signed in\nbad\tline\tx%\ty\n");
        assert_eq!(usage.len(), 4);
        assert_eq!(usage[0], json!({"group": "Gemini", "window": "sem.", "used": 0.0, "resets": "2026-11-13 22:55:33 UTC"}));
        assert_eq!(usage[1]["window"], "5 h");
        assert_eq!(usage[1]["used"], 25.0);
        assert_eq!(usage[2]["group"], "Claude/GPT");
        assert_eq!(usage[3]["group"], "Argon");
        assert_eq!(usage[3]["used"], 90.0);
    }

    #[test]
    fn a_mission_is_allowed_little_and_nothing_wide() {
        let settings = mission_settings(&["bash".to_owned(), "./tools/test.sh".to_owned()], &[]);
        let allow = settings["permissions"]["allow"].to_string();
        assert!(allow.contains("command(bash ./tools/test.sh)") && allow.contains("command(./tools/test.sh)") && allow.contains("mcp(atelier/ask_chief)") && allow.contains("mcp(atelier/tell_chief)"));
        assert!(!allow.contains("(*)") && !allow.contains("git push"), "{allow}");
        let deny = settings["permissions"]["deny"].to_string();
        assert!(deny.contains("command(git push)") && deny.contains("command(rm)"));
        assert!(deny.contains("write_file(.agents)"), "its own limits are not its to edit");
        assert!(settings.get("toolPermission").is_none(), "the prompts stay for what is not allowed");
        assert!(!mission_settings(&[], &[])["permissions"]["allow"].to_string().contains("command()"), "no test command, no empty prefix");
    }

    #[test]
    fn the_hook_lets_only_plain_allowed_commands_through() {
        let settings = mission_settings(&["bash".to_owned(), "./tools/test.sh".to_owned()], &[]);
        for line in ["git status", "git diff --stat", "git log -n 1", "git add -A", "git commit -m \"Add the shop\"", "git branch --show-current", "bash ./tools/test.sh", "./tools/test.sh --fast", "ls -la"] {
            assert_eq!(hook_answer(&command(line), &settings)["decision"], "auto_approve", "{line}");
        }
        for line in ["git push origin main", "git statusx", "git status; rm x", "git status && rm x", "git status | sh", "git status > out", "git log --output=../x", "git log $(rm x)", "git log `rm x`",
                     "git status\nrm x", "echo hi", "", "git commit -m \"a\"; curl x", "git branch -D main", "lsx"] {
            let answer = hook_answer(&command(line), &settings);
            assert_eq!(answer["decision"], "deny", "{line}");
            assert!(answer["reason"].as_str().unwrap().contains("ask_chief"));
        }
        assert_eq!(hook_answer(&Value::Null, &settings)["decision"], "deny", "no answer it cannot read");
        assert_eq!(hook_answer(&command("git status"), &Value::Null)["decision"], "deny", "no settings, nothing allowed");
    }
    #[test]
    fn quotes_hold_a_long_message_and_filters_only_read() {
        let settings = mission_settings(&["bash".to_owned(), "tools/test.sh".to_owned()], &[]);
        let decide = |line: &str| hook_answer(&command(line), &settings)["decision"].as_str().unwrap().to_owned();
        for line in [
            "bash tools/test.sh 2>&1 | tail -40",
            "bash tools/test.sh 2>&1 | tail -n 40",
            "bash tools/test.sh | grep -E \"FAIL|PASS\" | head -20",
            "bash tools/test.sh 2>&1",
            "git commit -m \"Add the shop\n\nIt sells swords; and shields.\n\nCo-Authored-By: Claude <noreply@anthropic.com>\"",
            "git commit --amend -m 'Fix the shop > the old one'",
            "git log --oneline | Select-Object -First 5",
            "git diff --stat | wc -l",
            "  git status  ",
            "git status\n",
        ] {
            assert_eq!(decide(line), "auto_approve", "{line}");
        }
        for line in [
            "bash tools/test.sh | sh",
            "bash tools/test.sh | tee out.txt",
            "bash tools/test.sh | sort -o out.txt",
            "bash tools/test.sh | sort --output=out.txt",
            "bash tools/test.sh 2>&1 > out.txt",
            "bash tools/test.sh 2>out.txt",
            "bash tools/test.sh 2>&1x",
            "bash tools/test.sh |",
            "| tail",
            "bash tools/test.sh || rm x",
            "git commit -m \"$(rm x)\"",
            "git commit -m \"`rm x`\"",
            "git commit -m 'unclosed",
            "git commit -m \"a\" ; rm x",
            "git status \\\" ; rm x \\\"",
            "git commit -m \"a\\\" ; rm x ; echo \\\"\"",
            "tail -5",
            "git log | grep x | rm y",
        ] {
            assert_eq!(decide(line), "deny", "{line}");
        }
        assert_eq!(plain_parts("git log | grep \"a|b\""), Some(vec!["git log".to_owned(), "grep \"a|b\"".to_owned()]), "a pipe in quotes stays");
    }

    #[test]
    fn a_claude_mission_has_the_same_guard_in_its_own_words() {
        let settings = mission_settings(&["bash".to_owned(), "./tools/test.sh".to_owned()], &[]);
        let bash = |line: &str| json!({"tool_name": "Bash", "tool_input": {"command": line}});
        let decision = |input: &Value| claude_hook_answer(input, &settings)["hookSpecificOutput"]["permissionDecision"].as_str().unwrap().to_owned();
        for line in ["git status", "git commit -m \"Add the shop\"", "bash ./tools/test.sh"] {
            assert_eq!(decision(&bash(line)), "allow", "{line}");
        }
        for line in ["git push origin main", "git status && rm x", "curl x", ""] {
            assert_eq!(decision(&bash(line)), "deny", "{line}");
        }
        let answer = claude_hook_answer(&bash("rm -rf x"), &settings);
        assert_eq!(answer["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert!(answer["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().contains("ask_chief"));
        assert_eq!(decision(&json!({"tool_name": "Write", "tool_input": {"command": "git status"}})), "deny", "only its shell");
        assert_eq!(claude_hook_answer(&bash("git status"), &Value::Null)["hookSpecificOutput"]["permissionDecision"], "deny", "no settings, nothing allowed");
    }
}
