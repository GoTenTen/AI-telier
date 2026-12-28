//! What Claude Code says about itself: the account it is signed in with, the
//! exact model each session really runs, and the plan's limits.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::UNIX_EPOCH;

use serde_json::{Value, json};

use crate::system::{home, quiet};

const TAIL: u64 = 256 * 1024; // the end of a conversation is enough to find its last model

/// claude-opus-5-5 -> Opus 5.5, claude-fable-5-1-20261001 -> Fable 5.1.
pub fn model_label(ident: &str) -> String {
    // Antigravity's: "gemini-4-neon-high" reads as "Gemini 4 Neon High".
    if ident.starts_with("gemini-") {
        return ident.split('-').map(|part| part[..1].to_uppercase() + &part[1..]).collect::<Vec<_>>().join(" ");
    }
    let parse = || {
        let rest = ident.strip_prefix("claude-")?;
        let mut parts: Vec<&str> = rest.split('-').collect();
        if parts.len() < 2 {
            return None;
        }
        let family = parts.remove(0);
        if family.is_empty() || !family.chars().all(|c| c.is_ascii_lowercase()) {
            return None;
        }
        if parts.last().is_some_and(|last| last.len() == 8 && last.chars().all(|c| c.is_ascii_digit())) {
            parts.pop();
        }
        let digits = |p: &&str| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit());
        match parts.as_slice() {
            [major] if digits(major) => Some((family, major.to_string(), None)),
            [major, minor] if digits(major) && digits(minor) && minor.len() <= 2 => {
                Some((family, major.to_string(), Some(minor.to_string())))
            }
            _ => None,
        }
    };
    match parse() {
        Some((family, major, minor)) => {
            let mut name = family.to_owned();
            name[..1].make_ascii_uppercase();
            match minor {
                Some(minor) => format!("{name} {major}.{minor}"),
                None => format!("{name} {major}"),
            }
        }
        None => ident.to_owned(),
    }
}

pub fn account_from(status: &Value) -> Option<Value> {
    if !status.get("loggedIn")?.as_bool()? {
        return None;
    }
    let kind = status.get("subscriptionType").and_then(Value::as_str).unwrap_or("");
    let plan = match kind.to_lowercase().as_str() {
        "pro" => "Pro".to_owned(),
        "max" => "Max".to_owned(),
        "team" => "Team".to_owned(),
        "enterprise" => "Enterprise".to_owned(),
        "free" => "Free".to_owned(),
        _ => {
            let mut plan = kind.to_owned();
            if let Some(first) = plan.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            plan
        }
    };
    Some(json!({"plan": plan, "email": status.get("email").and_then(Value::as_str).unwrap_or("")}))
}

/// {"plan": "Pro", "email": ...} for the signed-in account, or None.
pub fn account(claude: &str) -> Option<Value> {
    account_in(claude, None)
}

/// The same for an account with a login folder of its own.
pub fn account_in(claude: &str, home: Option<&Path>) -> Option<Value> {
    if !Path::new(claude).is_file() {
        return None;
    }
    let mut command = quiet(claude);
    if let Some(home) = home {
        command.env("CLAUDE_CONFIG_DIR", home);
    }
    let done = command.args(["auth", "status", "--json"]).stdin(Stdio::null()).output().ok()?;
    account_from(&serde_json::from_slice(&done.stdout).ok()?)
}

/// Where Claude Code keeps the conversations started in a folder.
pub fn conversations(folder: &Path, projects: Option<&Path>) -> PathBuf {
    let name: String =
        folder.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let top = projects.map(Path::to_path_buf).unwrap_or_else(|| home().join(".claude").join("projects"));
    top.join(name)
}

fn seconds(time: std::io::Result<std::time::SystemTime>) -> f64 {
    time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn last_model(text: &str) -> Option<String> {
    let marker = "\"model\":\"claude-";
    let at = text.rfind(marker)?;
    let start = at + "\"model\":\"".len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    let name = &rest[..end];
    name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-').then(|| name.to_owned())
}

/// The model of a session's conversation, or "" before its first answer. Its
/// conversation is the newest one created in its folder since it started;
/// other sessions may share the folder. A resumed task continues an older
/// one: then the newest one written to.
pub fn session_model(folder: &Path, since: f64, resumed: bool, projects: Option<&Path>) -> String {
    let Ok(entries) = fs::read_dir(conversations(folder, projects)) else { return String::new() };
    let files: Vec<(PathBuf, f64, f64)> = entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            Some((entry.path(), seconds(meta.created()), seconds(meta.modified())))
        })
        .collect();
    let mut chosen: Vec<_> = files.iter().filter(|f| f.1 >= since - 2.0).collect();
    if chosen.is_empty() && resumed {
        chosen = files.iter().filter(|f| f.2 >= since - 2.0).collect();
    }
    let Some(newest) = chosen.into_iter().max_by(|a, b| a.2.total_cmp(&b.2)) else { return String::new() };
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = fs::File::open(&newest.0)?;
        let size = file.metadata()?.len();
        file.seek(SeekFrom::Start(size.saturating_sub(TAIL)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read().ok().and_then(|bytes| last_model(&String::from_utf8_lossy(&bytes))).unwrap_or_default()
}

const MONTHS: [(&str, &str); 12] = [
    ("Jan", "janv."), ("Feb", "févr."), ("Mar", "mars"), ("Apr", "avr."), ("May", "mai"), ("Jun", "juin"),
    ("Jul", "juil."), ("Aug", "août"), ("Sep", "sept."), ("Oct", "oct."), ("Nov", "nov."), ("Dec", "déc."),
];

/// "Oct 31, 10:30pm (Europe/Paris)" -> "31 oct. 22:30"; as it is if unknown.
pub fn reset_time(text: &str) -> String {
    let parse = || {
        let month = MONTHS.iter().find(|(english, _)| text.starts_with(english))?.1;
        let rest = text.get(3..)?.strip_prefix(' ')?;
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let day: u32 = rest[..digits].parse().ok()?;
        let mut when = format!("{day} {month}");
        if let Some(time) = rest[digits..].strip_prefix(", ") {
            let clock = time.split_whitespace().next().unwrap_or("");
            let (clock, afternoon) = match (clock.strip_suffix("am"), clock.strip_suffix("pm")) {
                (Some(c), _) => (c, false),
                (_, Some(c)) => (c, true),
                _ => return Some(when),
            };
            let (hour, minute) = clock.split_once(':').unwrap_or((clock, "00"));
            let hour: u32 = hour.parse().ok()?;
            let hour = hour % 12 + if afternoon { 12 } else { 0 };
            when = format!("{when} {hour}:{minute}");
        }
        Some(when)
    };
    parse().unwrap_or_else(|| text.to_owned())
}

/// "session" -> "Session", "week (all models)" -> "Semaine", "week (Opus)" -> "Semaine · Opus".
pub fn limit_name(name: &str) -> String {
    let (base, detail) = name.split_once(" (").unwrap_or((name, ""));
    let base = base.trim();
    let label = match base.to_lowercase().as_str() {
        "session" => "Session".to_owned(),
        "week" => "Semaine".to_owned(),
        _ => {
            let mut label = base.to_owned();
            if let Some(first) = label.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            label
        }
    };
    let detail = detail.trim_end_matches(')');
    if detail.is_empty() || detail == "all models" { label } else { format!("{label} · {detail}") }
}

/// What /usage prints: "Current week (all models): 24% used · resets Nov 4, 8pm (Europe/Paris)".
pub fn parse_usage(text: &str) -> Vec<Value> {
    text.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("Current ")?;
            let (name, rest) = rest.split_once(": ")?;
            let (percent, rest) = rest.split_once("% used")?;
            let percent: u32 = percent.parse().ok()?;
            // Since 2.1.358 it also says how far the time went: "· 2h 53m of 5h · resets …".
            let resets = rest.split(" · ").find_map(|part| part.trim_start_matches(['·', ' ']).strip_prefix("resets ")).unwrap_or("").trim();
            Some(json!({"name": limit_name(name), "percent": percent, "resets": reset_time(resets)}))
        })
        .collect()
}

/// The plan's limits, or None. A local command: it spends nothing. Run in a
/// folder of its own, and not kept: Claude Code would save an empty conversation each
/// time, one every five minutes, among the player's.
pub fn usage(claude: &str, folder: &Path) -> Option<Vec<Value>> {
    usage_in(claude, folder, None)
}

/// The same for an account with a login folder of its own.
pub fn usage_in(claude: &str, folder: &Path, home: Option<&Path>) -> Option<Vec<Value>> {
    if !Path::new(claude).is_file() {
        return None;
    }
    fs::create_dir_all(folder).ok()?;
    let mut command = quiet(claude);
    if let Some(home) = home {
        command.env("CLAUDE_CONFIG_DIR", home);
    }
    let done = command
        .args(["-p", "/usage", "--output-format", "json", "--no-session-persistence"])
        .current_dir(folder)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let answer: Value = serde_json::from_slice(&done.stdout).ok()?;
    let limits = parse_usage(answer.get("result")?.as_str()?);
    (!limits.is_empty()).then_some(limits)
}

/// Brings Claude Code up to date, without a window: Ok with what came of it, or why not.
pub fn update(claude: &str) -> Result<String, String> {
    if !std::path::Path::new(claude).is_file() {
        return Err("Claude Code n'est pas installé.".to_owned());
    }
    crate::antigravity::run_update(claude).map(|said| update_words(&said))
}

/// What `claude update` answers, for the player; as it is when it is not known.
fn update_words(said: &str) -> String {
    let version = said.split(|c: char| !c.is_ascii_digit() && c != '.').map(|word| word.trim_matches('.'))
        .rfind(|word| word.split('.').count() == 3);
    let lower = said.to_lowercase();
    match version {
        Some(version) if lower.contains("up to date") => format!("Claude Code est déjà à jour ({version})."),
        Some(version) if lower.contains("updated") => format!("Claude Code est passé en {version}. Une session déjà ouverte garde l'ancienne version jusqu'à sa réouverture."),
        _ => said.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_update_of_claude_code_says() {
        assert_eq!(update_words("Claude Code is up to date (2.1.358)"), "Claude Code est déjà à jour (2.1.358).");
        assert!(update_words("Successfully updated from 2.1.353 to version 2.1.358").starts_with("Claude Code est passé en 2.1.358."));
        assert_eq!(update_words("Something else 2.1.358"), "Something else 2.1.358");
        assert_eq!(update_words(""), "");
        assert!(update("C:/nowhere/claude.exe").is_err());
    }

    #[test]
    fn model_names() {
        assert_eq!(model_label("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(model_label("claude-fable-5-1-20261001"), "Fable 5.1");
        assert_eq!(model_label("claude-haiku-5"), "Haiku 5");
        assert_eq!(model_label("gpt-5"), "gpt-5");
        assert_eq!(model_label(""), "");
    }

    #[test]
    fn where_conversations_live() {
        let found = conversations(Path::new(r"C:\Users\LEJ\.atelier\work\tache-1"), Some(Path::new("top")));
        assert_eq!(found, Path::new("top").join("C--Users-LEJ--atelier-work-tache-1"));
    }

    #[test]
    fn the_sessions_own_conversation() {
        let top = std::env::temp_dir().join(format!("atelier-claude-{}", crate::system::random_id()));
        let folder = Path::new(r"C:\w");
        let keep = conversations(folder, Some(&top));
        fs::create_dir_all(&keep).unwrap();
        let start = crate::system::now();
        assert_eq!(session_model(folder, start, false, Some(&top)), "");
        fs::write(keep.join("a.jsonl"), "{\"model\":\"claude-sonnet-5-5\"}\n{\"model\":\"claude-opus-5-5\"}\n").unwrap();
        assert_eq!(session_model(folder, start, false, Some(&top)), "claude-opus-5-5", "the last one wins");
        assert_eq!(session_model(folder, start + 100.0, false, Some(&top)), "", "older than the session");
        assert_eq!(session_model(folder, start + 100.0, true, Some(&top)), "", "not written since it resumed");
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn plan_usage() {
        let text = "Current session: 12% used · resets Oct 31, 10:30pm (Europe/Paris)\n\
                    Current week (all models): 24% used · resets Nov 4, 8pm (Europe/Paris)\n\
                    Current week (Opus): 3% used\nnoise\nCurrent x: y% used\n";
        let limits = parse_usage(text);
        assert_eq!(limits.len(), 3);
        let newer = parse_usage("Current session: 33% used · 2h 53m of 5h · resets Dec 25, 6:10pm (Europe/Paris)\nCurrent week (all models): 17% used · day 2 of 7 · resets Dec 30, 8pm (Europe/Paris)");
        assert_eq!(newer[0], json!({"name": "Session", "percent": 33, "resets": "25 déc. 18:10"}));
        assert_eq!(newer[1], json!({"name": "Semaine", "percent": 17, "resets": "30 déc. 20:00"}));
        assert_eq!(limits[0], json!({"name": "Session", "percent": 12, "resets": "31 oct. 22:30"}));
        assert_eq!(limits[1], json!({"name": "Semaine", "percent": 24, "resets": "4 nov. 20:00"}));
        assert_eq!(limits[2], json!({"name": "Semaine · Opus", "percent": 3, "resets": ""}));
    }

    #[test]
    fn reset_times() {
        assert_eq!(reset_time("Nov 4, 12am (X)"), "4 nov. 0:00");
        assert_eq!(reset_time("Nov 4, 12pm (X)"), "4 nov. 12:00");
        assert_eq!(reset_time("Dec 25"), "25 déc.");
        assert_eq!(reset_time("soon"), "soon");
    }

    #[test]
    fn the_account() {
        assert_eq!(account_from(&json!({"loggedIn": false})), None);
        assert_eq!(account_from(&json!({"loggedIn": true, "subscriptionType": "pro", "email": "a@b"})),
                   Some(json!({"plan": "Pro", "email": "a@b"})));
        assert_eq!(account_from(&json!({"loggedIn": true, "subscriptionType": "ultra"})),
                   Some(json!({"plan": "Ultra", "email": ""})));
    }
}
