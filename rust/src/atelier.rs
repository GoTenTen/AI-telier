//! The Atelier itself: projects, tasks (one AI session per task, side by side,
//! each on its own branch), local agents, the model. The window (ui.rs) and the
//! conductors' tools (route, then mcp.rs) both drive this.
//!
//! The only trace it leaves in a project is one git branch per task or agent,
//! atelier/<id>.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::antigravity;
use crate::backend::Backend;
use crate::chat::Menu;
use crate::claude_info;
use crate::config::{self, Paths};
use crate::mcp::{AGENT_TOOLS, BLENDER_LOOKING, CHIEF_TOOLS, MISSION_TOOLS, STEPS_TOOL, MOCKUP_TOOL, SUPER_TOOLS};
use crate::opencode::{Agent, AgentSetup, Helper, MAX_HELPS, QUIET as AGENT_QUIET, test_forms};
use crate::projects::{self, Projects, command_of};
use crate::system::{git, git_bash, git_value, head, new_ident, now, quiet, tail};
use crate::terminal::{Spec, Terminal, Wake};

const AGENT_NOTES: &str = include_str!("../assets/agent.md");
const LUAU_NOTES: &str = include_str!("../assets/luau.md");
const CONDUCTOR: &str = include_str!("../assets/conductor.md");

pub const CLAUDE_MODELS: [(&str, &str); 5] = [("", "par défaut"), ("opus", "Opus 5.6"), ("sonnet", "Sonnet 5.6"), ("haiku", "Haiku 5.5"), ("claude-fable-5-1", "Fable 5.1")];
pub const CLAUDE_EFFORTS: [(&str, &str); 6] = [("", "par défaut"), ("low", "bas"), ("medium", "moyen"), ("high", "haut"), ("xhigh", "très haut"), ("max", "max")];
// A local agent's effort is how many minutes it may work before giving up.
pub const AGENT_EFFORTS: [(&str, &str, u32); 3] = [("low", "bas", 10), ("medium", "moyen", 30), ("high", "haut", 60)];

const TITLE_LIMIT: usize = 60;
/// What the short title of a task is asked with.
const TITLE_ASK: &str = "Write a short title for this task, as a label on a button: 2 to 6 words, in the language of the task, \
no quotes, no final period, no emoji. Answer with the title only.";

/// The title in what the model said: its first line, without quotes or a final
/// period, cut if too long. None if it said nothing usable.
pub fn short_title(said: &str) -> Option<String> {
    let line = said.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line.trim_start_matches(['#', '*', ' ']).trim_start_matches("Title:").trim_start_matches("Titre :").trim();
    let line = line.trim_matches(|c: char| matches!(c, '"' | '\'' | '«' | '»' | '*' | '`' | ' ')).trim_end_matches('.').trim();
    if line.is_empty() {
        return None;
    }
    Some(if line.chars().count() > 48 { format!("{}…", head(line, 47).trim_end()) } else { line.to_owned() })
}
const IMAGE_LIMIT: usize = 10 * 1024 * 1024;
pub const IMAGE_COUNT: usize = 10;
const USAGE_EVERY: f64 = 300.0;

/// How long a command its chief approved may run.
const REQUEST_LIMIT: u64 = 600;
/// How long a mission's confined Python or Blender may run.
pub const CONFINED_LIMIT: u64 = 300;

/// Why a mission's command can never run, even if its chief says yes. Not a
/// wall (a script can hide anything), the chief reads each command too.
pub fn forbidden(command: &str) -> Option<&'static str> {
    const GIT: [&str; 11] = ["push", "merge", "rebase", "reset", "clean", "checkout", "switch", "worktree", "remote", "config", "filter-branch"];
    const OTHERS: [&str; 10] = ["rmdir", "rd", "del", "erase", "format", "shutdown", "reboot", "mkfs", "reg", "sudo"];
    let lower = command.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| c.is_whitespace() || ";&|()`$\"'<>".contains(c)).filter(|w| !w.is_empty()).collect();
    let named = |word: &str, name: &str| word == name || word.strip_suffix(".exe") == Some(name);
    if let Some(at) = words.iter().position(|w| named(w, "git"))
        && words[at..].iter().any(|w| GIT.contains(w)) {
        return Some("a mission stays on its branch: no push, no merge, nothing that rewrites history or changes git's settings");
    }
    if words.iter().enumerate().any(|(at, w)| named(w, "rm") && (at == 0 || !named(words[at - 1], "git"))) {
        return Some("no deleting with rm: use git rm, which can be undone");
    }
    if words.iter().any(|w| OTHERS.iter().any(|name| named(w, name))) {
        return Some("this command can do damage outside the mission's copy");
    }
    None
}

/// Programs that run whatever they are given: never allowed alone.
const PROGRAMS: [&str; 16] = ["bash", "sh", "zsh", "python", "python3", "py", "node", "deno", "powershell", "pwsh", "cmd", "blender",
                             "git", "npx", "lua", "luau"];

/// A command's program, lowercased and without its folder nor `.exe`, and
/// where the rest starts: a program by its full path, quoted (spaces and all)
/// or not, is still that program.
fn program_of(command: &str) -> (String, usize) {
    let (first, rest_at) = match command.chars().next() {
        Some(quote @ ('"' | '\'')) => match command[1..].find(quote) {
            Some(end) => (&command[1..=end], end + 2),
            None => (&command[1..], command.len()),
        },
        _ => (command.split(' ').next().unwrap_or(""), command.find(' ').unwrap_or(command.len())),
    };
    let program = first.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
    (program.trim_end_matches(".exe").to_owned(), rest_at)
}

/// Why a command cannot be allowed for good, if it cannot: what a mission
/// must never do, a line that runs more than its words, or a program alone
/// or with its own way to run any code.
pub fn too_wide(rule: &str) -> Option<String> {
    const ANY_CODE: [&str; 7] = ["-c", "-e", "--eval", "-command", "-encodedcommand", "--python-expr", "--python"];
    if rule.is_empty() {
        return Some("une commande vide autoriserait tout".to_owned());
    }
    if let Some(reason) = forbidden(rule) {
        return Some(format!("jamais pour un super agent : {reason}"));
    }
    if antigravity::plain_parts(rule).is_none_or(|parts| parts.len() != 1) {
        return Some("une seule commande, sans ; & | > ni $ : elle lancerait autre chose que ce qu'elle dit".to_owned());
    }
    let lowered = rule.to_lowercase();
    let (program, rest_at) = program_of(&lowered);
    let program = program.as_str();
    let words: Vec<&str> = lowered[rest_at.min(lowered.len())..].split_whitespace().collect();
    if words.is_empty() && PROGRAMS.contains(&program) {
        return Some(format!("« {program} » seul autoriserait n'importe quoi : écris aussi ce qu'il lance (par exemple « bash tools/test.sh »)"));
    }
    if PROGRAMS.contains(&program) && words.iter().any(|word| ANY_CODE.iter().any(|flag| word == flag || word.starts_with(&format!("{flag}=")))) {
        return Some("cela lancerait n'importe quel code : c'est la case « Python et Blender » qui le permet, dans un cadre fermé".to_owned());
    }
    None
}

/// How a command is counted among the requests: its program and, unless it
/// is an option, the word after (`cargo test`, `python tools/check.py`). A
/// program that runs whatever it is given keeps its options up to what it
/// runs (`python -u tools/check.py`). Always the start of the command as
/// written, so a rule made of it lets every command of the group through.
pub fn request_family(command: &str) -> String {
    let command = command.split_whitespace().collect::<Vec<_>>().join(" ");
    let (program, program_end) = program_of(&command);
    let plain = |word: &str| !word.starts_with('-') && word.chars().all(|c| c.is_alphanumeric() || "._/\\:-".contains(c));
    let mut family = command[..program_end.min(command.len())].to_owned();
    for word in command[program_end.min(command.len())..].split_whitespace() {
        if !plain(word) && !(PROGRAMS.contains(&program.as_str()) && word.starts_with('-')) {
            break;
        }
        family = format!("{family} {word}");
        if plain(word) {
            break;
        }
    }
    if family.split(' ').last().is_some_and(|last| last.starts_with('-')) {
        // Options and nothing they run: the program alone.
        return command[..program_end.min(command.len())].to_owned();
    }
    family
}

/// How many times a group of commands is asked before the window offers to allow it for good.
pub const OFTEN_ASKED: u64 = 10;

/// Whether one of the rules already lets this command through: the rule
/// itself, or the rule with more words after.
pub fn allowed_by(rules: &[String], command: &str) -> bool {
    let command = command.split_whitespace().collect::<Vec<_>>().join(" ");
    rules.iter().any(|rule| command == *rule || command.starts_with(&format!("{rule} ")))
}

/// Antigravity's files in a copy stay out of its commits.
fn keep_agents_out_of_git(folder: &Path) {
    let exclude = git_value(&["rev-parse", "--git-path", "info/exclude"], folder);
    if !exclude.is_empty() {
        let exclude = if Path::new(&exclude).is_absolute() { PathBuf::from(&exclude) } else { folder.join(&exclude) };
        let known = fs::read_to_string(&exclude).unwrap_or_default();
        if !known.lines().any(|line| line == ".agents/") {
            let _ = fs::write(&exclude, format!("{known}\n.agents/\n"));
        }
    }
}

/// How long Claude Code is given to attach a picture before the words follow.
const PICTURE_WAIT: Duration = Duration::from_millis(2500);

/// Writes where a picture is at a session's prompt: Claude Code attaches it from
/// the path alone, Antigravity needs to be told to look.
fn show_picture(terminal: &Terminal, file: &Path) {
    let shown = file.to_string_lossy();
    let shown = if shown.contains(' ') { format!("\"{shown}\"") } else { shown.into_owned() };
    crate::view::paste(terminal, &if terminal.spec.kind == "antigravity" { format!("{}{shown}", crate::chat::LOOK) } else { shown });
    terminal.write(b" ".to_vec()); // apart from the paste, or Claude Code no longer sees a path
}

/// One line for the chief's console: nothing a console would read as a key or a command.
fn console_block(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() || *c == '\n').collect()
}

fn drafts_in(path: &Path) -> Value {
    config::read_kept(path, Value::is_object).unwrap_or(Value::Null)
}

/// A kept list, empty when there is none or its file was put aside.
fn kept_list(path: &Path) -> Vec<Value> {
    match config::read_kept(path, Value::is_array) {
        Some(Value::Array(list)) => list,
        _ => Vec::new(),
    }
}

/// Waits for a session's menu to be as wanted. False if it is not in three seconds.
fn menu_gets(terminal: &Terminal, wanted: impl Fn(&Menu) -> bool) -> bool {
    let since = std::time::Instant::now();
    while since.elapsed() < Duration::from_secs(3) {
        if crate::chat::menu(&terminal.screen_text()).is_some_and(|menu| wanted(&menu)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    false
}

/// Down to the line after the choices, then Enter.
fn goes_on(terminal: &Terminal) {
    let Some(menu) = crate::chat::menu(&terminal.screen_text()) else { return };
    for at in menu.at..menu.options.len() {
        terminal.write(b"\x1b[B".to_vec());
        if !menu_gets(terminal, |now| now.at == at + 1) {
            return;
        }
    }
    terminal.write(b"\r".to_vec());
}

/// Whether a session waits for the player's answer to a question or a menu of its program.
pub(crate) fn stopped_on_a_question(terminal: &Terminal) -> bool {
    let screen = terminal.screen_text();
    crate::terminal::asks_the_player(&screen) || crate::chat::menu(&screen).is_some()
}

/// Whether a file was written after a moment, in seconds since 1970.
fn written_since(path: &Path, moment: f64) -> bool {
    fs::metadata(path).and_then(|m| m.modified()).ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|at| at.as_secs_f64() >= moment)
}

/// Writes in a console as if pasted and sent: Enter apart from the paste, or it joins it.
fn send_message(terminal: &Arc<Terminal>, text: &str) {
    terminal.write(format!("\x1b[200~{text}\x1b[201~").into_bytes());
    let terminal = terminal.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        terminal.write(b"\r".to_vec());
    });
}

/// Once an Antigravity session shows its prompt: connects its tools, which it
/// only does for a turn after /mcp was opened, then sends its first message. It
/// shows no prompt while it asks whether to trust the folder: that answer is the player's.
fn prepare_antigravity(terminal: Arc<Terminal>, first_message: Option<String>) {
    std::thread::spawn(move || {
        let wait_for = |what: &str, seconds: u64| {
            let started = std::time::Instant::now();
            while started.elapsed().as_secs() < seconds {
                if !terminal.alive() {
                    return false;
                }
                if terminal.screen_text().contains(what) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            false
        };
        if !wait_for("for shortcuts", 3600) {
            return;
        }
        terminal.write(b"/mcp".to_vec());
        std::thread::sleep(Duration::from_millis(300));
        terminal.write(b"\r".to_vec());
        wait_for("Tools:", 20);
        terminal.write(b"\x1b".to_vec());
        wait_for("for shortcuts", 5);
        std::thread::sleep(Duration::from_millis(300));
        if let Some(message) = first_message {
            send_message(&terminal, &message);
        }
    });
}

fn console_line(text: &str, limit: usize) -> String {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let flat = flat.trim();
    if flat.chars().count() > limit { format!("{}…", head(flat, limit)) } else { flat.to_owned() }
}

/// Super agents allowed at once: 2 by default, 3 at most, so the accounts are not overused.
pub const SUPER_LIMITS: [usize; 2] = [2, 3];
/// What tells a free session's tools which one they are in.
pub const SESSION_VAR: &str = "ATELIER_SESSION";

/// Whether a session runs with an account's environment, its own name aside.
fn same_account(session: &HashMap<String, String>, account: &HashMap<String, String>) -> bool {
    session.iter().filter(|(key, _)| *key != SESSION_VAR).count() == account.len() && account.iter().all(|(key, value)| session.get(key) == Some(value))
}

/// A Claude model as the sessions' list has it, or none for the usual one.
fn known_model(model: Option<&str>) -> Answer<Option<&str>> {
    let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) else { return Ok(None) };
    if CLAUDE_MODELS.iter().any(|(id, _)| *id == model) {
        return Ok(Some(model));
    }
    let known: Vec<&str> = CLAUDE_MODELS.iter().map(|(id, _)| *id).filter(|id| !id.is_empty()).collect();
    bad(format!("unknown model: {model}. Known: {}", known.join(", ")))
}

/// Which session an agent answers to: the super agent it works for, or the session that asked for it.
fn led_by(task: &Value) -> String {
    task["parent"].as_str().or(task["asked_by"].as_str()).unwrap_or("").to_owned()
}

/// Sub agents one super agent may have at work at once: they spend the Claude quota.
const SUBAGENTS_OF_ONE: usize = 3;

const SUPER_RULES: &str = concat!(include_str!("../assets/mission.md"), include_str!("../assets/short.md"));

/// A mission's rules, in the words of the program it runs in.
fn mission_rules(provider: &str) -> String {
    let claude = provider == "claude";
    SUPER_RULES
        .replace("{session}", if claude { "a Claude Code session" } else { "an Antigravity session" })
        .replace("{shell}", if claude { "in Git Bash" } else { "in PowerShell" })
        .replace("{own}", if claude { ".claude" } else { ".agents" })
        .replace("{tools}", if claude { "as the tools named mcp__atelier__..." } else { "through call_mcp_tool (ServerName \"atelier\")" })
        .replace("{images}", if claude { "Images are kept out of your copy, where you can read them." } else { "Images are kept in .agents/screens in your copy, out of git." })
}
/// How a session keeps the list of steps its card shows: Antigravity has a tool of its own for it.
const STEPS_BRIEF: &str = include_str!("../assets/steps.md");
/// How a session shows a page it made: in the window, never in a browser.
const MOCKUP_BRIEF: &str = include_str!("../assets/mockup.md");
const STEPS_BRIEF_AGY: &str = "Your steps (update_steps) show on your card in the Ai-telier: write their titles in French, 2 to 5 words, and keep them up to date.";
const CHIEF_BRIEF: &str = include_str!("../assets/chief.md");
/// A sub agent's rules, then how it writes: few words, its chief needs no more.
const SUBAGENT_BRIEF: &str = concat!(include_str!("../assets/subagent.md"), include_str!("../assets/short.md"));

pub const DELEGATE: &str = "Local agents: the atelier tools (spawn_agent, list_agents, agent_log, agent_diff, stop_agent, \
discard_agent) run a local model (Bonsai 27B, through OpenCode) on the user's graphics card, for free, \
one at a time: the others wait their turn. The model only runs when the user starts it: if \
spawn_agent says it is off, do that piece yourself, and never start it. Claude subagents (the Agent tool) spend the user's paid \
quota: delegate to local agents first. \
One local agent per major feature, in single file: never two at once. Spawn the next one only once \
the previous one is done, reviewed and merged (or discarded), so each starts from the last result and \
the history reads one feature after another. Give each a title of 3 to 6 words naming its feature: \
the user reads it on the agent's column. Give each ONE precise piece of work: the files to read and \
change, the expected result, and how to check it (it can run the project's tests). Its memory is \
small: past about 3 files or 40 000 characters to understand, OpenCode sums up the conversation, the \
agent forgets the files and reads them again, round and round, without writing (a 6-group test suite \
over 8 files failed that way). Keep each piece to 1 or 2 files to change and few to read: split a big \
piece into several agents (one test group each), and paste into its instructions the few signatures, \
lines or values it needs instead of sending it to read long files. Write its \
instructions in English. Commit your own work before spawning one: it starts from your branch's last \
commit. Wait for an agent with wait_agent: it returns the moment the agent is done, failed or \
stopped (call it again while it says the agent still works); never wait for a commit on its branch, \
a failed agent makes none. When one is done, read agent_diff; if it is right, bring it in with \
`git merge --no-edit atelier/<its id>`, then discard_agent; if it is wrong, discard it and do that \
piece yourself. Use a Claude subagent only for a piece a local agent failed at, or one too big or too \
subtle for a small model. In your final report, list the local agents by title and say what each did.";

#[derive(Debug, PartialEq)]
pub enum Problem {
    NotFound,
    Bad(String),
    /// The folder is not a git repository with a commit yet: the window offers to make it one.
    NeedsGit(String),
}

impl From<String> for Problem {
    fn from(text: String) -> Self {
        Problem::Bad(text)
    }
}

impl From<&str> for Problem {
    fn from(text: &str) -> Self {
        Problem::Bad(text.to_owned())
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Problem::NotFound => write!(f, "no such agent"),
            Problem::Bad(text) | Problem::NeedsGit(text) => write!(f, "{text}"),
        }
    }
}

pub type Answer<T = Value> = Result<T, Problem>;

fn bad<T>(text: impl Into<String>) -> Answer<T> {
    Err(Problem::Bad(text.into()))
}

/// What a task changed since it started.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    /// Its commits' subjects, the newest first.
    pub commits: Vec<String>,
    pub files: Vec<FileChange>,
    /// Where "Fusionner" puts it.
    pub base_branch: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileChange {
    pub path: String,
    /// Its old name, when it was renamed.
    pub was: Option<String>,
    /// 'A' added, 'M' modified, 'D' deleted, 'R' renamed.
    pub kind: char,
    pub added: usize,
    pub removed: usize,
    pub binary: bool,
    /// Its lines from the first "@@" on.
    pub lines: Vec<String>,
}

/// What a copy changed since `base`, new files included.
fn changes_in(root: &Path, base: &str, base_branch: &str) -> Answer<Changes> {
    git(&["add", "-A", "-N"], root)?; // new files show too, nothing is staged
    let log = git(&["log", "--format=%s", &format!("{base}..HEAD")], root)?;
    let diff = git(&["-c", "core.quotePath=false", "diff", "--find-renames", base], root)?;
    Ok(Changes {
        commits: log.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect(),
        files: split_diff(&diff),
        base_branch: base_branch.to_owned(),
    })
}

/// What a copy left unsaved is committed on its branch, then that branch is
/// merged into `into` in the project's own folder. Nothing moves when the
/// folder is on another branch or the merge cannot be made cleanly.
fn merge_branch(repo: &Path, root: &Path, branch: &str, into: &str, title: &str) -> Answer<()> {
    if into.is_empty() {
        return bad("ce travail est parti d'un commit sans branche : rien où le fusionner");
    }
    let open = git_value(&["branch", "--show-current"], repo);
    if open != into {
        return bad(format!("le dossier du projet est sur « {open} », pas sur « {into} » : repasse sur « {into} » puis réessaie"));
    }
    git(&["add", "-A"], root)?;
    if git(&["diff", "--cached", "--quiet"], root).is_err() {
        git(&["commit", "-q", "-m", &format!("Ai-telier : {title}")], root)?;
    }
    if let Err(problem) = git(&["merge", "--no-edit", branch], repo) {
        let _ = git(&["merge", "--abort"], repo);
        let first = problem.lines().next().unwrap_or("").to_owned();
        return bad(format!("la fusion dans « {into} » n'a pas pu se faire, rien n'a changé : {first}"));
    }
    Ok(())
}

/// `git diff`'s text, one entry per file.
pub fn split_diff(text: &str) -> Vec<FileChange> {
    let mut files: Vec<FileChange> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            // "a/x b/x": the new name is after the last " b/".
            let path = rest.rfind(" b/").map(|at| rest[at + 3..].to_owned()).unwrap_or_else(|| rest.to_owned());
            files.push(FileChange { path, was: None, kind: 'M', added: 0, removed: 0, binary: false, lines: Vec::new() });
            continue;
        }
        let Some(file) = files.last_mut() else { continue };
        let in_hunks = !file.lines.is_empty();
        if in_hunks || line.starts_with("@@") {
            if line.starts_with('+') {
                file.added += 1;
            } else if line.starts_with('-') {
                file.removed += 1;
            }
            file.lines.push(line.to_owned());
        } else if line.starts_with("new file mode") {
            file.kind = 'A';
        } else if line.starts_with("deleted file mode") {
            file.kind = 'D';
        } else if let Some(old) = line.strip_prefix("rename from ") {
            file.kind = 'R';
            file.was = Some(old.to_owned());
        } else if let Some(new) = line.strip_prefix("rename to ") {
            file.path = new.to_owned();
        } else if let Some(new) = line.strip_prefix("+++ b/") {
            file.path = new.to_owned();
        } else if line.starts_with("Binary files") {
            file.binary = true;
        }
    }
    files
}

/// Who runs a session: a program and a signed-in account of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub provider: String, // claude, antigravity
    pub home: Option<PathBuf>,
}

impl Account {
    fn env(&self) -> HashMap<String, String> {
        let mut env = HashMap::new();
        if let Some(home) = &self.home {
            env.insert("CLAUDE_CONFIG_DIR".to_owned(), home.to_string_lossy().into_owned());
        }
        env
    }
}

struct Slots {
    free: Mutex<usize>,
    freed: Condvar,
}

impl Slots {
    fn take(&self) {
        let mut free = self.free.lock().unwrap();
        while *free == 0 {
            free = self.freed.wait(free).unwrap();
        }
        *free -= 1;
    }

    fn give(&self) {
        *self.free.lock().unwrap() += 1;
        self.freed.notify_one();
    }
}

#[derive(Default, Clone)]
struct Stats {
    commits: u64,
    changes: u64,
    /// Lines added and removed since it started, committed or not.
    lines: (u64, u64),
}

/// The lines of `git diff --shortstat`: " 3 files changed, 12 insertions(+), 4 deletions(-)".
fn lines_of(said: &str) -> (u64, u64) {
    let of = |word: &str| said.split(',').find(|part| part.contains(word)).and_then(|part| part.split_whitespace().next()?.parse().ok()).unwrap_or(0);
    (of("insertion"), of("deletion"))
}

pub struct Atelier {
    pub paths: Paths,
    config: Mutex<Value>,
    pub backend: Backend,
    pub projects: Projects,
    opencode: Vec<String>,
    helper: Helper,
    titler: Helper,
    /// Itself, for the work it hands to a thread.
    me: std::sync::Weak<Atelier>,
    agents: Mutex<Vec<Arc<Agent>>>,
    slots: Slots,
    terminals: Mutex<Vec<Arc<Terminal>>>,
    tasks: Mutex<Vec<Value>>,
    /// The free sessions kept with a name, running or paused.
    free_sessions: Mutex<Vec<Value>>,
    stats: Mutex<HashMap<String, Stats>>,
    account: Mutex<Option<Value>>,
    usage: Mutex<Option<Value>>,
    /// The limits of the Claude accounts added to the first one, by their id.
    added_usage: Mutex<HashMap<String, Vec<Value>>>,
    usage_now: AtomicBool,
    gpu: Mutex<(f64, Option<Value>)>,
    processor: Mutex<(Option<(u64, u64)>, Option<f64>)>,
    requests: Mutex<Vec<Value>>,
    /// Held from the copy of the state to the end of its write, so that the last
    /// one saved is the newest. Taken before the state's own lock.
    saving: Mutex<()>,
    /// Each project's groups of commands asked, and how often: see `request_family`.
    request_counts: Mutex<Vec<Value>>,
    mission_settings: Option<Value>,
    sound: Sounds,
    pub clipboard: ClipboardReader,
    microphone: crate::voice::Microphone,
    dictation: Mutex<Option<Dictation>>,
    dictation_problem: Mutex<Option<String>>,
    dictated: Mutex<Option<(String, String)>>,
    answered_at: Mutex<f64>,
    /// The hidden Blender's change last looked at by a session: a session's
    /// model is saved only once its last change has been seen.
    blender_looked: Mutex<Option<u64>>,
    chosen_chief: Mutex<Option<String>>,
    /// What is still to say to whoever leads an agent: the super agent that started it ("" for the chief), and the line.
    unread_reports: Mutex<Vec<(String, String)>>,
    /// A chief's messages for agents stopped on a question, in order: the agent's task, and the line.
    kept_messages: Mutex<Vec<(String, String)>>,
    /// What the sessions running now write, by panel: agents' results, and tokens.
    followed: Mutex<HashMap<String, crate::chat::Follower>>,
    logins: Mutex<HashMap<String, Value>>,
    agy_usage: Mutex<Vec<Value>>,
    /// The tokens of the last days, for the file that says what a plan is worth.
    ledger: Mutex<crate::quota::Ledger>,
    /// The last `agy update`: {"running", "ok", "said", "at"}.
    agy_update: Mutex<Value>,
    claude_update: Mutex<Value>,
    /// How the app's own update goes, as `update::state` says it.
    pub app_update: Mutex<Value>,
    /// Each project's GitHub as last read, and when: {project: (at, reading)}.
    github: Mutex<HashMap<String, (f64, Value)>>,
    pub blender_port: u16,
    /// Blender being made ready (its add-on put in, then opened), and what went wrong.
    blender_busy: AtomicBool,
    blender_said: Mutex<String>,
    /// Blender without a window, started for the Blender panel: the Ai-telier's to stop.
    blender_hidden: Mutex<Option<std::process::Child>>,
    /// Blender's window, as last opened by the Ai-telier: watched, never closed by it.
    blender_window: Mutex<Option<std::process::Child>>,
    /// Whether the Blender panel is open, by the player or by a session's tool.
    blender_pane: AtomicBool,
    agy_models: Mutex<Vec<Value>>,
    reading_logins: AtomicBool,
    wake: Mutex<Wake>,
    pub port: AtomicU16,
    pub show: AtomicBool,
    /// Whether the window is in front, as it last saw. Behind other windows, or
    /// folded away, nothing moves for show and the sessions are drawn less often.
    pub front: AtomicBool,
    /// Set once the new program is started after an update: the window closes.
    pub quitting: AtomicBool,
    exe: PathBuf,
}

pub struct Options {
    pub opencode: Option<Vec<String>>,
    pub helper: Option<Helper>,
    pub rojo_answers: projects::Check,
    pub studio_open: projects::Check,
    pub exe: PathBuf,
    /// More settings for a mission: only the tests have any.
    pub mission_settings: Option<Value>,
    pub sound: Sounds,
    pub clipboard: ClipboardReader,
    pub microphone: crate::voice::Microphone,
    /// Where Blender's add-on listens: the tests have their own.
    pub blender_port: u16,
    /// Writes a task's short title from its text. By default Claude Haiku, on the
    /// player's plan; the tests hand over their own.
    pub titler: Option<Helper>,
}

/// One dictation at a time, into the session it started in, or into a window's text.
struct Dictation {
    /// The session's id, or the key of the window's text (see `toggle_text_dictation`).
    terminal: String,
    stop: Arc<AtomicBool>,
    writing: bool,
    heard: Arc<Mutex<Vec<i16>>>,
}

/// Reads the clipboard. The tests hand over their own, and leave the player's alone.
pub type ClipboardReader = Arc<dyn Fn() -> crate::view::Copied + Send + Sync>;

/// Plays a sound. The tests listen instead, in silence.
pub type Sounds = Arc<dyn Fn(crate::sounds::Sound, u8) + Send + Sync>;

impl Default for Options {
    fn default() -> Self {
        Self {
            opencode: None,
            helper: None,
            rojo_answers: Arc::new(projects::rojo_answers),
            studio_open: Arc::new(projects::studio_open),
            exe: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("Ai-telier.exe")),
            mission_settings: None,
            sound: Arc::new(crate::sounds::play),
            clipboard: Arc::new(crate::view::read_clipboard),
            microphone: Arc::new(|stop, heard| crate::voice::record(stop, heard)),
            blender_port: crate::blender::PORT,
            titler: None,
        }
    }
}

impl Atelier {
    pub fn new(paths: Paths, options: Options) -> Arc<Self> {
        let config = config::load(&paths);
        let backend = Backend::new(&config);
        let parallel = config["llama"]["parallel"].as_u64().unwrap_or(1).max(1) as usize;
        let opencode = options.opencode.unwrap_or_else(|| vec![config["opencode"].as_str().unwrap_or("").to_owned()]);
        let tasks = load_tasks(&paths);
        let free_sessions = load_free_sessions(&paths);
        let requests = load_requests(&paths);
        let request_counts = kept_list(&paths.data.join("request_counts.json"));
        for (name, text) in [("agent.md", AGENT_NOTES), ("luau.md", LUAU_NOTES)] {
            let folder = paths.data.join("notes");
            let _ = fs::create_dir_all(&folder);
            let _ = fs::write(folder.join(name), text);
        }
        Arc::new_cyclic(|me: &std::sync::Weak<Atelier>| {
            let helper: Helper = options.helper.unwrap_or_else(|| {
                let me = me.clone();
                Arc::new(move |question: &str| match me.upgrade() {
                    Some(atelier) => atelier.ask_claude(question),
                    None => Err("the Ai-telier has stopped".to_owned()),
                })
            });
            let titler: Helper = options.titler.unwrap_or_else(|| {
                let me = me.clone();
                Arc::new(move |question: &str| match me.upgrade() {
                    Some(atelier) => atelier.ask_claude_with(question, "haiku", Duration::from_secs(90)),
                    None => Err("the Ai-telier has stopped".to_owned()),
                })
            });
            Self {
                projects: Projects::new(&paths.data, options.rojo_answers, options.studio_open),
                paths,
                backend,
                opencode,
                helper,
                titler,
                me: me.clone(),
                agents: Mutex::new(Vec::new()),
                slots: Slots { free: Mutex::new(parallel), freed: Condvar::new() },
                terminals: Mutex::new(Vec::new()),
                tasks: Mutex::new(tasks),
                free_sessions: Mutex::new(free_sessions),
                stats: Mutex::new(HashMap::new()),
                account: Mutex::new(None),
                usage: Mutex::new(None),
                added_usage: Mutex::default(),
                usage_now: AtomicBool::new(false),
                gpu: Mutex::new((0.0, None)),
                processor: Mutex::new((None, None)),
                requests: Mutex::new(requests),
                saving: Mutex::new(()),
                request_counts: Mutex::new(request_counts),
                chosen_chief: Mutex::new(None),
                unread_reports: Mutex::new(Vec::new()),
                kept_messages: Mutex::new(Vec::new()),
                followed: Default::default(),
                logins: Mutex::new(HashMap::new()),
                agy_usage: Mutex::new(Vec::new()),
                ledger: Mutex::default(),
                agy_update: Mutex::new(Value::Null),
                claude_update: Mutex::new(Value::Null),
                app_update: Mutex::new(Value::Null),
                github: Mutex::new(HashMap::new()),
                blender_port: options.blender_port,
                blender_busy: AtomicBool::new(false),
                blender_said: Mutex::new(String::new()),
                blender_hidden: Mutex::new(None),
                blender_window: Mutex::new(None),
                blender_pane: AtomicBool::new(false),
                agy_models: Mutex::new(Vec::new()),
                reading_logins: AtomicBool::new(false),
                wake: Mutex::new(Arc::new(|| {})),
                port: AtomicU16::new(config["port"].as_u64().unwrap_or(config::DEFAULT_PORT as u64) as u16),
                show: AtomicBool::new(false),
                front: AtomicBool::new(true),
                quitting: AtomicBool::new(false),
                exe: options.exe,
                mission_settings: options.mission_settings,
                sound: options.sound,
                clipboard: options.clipboard,
                microphone: options.microphone,
                dictation: Mutex::new(None),
                dictation_problem: Mutex::new(None),
                dictated: Mutex::new(None),
                answered_at: Mutex::new(0.0),
                blender_looked: Mutex::new(None),
                config: Mutex::new(config),
            }
        })
    }

    pub fn config(&self) -> Value {
        self.config.lock().unwrap().clone()
    }

    /// How soon news from the background is drawn. egui takes a frame's time off
    /// any wait, so 50 ms come to about thirty frames a second; seven behind.
    pub fn wake_delay(&self) -> Duration {
        Duration::from_millis(if self.front.load(Ordering::Relaxed) { 50 } else { 150 })
    }

    pub fn set_wake(&self, wake: Wake) {
        *self.wake.lock().unwrap() = wake;
    }

    fn wake(&self) {
        let wake = self.wake.lock().unwrap().clone();
        wake();
    }

    fn save_config(&self) {
        let _saving = self.saving.lock().unwrap();
        let _ = config::write(&self.paths.data.join("config.json"), &self.config());
    }

    // --- The model -----------------------------------------------------------

    /// The player's choice: the model takes the graphics card, so it never
    /// starts by itself. Loading takes a while: in the background.
    pub fn start_model(self: &Arc<Self>) -> Value {
        if !self.backend.ready() && !self.backend.starting() {
            self.backend.mark_starting();
            let me = self.clone();
            std::thread::spawn(move || {
                me.backend.start();
                me.wake();
            });
        }
        self.backend.view()
    }

    /// The model's state, and whether agents can run on it.
    fn model_view(&self, view: Option<Value>) -> Value {
        let mut view = view.unwrap_or_else(|| self.backend.view());
        view["ready"] = json!(self.backend.ready());
        view
    }

    pub fn stop_model(&self) -> Answer {
        if self.backend.starting() {
            return bad("le modèle est en train de démarrer : attends qu'il soit prêt");
        }
        if self.agents.lock().unwrap().iter().any(|agent| agent.working()) {
            return bad("un agent local travaille encore : arrête-le d'abord");
        }
        self.backend.stop();
        Ok(self.backend.view())
    }

    /// The local model the player chose: a .gguf file and the llama.cpp server that
    /// runs it, or, without a file, the name of a model in Ollama. Taken at the next
    /// start: the model is stopped to change it.
    pub fn set_local_model(&self, file: &str, server: &str, ollama: &str) -> Answer<()> {
        if self.backend.ready() || self.backend.starting() {
            return bad("arrête d'abord le modèle pour en changer");
        }
        let (file, server, ollama) = (file.trim().trim_matches('"'), server.trim().trim_matches('"'), ollama.trim());
        if !file.is_empty() {
            if !file.to_ascii_lowercase().ends_with(".gguf") {
                return bad("le modèle doit être un fichier .gguf");
            }
            if !Path::new(file).is_file() {
                return bad(format!("fichier introuvable : {file}"));
            }
            if !Path::new(server).is_file() {
                return bad("pour un fichier .gguf, indique aussi le serveur llama.cpp (llama-server.exe)");
            }
        }
        if file.is_empty() && ollama.is_empty() {
            return bad("choisis un fichier .gguf, ou indique un modèle Ollama");
        }
        if ollama.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return bad("un nom de modèle Ollama n'a pas d'espace");
        }
        let config = {
            let mut config = self.config.lock().unwrap();
            config["llama"]["model"] = json!(file.replace('\\', "/"));
            config["llama"]["server"] = json!(server.replace('\\', "/"));
            config["ollama"]["model"] = json!(ollama);
            config.clone()
        };
        self.save_config();
        self.backend.reconfigure(&config);
        Ok(())
    }

    // --- Local agents --------------------------------------------------------

    /// OpenCode's environment for one agent: its own config (the local model,
    /// what it may do, the notes it reads first) and the Atelier's folders.
    pub fn opencode_env(&self, ident: &str, project: &str) -> HashMap<String, String> {
        let config = self.config();
        let settings = &config["projects"][project];
        let test = command_of(settings.get("test")).join(" ");
        let mut bash = serde_json::Map::new();
        bash.insert("*".to_owned(), json!("deny"));
        for form in test_forms(&test) {
            bash.insert(form, json!("allow"));
        }
        let notes_folder = self.paths.data.join("notes");
        let mut notes = vec![notes_folder.join("agent.md").to_string_lossy().into_owned()];
        if !command_of(settings.get("serve")).is_empty() { // a Roblox project (Rojo)
            notes.push(notes_folder.join("luau.md").to_string_lossy().into_owned());
        }
        let llama = &config["llama"];
        // OpenCode sums up the conversation as it nears this limit, but its
        // count runs behind llama.cpp's: told the real size, it overflowed
        // (42 482 tokens sent to a 40 960 context). Hence a fifth of margin.
        let context = llama["context"].as_u64().unwrap_or(81920) / llama["parallel"].as_u64().unwrap_or(1).max(1) * 4 / 5;
        let opencode_config = json!({
            "$schema": "https://opencode.ai/config.json", "autoupdate": false, "share": "disabled",
            "provider": {"local": {"npm": "@ai-sdk/openai-compatible", "name": "Local",
                "options": {"baseURL": format!("{}/v1", self.backend.url()), "apiKey": "EMPTY"},
                "models": {"agent": {"name": self.backend.model(), "tool_call": true, "reasoning": true,
                                     "limit": {"context": context, "output": 16384}}}}},
            "model": "local/agent", "small_model": "local/agent", "instructions": notes,
            "permission": {"edit": "allow", "read": "allow", "bash": bash, "webfetch": "deny", "external_directory": "deny"},
        });
        let home = self.paths.data.join("opencode");
        let path = home.join("agents").join(format!("{ident}.json"));
        let _ = config::write(&path, &opencode_config);
        let mut env: HashMap<String, String> = std::env::vars().filter(|(key, _)| !key.starts_with("CLAUDE")).collect();
        // OpenCode runs its commands in $SHELL, else in PowerShell, where the
        // project's `bash ./tools/test.sh` does not exist. Started from the
        // Atelier's icon there is no $SHELL: hand it Git Bash.
        if let Some(bash) = git_bash() {
            let bash = bash.to_string_lossy().into_owned();
            env.insert("SHELL".to_owned(), bash.clone());
            env.insert("OPENCODE_GIT_BASH_PATH".to_owned(), bash);
        }
        env.insert("OPENCODE_CONFIG".to_owned(), path.to_string_lossy().into_owned());
        env.insert("OPENCODE_DISABLE_AUTOUPDATE".to_owned(), "1".to_owned());
        for (key, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state")] {
            env.insert(key.to_owned(), home.join(folder).to_string_lossy().into_owned());
        }
        env
    }

    /// One question from a stuck agent, answered by Claude Code without
    /// tools: everything it needs is in the question.
    pub fn ask_claude(&self, question: &str) -> Result<String, String> {
        let model = self.config()["helper_model"].as_str().filter(|m| !m.is_empty()).unwrap_or("opus").to_owned();
        self.ask_claude_with(question, &model, Duration::from_secs(300))
    }

    /// One question to Claude Code with a model, without tools, waiting at most `wait`.
    pub fn ask_claude_with(&self, question: &str, model: &str, wait: Duration) -> Result<String, String> {
        let config = self.config();
        let claude = config["claude"].as_str().unwrap_or("");
        if !Path::new(claude).is_file() {
            return Err("Claude Code is not installed".to_owned());
        }
        fs::create_dir_all(&self.paths.help).map_err(|e| e.to_string())?; // away from any CLAUDE.md
        let mut child = quiet(claude)
            .args(["-p", "--model", model])
            .current_dir(&self.paths.help)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        let question = question.to_owned();
        std::thread::spawn(move || {
            let _ = stdin.write_all(question.as_bytes());
        });
        let pid = child.id();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done_tx.send(child.wait_with_output());
        });
        let done = match done_rx.recv_timeout(wait) {
            Ok(done) => done.map_err(|e| e.to_string())?,
            Err(_) => {
                let _ = quiet("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).output();
                return Err(format!("no answer in {} s", wait.as_secs()));
            }
        };
        let answer = String::from_utf8_lossy(&done.stdout).into_owned();
        if !done.status.success() || answer.trim().is_empty() {
            let why = if done.stderr.is_empty() { answer } else { String::from_utf8_lossy(&done.stderr).into_owned() };
            let why = head(why.trim(), 300).to_owned();
            return Err(if why.is_empty() { "no answer".to_owned() } else { why });
        }
        Ok(answer)
    }

    pub fn active_project(&self) -> Option<String> {
        let config = self.config.lock().unwrap();
        let chosen = config["settings"]["project"].as_str().unwrap_or("");
        let projects = config["projects"].as_object()?;
        if projects.contains_key(chosen) { Some(chosen.to_owned()) } else { projects.keys().next().cloned() }
    }

    fn project_path(&self, project: &str) -> PathBuf {
        PathBuf::from(self.config.lock().unwrap()["projects"][project]["path"].as_str().unwrap_or(""))
    }

    fn has_project(&self, project: &str) -> bool {
        self.config.lock().unwrap()["projects"].get(project).is_some()
    }

    fn worktree(&self, repo: &Path, ident: &str, where_: &Path, name: &str, start: &str) -> Result<PathBuf, String> {
        let folder = where_.join(name);
        fs::create_dir_all(where_).map_err(|e| e.to_string())?;
        let branch = format!("atelier/{ident}");
        git(&["worktree", "add", "-b", &branch, &folder.to_string_lossy(), start], repo)?;
        Ok(folder)
    }

    /// A local agent. With a parent (a task's id) it works for that task:
    /// from its branch, and that task's session reviews and merges it. Its
    /// title is what its column shows; without one, the task's first line.
    pub fn spawn(self: &Arc<Self>, task: &str, project: Option<&str>, parent: Option<&str>, title: Option<&str>) -> Answer<Arc<Agent>> {
        let mut project = project.filter(|p| !p.is_empty()).map(str::to_owned);
        let mut source = None;
        if let Some(parent) = parent.filter(|p| !p.is_empty()) {
            let tasks = self.tasks.lock().unwrap();
            let Some(owner) = tasks.iter().find(|t| t["id"] == parent) else { return bad(format!("unknown task: {parent}")) };
            project = owner["project"].as_str().map(str::to_owned);
            source = owner["folder"].as_str().map(PathBuf::from);
        }
        let Some(project) = project.or_else(|| self.active_project()) else { return bad("unknown project: none") };
        if !self.has_project(&project) {
            return bad(format!("unknown project: {project}"));
        }
        let task = task.trim();
        if task.is_empty() {
            return bad("a task is needed");
        }
        if !self.backend.ready() {
            return bad("le modèle local est arrêté : lance-le avec start_local_model, ou le joueur dans l'onglet Modèle");
        }
        let ident = new_ident();
        let for_a_task = source.is_some();
        let repo = source.unwrap_or_else(|| self.project_path(&project));
        let base = git_value(&["rev-parse", "HEAD"], &repo);
        let base_branch = if for_a_task { String::new() } else { git_value(&["branch", "--show-current"], &repo) };
        let folder = self.worktree(&repo, &ident, &self.paths.agents_work, &ident, "HEAD")?;
        let config = self.config();
        let test = command_of(config["projects"][&project].get("test")).join(" ");
        let effort = config["settings"]["agent_effort"].as_str().unwrap_or("medium");
        let minutes = AGENT_EFFORTS.iter().find(|e| e.0 == effort).map(|e| e.2).unwrap_or(30);
        let mut env = self.opencode_env(&ident, &project);
        env.insert("PWD".to_owned(), folder.to_string_lossy().into_owned()); // a Git Bash parent sets it to its own
        let title = title.map(str::trim).filter(|t| !t.is_empty()).unwrap_or_else(|| task.lines().next().unwrap_or(""));
        let paths = self.paths.clone();
        let agent = Agent::new(AgentSetup {
            ident,
            task: task.to_owned(),
            root: folder,
            test_command: (!test.is_empty()).then_some(test),
            command: self.opencode.clone(),
            env,
            model: "local/agent".to_owned(),
            helper: Some(self.helper.clone()),
            on_change: Some(Arc::new(move |agent: &Agent| save_agent(&paths, agent))),
            limit: f64::from(minutes) * 60.0,
            max_helps: MAX_HELPS,
            quiet: AGENT_QUIET,
            project,
            parent: parent.filter(|p| !p.is_empty()).map(str::to_owned),
            title: head(title, TITLE_LIMIT).to_owned(),
            base,
            base_branch,
        });
        self.agents.lock().unwrap().push(agent.clone());
        let (me, working) = (self.clone(), agent.clone());
        std::thread::spawn(move || {
            me.slots.take();
            working.run();
            me.slots.give();
            if working.status() == "done" {
                let summary = working.summary();
                let first = head(summary.lines().next().unwrap_or(""), 70).to_owned();
                let root = &working.setup.root;
                let saved = git(&["add", "-A"], root)
                    .and_then(|_| git(&["commit", "-m", &format!("Ai-telier agent: {first}"), "--allow-empty"], root));
                if let Err(error) = saved {
                    working.note(&format!("could not commit: {error}"));
                }
            }
            save_agent(&me.paths, &working);
            me.wake();
        });
        Ok(agent)
    }

    pub fn agents(&self) -> Vec<Arc<Agent>> {
        self.agents.lock().unwrap().clone()
    }

    pub fn agent(&self, ident: &str) -> Answer<Arc<Agent>> {
        self.agents.lock().unwrap().iter().find(|a| a.setup.ident == ident).cloned().ok_or(Problem::NotFound)
    }

    /// How an agent stands, light enough to ask every few seconds: its view
    /// and the end of its log (why it stopped, when it has).
    pub fn agent_status(&self, ident: &str) -> Answer {
        let agent = self.agent(ident)?;
        let events = agent.events();
        let last: Vec<String> = events[events.len().saturating_sub(6)..].iter().map(|e| format!("{}: {}", e.kind, tail(&e.text, 400))).collect();
        let mut view = agent.view();
        view["last"] = json!(last);
        Ok(view)
    }

    pub fn agent_diff(&self, ident: &str) -> Answer<String> {
        let agent = self.agent(ident)?;
        let root = &agent.setup.root;
        git(&["add", "-A"], root)?;
        let staged = format!("{}\n{}", git(&["diff", "--cached", "--stat"], root)?, git(&["diff", "--cached"], root)?);
        let committed = if agent.status() == "done" { git(&["diff", "HEAD~1", "--stat"], root)? } else { String::new() };
        let all = format!("{committed}{staged}");
        Ok(if all.trim().is_empty() { "(no change)".to_owned() } else { all.trim().to_owned() })
    }

    pub fn discard(&self, ident: &str) -> Answer<()> {
        let agent = {
            let mut agents = self.agents.lock().unwrap();
            let at = agents.iter().position(|a| a.setup.ident == ident).ok_or(Problem::NotFound)?;
            agents.remove(at)
        };
        agent.stop();
        let repo = self.project_path(&agent.setup.project);
        remove_copy(&repo, &agent.setup.root);
        let _ = git(&["branch", "-D", &format!("atelier/{ident}")], &repo);
        let _ = fs::remove_file(self.paths.data.join("agents").join(format!("{ident}.json")));
        Ok(())
    }

    // --- Accounts and sessions -----------------------------------------------

    pub fn accounts(&self) -> Vec<Account> {
        let mut accounts = vec![
            Account { id: "claude".into(), name: "Claude Code".into(), provider: "claude".into(), home: None },
            Account { id: "antigravity".into(), name: "Antigravity".into(), provider: "antigravity".into(), home: None },
        ];
        let config = self.config.lock().unwrap();
        for extra in config["accounts"].as_array().into_iter().flatten() {
            accounts.push(Account {
                id: extra["id"].as_str().unwrap_or("").to_owned(),
                name: extra["name"].as_str().unwrap_or("").to_owned(),
                provider: extra["provider"].as_str().unwrap_or("claude").to_owned(),
                home: extra["home"].as_str().map(PathBuf::from),
            });
        }
        accounts
    }

    fn account_of(&self, ident: &str) -> Account {
        let accounts = self.accounts();
        // A task started with Gemini CLI goes on with its successor.
        let ident = if ident.starts_with("gemini") { "antigravity" } else { ident };
        accounts.iter().find(|a| a.id == ident).cloned().unwrap_or_else(|| accounts[0].clone())
    }

    /// One more signed-in account: a login folder of its own, so its
    /// conversations and its login stay apart from the others.
    pub fn add_account(&self, name: &str, provider: &str) -> Answer<Account> {
        let name = name.trim();
        if !valid_name(name) {
            return bad("un nom de 1 à 40 lettres, chiffres, espaces, - ou _");
        }
        if provider == "antigravity" {
            // Its login is in Windows' credentials, one per Windows user, wherever its folder is.
            return bad("Antigravity ne garde qu'un seul compte Google à la fois sur ce PC : déconnecte-toi puis reconnecte-toi pour en changer.");
        }
        if provider != "claude" {
            return bad(format!("unknown provider: {provider}"));
        }
        if self.accounts().iter().any(|a| a.name == name) {
            return bad(format!("il y a déjà un compte {name}"));
        }
        let id = format!("{provider}-{}", crate::system::random_id());
        let home = self.paths.data.join("accounts").join(&id);
        fs::create_dir_all(&home).map_err(|e| e.to_string())?;
        let entry = json!({"id": id, "name": name, "provider": provider, "home": home.to_string_lossy()});
        self.config.lock().unwrap()["accounts"].as_array_mut().ok_or("accounts")?.push(entry);
        self.save_config();
        Ok(self.account_of(&id))
    }

    /// Forgets an account and its login folder. The projects are not touched.
    pub fn remove_account(&self, ident: &str) -> Answer<()> {
        if !self.accounts().iter().any(|a| a.id == ident && a.home.is_some()) {
            return bad("ce compte ne se retire pas");
        }
        if self.tasks.lock().unwrap().iter().any(|t| t["account"] == ident) {
            return bad("supprime d'abord ses tâches");
        }
        let home = self.account_of(ident).home;
        {
            let mut config = self.config.lock().unwrap();
            config["accounts"].as_array_mut().ok_or("accounts")?.retain(|a| a["id"] != ident);
            if config["settings"]["account"] == ident {
                config["settings"]["account"] = json!("claude");
            }
        }
        self.save_config();
        if let Some(home) = home {
            let _ = fs::remove_dir_all(home);
        }
        Ok(())
    }

    /// Whether an account is signed in, and as whom. Starts Claude Code, so never from a frame.
    fn read_login(&self, account: &Account) -> Value {
        if account.provider == "claude" {
            let claude = self.config()["claude"].as_str().unwrap_or("").to_owned();
            return match claude_info::account_in(&claude, account.home.as_deref()) {
                Some(found) => json!({"connected": true, "email": found["email"], "plan": found["plan"]}),
                None => json!({"connected": false}),
            };
        }
        // Only an answer from Google says the sign-in is any good.
        let usage = self.read_agy_usage();
        json!({"connected": !usage.is_empty()})
    }

    /// Reads every account's state again, unless a reading is already under way.
    pub fn refresh_logins(&self) {
        if self.reading_logins.swap(true, Ordering::SeqCst) {
            return;
        }
        for account in self.accounts() {
            let login = self.read_login(&account);
            if account.provider == "claude" && account.home.is_none() {
                *self.account.lock().unwrap() = login["connected"].as_bool().filter(|c| *c).map(|_| json!({"plan": login["plan"], "email": login["email"]}));
            }
            let connected = login["connected"] == true;
            let before = self.logins.lock().unwrap().insert(account.id, login);
            // Just signed in: its limits are read without waiting for the next time.
            if connected && before.is_none_or(|before| before["connected"] != true) {
                self.refresh_usage();
            }
        }
        self.reading_logins.store(false, Ordering::SeqCst);
        self.wake();
    }

    /// Every account with its state as last read: null until the first reading.
    pub fn logins(&self) -> Vec<(Account, Value)> {
        let known = self.logins.lock().unwrap().clone();
        self.accounts().into_iter().map(|account| {
            let login = known.get(&account.id).cloned().unwrap_or(Value::Null);
            (account, login)
        }).collect()
    }

    /// Signing in happens in a panel, with the program's own screens: the
    /// Ai-telier never sees a password.
    pub fn open_login(&self, ident: &str) -> Answer<Arc<Terminal>> {
        let account = self.accounts().into_iter().find(|a| a.id == ident).ok_or(Problem::NotFound)?;
        let argv = if account.provider == "claude" {
            let claude = self.config()["claude"].as_str().unwrap_or("").to_owned();
            if !Path::new(&claude).is_file() {
                return bad("Claude Code n'est pas installé");
            }
            vec![claude, "auth".to_owned(), "login".to_owned()]
        } else {
            vec![self.agy_path()?] // it has no login command: its first screen asks
        };
        let folder = self.paths.data.join("login");
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        self.open(Spec { title: format!("Connexion : {}", account.name), argv, folder, env: account.env(), kind: "login".into(),
                         task: None, model: String::new(), effort: String::new() })
    }

    /// Signs an account out, as its own program does. Refused while a session
    /// uses it: that session would stop working halfway.
    pub fn logout(&self, ident: &str) -> Answer<()> {
        let account = self.accounts().into_iter().find(|a| a.id == ident).ok_or(Problem::NotFound)?;
        let env = account.env();
        if self.terminals().iter().any(|t| t.alive() && same_account(&t.spec.env, &env) && (t.spec.kind == account.provider || t.spec.kind == "login")) {
            return bad(format!("Ferme d'abord les sessions ouvertes avec {}.", account.name));
        }
        if account.provider == "claude" {
            let claude = self.config()["claude"].as_str().unwrap_or("").to_owned();
            let done = quiet(&claude).envs(&env).args(["auth", "logout"]).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
            if !done.status.success() {
                return bad(format!("Claude Code n'a pas pu se déconnecter : {}", String::from_utf8_lossy(&done.stderr).trim()));
            }
        } else {
            let agy = self.agy_path()?;
            let done = quiet(&agy).args(["-p", "/logout"]).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
            if !done.status.success() || !self.read_agy_usage().is_empty() {
                return bad("Antigravity est resté connecté : ouvre-le et tape /logout.");
            }
        }
        self.refresh_logins();
        Ok(())
    }

    fn claude_argv(&self, extra: &[String]) -> Answer<Vec<String>> {
        self.claude_argv_on(self.config()["settings"]["claude_model"].as_str().unwrap_or(""), extra)
    }

    fn claude_argv_on(&self, model: &str, extra: &[String]) -> Answer<Vec<String>> {
        let config = self.config();
        let claude = config["claude"].as_str().unwrap_or("");
        if !Path::new(claude).is_file() {
            return bad(format!("Claude Code is not installed at {claude}"));
        }
        let mut argv = vec![claude.to_owned()];
        for (flag, value) in [("--model", model), ("--effort", config["settings"]["claude_effort"].as_str().unwrap_or(""))] {
            if !value.is_empty() {
                argv.extend([flag.to_owned(), value.to_owned()]);
            }
        }
        argv.extend_from_slice(extra);
        Ok(argv)
    }

    fn agy_path(&self) -> Answer<String> {
        let agy = self.config()["antigravity"].as_str().unwrap_or("").to_owned();
        if agy.is_empty() || !Path::new(&agy).is_file() {
            return bad("Antigravity n'est pas installé");
        }
        Ok(agy)
    }

    fn agy_argv(&self, extra: &[String]) -> Answer<Vec<String>> {
        let mut argv = vec![self.agy_path()?];
        let config = self.config();
        let model = config["settings"]["agy_model"].as_str().unwrap_or("");
        if !model.is_empty() {
            argv.extend(["--model".to_owned(), model.to_owned()]);
        }
        argv.extend_from_slice(extra);
        Ok(argv)
    }

    /// Asks for the quota, and keeps it for the window.
    fn read_agy_usage(&self) -> Vec<Value> {
        let agy = self.config()["antigravity"].as_str().unwrap_or("").to_owned();
        let usage = antigravity::usage(&agy, &self.paths.usage);
        *self.agy_usage.lock().unwrap() = usage.clone();
        usage
    }

    /// Brings Antigravity up to date in the background; once at a time.
    pub fn update_antigravity(self: &Arc<Self>) {
        self.update_program("antigravity", |me| &me.agy_update, antigravity::update);
    }

    pub fn agy_update_state(&self) -> Value {
        self.agy_update.lock().unwrap().clone()
    }

    /// The same for Claude Code, when the player asks for it.
    pub fn update_claude(self: &Arc<Self>) {
        self.update_program("claude", |me| &me.claude_update, claude_info::update);
    }

    pub fn claude_update_state(&self) -> Value {
        self.claude_update.lock().unwrap().clone()
    }

    fn update_program(self: &Arc<Self>, name: &str, kept: fn(&Self) -> &Mutex<Value>, update: fn(&str) -> Result<String, String>) {
        let program = self.config()[name].as_str().unwrap_or("").to_owned();
        if program.is_empty() || !Path::new(&program).is_file() {
            return;
        }
        {
            let mut state = kept(self).lock().unwrap();
            if state["running"] == true {
                return;
            }
            *state = json!({"running": true});
        }
        self.wake();
        let me = self.clone();
        std::thread::spawn(move || {
            let (ok, said) = match update(&program) {
                Ok(said) => (true, said),
                Err(said) => (false, said),
            };
            *kept(&me).lock().unwrap() = json!({"running": false, "ok": ok, "said": said, "at": now()});
            me.wake();
        });
    }

    // --- The app's own update -------------------------------------------------

    /// The source this program was built from, if it was built on this PC.
    pub fn app_source(&self) -> Option<PathBuf> {
        crate::update::source_of(&self.exe)
    }

    pub fn app_update_state(&self) -> Value {
        self.app_update.lock().unwrap().clone()
    }

    /// Looks on GitHub for what is new, in the background.
    pub fn check_app_update(self: &Arc<Self>) {
        self.app_update_step(|_me, source| match crate::update::check(&source, crate::update::BUILT_FROM) {
            Ok(news) if news.commits.is_empty() => crate::update::state("latest", "L'Ai-telier est à jour.", &[]),
            Ok(news) => crate::update::state("news", "", &news.commits),
            Err(said) => crate::update::state("failed", &said, &[]),
        }, "checking");
    }

    /// Takes what is new and builds the program again, in the background.
    pub fn install_app_update(self: &Arc<Self>) {
        self.app_update_step(|me, source| {
            let cargo = crate::update::cargo(me.config()["cargo"].as_str().unwrap_or(""));
            match crate::update::install(&source, &me.exe, &cargo) {
                Ok(said) => crate::update::state("ready", &said, &[]),
                // The source may have moved on already: building again is what is left.
                Err(said) => {
                    let mut failed = crate::update::state("failed", &said, &[]);
                    failed["retry"] = Value::Bool(true);
                    failed
                }
            }
        }, "installing");
    }

    fn app_update_step(self: &Arc<Self>, work: impl FnOnce(&Arc<Self>, PathBuf) -> Value + Send + 'static, step: &str) {
        let Some(source) = self.app_source() else {
            *self.app_update.lock().unwrap() = crate::update::state("failed", "cet Ai-telier n'a pas été compilé depuis sa source sur ce PC : rien à mettre à jour ici.", &[]);
            self.wake();
            return;
        };
        {
            let mut state = self.app_update.lock().unwrap();
            if matches!(state["step"].as_str(), Some("checking" | "installing")) {
                return;
            }
            *state = crate::update::state(step, "", &[]);
        }
        self.wake();
        let me = self.clone();
        std::thread::spawn(move || {
            let done = work(&me, source);
            *me.app_update.lock().unwrap() = done;
            me.wake();
        });
    }

    /// When this version and the one kept aside were built. None when none is kept.
    pub fn app_versions(&self) -> Option<(f64, f64)> {
        self.app_source().and_then(|_| crate::update::versions(&self.exe))
    }

    /// Puts the version kept aside back in place, and starts it. Said and undone if it does not start.
    pub fn swap_app_version(&self) -> Answer<()> {
        if matches!(self.app_update.lock().unwrap()["step"].as_str(), Some("installing" | "ready")) {
            return Err("une mise à jour est en cours : attends qu'elle soit finie".into());
        }
        crate::update::swap(&self.exe)?;
        self.restart_app().inspect_err(|_| {
            let _ = crate::update::swap(&self.exe);
        })
    }

    /// Starts the new program, which waits for this one to be gone. The caller then closes the window.
    pub fn restart_app(&self) -> Answer<()> {
        std::process::Command::new(&self.exe)
            .args(["--after", &std::process::id().to_string()])
            .spawn()
            .map_err(|e| Problem::from(format!("le nouveau programme n'a pas démarré : {e}")))?;
        self.quitting.store(true, Ordering::SeqCst);
        self.wake();
        Ok(())
    }

    /// What its models are, which only the program knows.
    pub fn refresh_models(&self) {
        let agy = self.config()["antigravity"].as_str().unwrap_or("").to_owned();
        *self.agy_models.lock().unwrap() = antigravity::models(&agy);
        self.wake();
    }

    fn open(&self, spec: Spec) -> Answer<Arc<Terminal>> {
        let wake = self.wake.lock().unwrap().clone();
        let terminal = Terminal::start(spec, wake).map_err(|error| format!("le terminal n'a pas démarré : {error}"))?;
        self.terminals.lock().unwrap().push(terminal.clone());
        Ok(terminal)
    }

    pub fn open_shell(&self) -> Answer<Arc<Terminal>> {
        let argv = match git_bash() {
            Some(bash) => vec![bash.to_string_lossy().into_owned(), "--login".to_owned(), "-i".to_owned()],
            None => vec!["powershell.exe".to_owned(), "-NoLogo".to_owned()],
        };
        self.open(Spec { title: "Terminal".into(), argv, folder: crate::system::home(), env: HashMap::new(), kind: "shell".into(),
                         task: None, model: String::new(), effort: String::new() })
    }

    /// A free session, in a folder holding the conductor's instructions and
    /// tools. It is kept with a name: closing its panel pauses it, and it
    /// comes back later with its conversation.
    pub fn open_free_session(&self, account: &str) -> Answer<Arc<Terminal>> {
        let account = self.account_of(account);
        // The program missing: say so before keeping anything.
        if account.provider == "claude" { self.claude_argv(&[])?; } else { self.agy_argv(&[])?; }
        let ident = new_ident();
        let entry = json!({"id": ident, "name": self.next_free_name(), "account": account.id, "provider": account.provider,
                           "conversation": conversation_id(), "created": now(), "worked": 0.0});
        self.free_sessions.lock().unwrap().push(entry.clone());
        self.save_free_sessions();
        self.free_session(&entry, false)
    }

    /// The first « Session libre N » no kept session has.
    fn next_free_name(&self) -> String {
        let names: Vec<String> = self.free_sessions.lock().unwrap().iter().filter_map(|s| s["name"].as_str().map(str::to_owned)).collect();
        (1..).map(|n| format!("Session libre {n}")).find(|name| !names.contains(name)).expect("there is always a free number")
    }

    fn free_entry(&self, ident: &str) -> Answer<Value> {
        self.free_sessions.lock().unwrap().iter().find(|s| s["id"] == ident).cloned().ok_or(Problem::NotFound)
    }

    fn save_free_sessions(&self) {
        let _saving = self.saving.lock().unwrap();
        let kept: Vec<Value> = self.free_sessions.lock().unwrap().iter().map(|entry| {
            let mut entry = entry.clone();
            entry.as_object_mut().map(|e| e.remove("terminal"));
            entry
        }).collect();
        let _ = config::write(&self.paths.data.join("free_sessions.json"), &Value::Array(kept));
    }

    /// The session's own panel, if it runs.
    /// What names a session across openings: its task, or its place among the free ones.
    pub fn lasting_id(&self, terminal: &Terminal) -> Option<String> {
        terminal.spec.task.clone().or_else(|| self.free_sessions.lock().unwrap().iter()
            .find(|entry| entry["terminal"] == terminal.id.as_str()).and_then(|entry| entry["id"].as_str().map(str::to_owned)))
    }

    /// What was being written to a session when the window closed.
    pub fn kept_draft(&self, lasting: &str) -> String {
        let _saving = self.saving.lock().unwrap(); // a broken file is put aside here too
        drafts_in(&self.paths.data.join("drafts.json"))[lasting].as_str().unwrap_or("").to_owned()
    }

    /// Keeps what is being written to a session; those of sessions removed since go.
    pub fn keep_draft(&self, lasting: &str, text: &str) {
        let _saving = self.saving.lock().unwrap();
        let mut known: HashSet<String> = HashSet::new();
        for list in [&self.tasks, &self.free_sessions] {
            known.extend(list.lock().unwrap().iter().filter_map(|entry| entry["id"].as_str().map(str::to_owned)));
        }
        let path = self.paths.data.join("drafts.json");
        let mut drafts = drafts_in(&path).as_object().cloned().unwrap_or_default();
        drafts.insert(lasting.to_owned(), json!(text));
        drafts.retain(|id, text| known.contains(id) && text.as_str().is_some_and(|text| !text.trim().is_empty()));
        let _ = config::write_unflushed(&path, &Value::Object(drafts));
    }

    /// The file Claude Code writes a session's conversation to, for the chat view.
    pub fn transcript(&self, terminal: &Terminal) -> Option<PathBuf> {
        if terminal.spec.kind == "antigravity" {
            // Known once a message is sent: Antigravity notes it in its history.
            let conversation = crate::chat::antigravity_conversation(&self.paths.gemini_home, &terminal.spec.folder, terminal.started - 5.0)?;
            return Some(crate::chat::antigravity_transcript(&self.paths.gemini_home, &conversation));
        }
        if terminal.spec.kind != "claude" {
            return None;
        }
        let home = terminal.spec.env.get("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| self.paths.claude_home.clone());
        let conversation = self.free_sessions.lock().unwrap().iter()
            .find(|entry| entry["terminal"] == terminal.id.as_str())
            .and_then(|entry| entry["conversation"].as_str().map(str::to_owned));
        crate::chat::transcript(&home, &terminal.spec.folder, conversation.as_deref())
    }

    fn free_terminal(&self, entry: &Value) -> Option<Arc<Terminal>> {
        let wanted = entry["terminal"].as_str()?;
        self.terminals.lock().unwrap().iter().find(|t| t.id == wanted && t.alive()).cloned()
    }

    /// Opens a kept free session again, with its conversation; one that runs is just shown.
    pub fn resume_free_session(&self, ident: &str) -> Answer<Arc<Terminal>> {
        let entry = self.free_entry(ident)?;
        if let Some(terminal) = self.free_terminal(&entry) {
            return Ok(terminal);
        }
        // Its program ended on its own: that panel goes, and the session comes back in a new one.
        if let Some(ended) = entry["terminal"].as_str() {
            self.close_terminal(ended);
        }
        let entry = self.free_entry(ident)?;
        self.free_session(&entry, true)
    }

    /// Names a kept free session; its panel shows the new name at once.
    pub fn rename_free_session(&self, ident: &str, name: &str) -> Answer<()> {
        let name = given_name(name)?;
        let mut sessions = self.free_sessions.lock().unwrap();
        let entry = sessions.iter_mut().find(|s| s["id"] == ident).ok_or(Problem::NotFound)?;
        entry["name"] = json!(name);
        drop(sessions);
        self.save_free_sessions();
        self.wake();
        Ok(())
    }

    /// Names a task by hand: its panel shows it at once, and no title written
    /// for it later takes its place.
    pub fn rename_task(&self, ident: &str, name: &str) -> Answer<()> {
        let name = given_name(name)?;
        let mut tasks = self.tasks.lock().unwrap();
        let entry = tasks.iter_mut().find(|t| t["id"] == ident).ok_or(Problem::NotFound)?;
        entry["title"] = json!(name);
        entry["named"] = json!(true);
        drop(tasks);
        self.save_tasks();
        self.wake();
        Ok(())
    }

    /// Forgets a kept free session, closing its panel if it runs. Its
    /// conversation stays in Claude's or Antigravity's own history.
    pub fn remove_free_session(&self, ident: &str) -> Answer<()> {
        let entry = self.free_entry(ident)?;
        if let Some(terminal) = entry["terminal"].as_str() {
            self.close_terminal(terminal);
        }
        self.free_sessions.lock().unwrap().retain(|s| s["id"] != ident);
        self.save_free_sessions();
        self.wake();
        Ok(())
    }

    /// Whether Antigravity has a conversation in this folder: its history of
    /// messages says where each was written.
    fn antigravity_spoke_in(&self, folder: &Path) -> bool {
        let history = self.config()["antigravity_history"].as_str().map(PathBuf::from)
            .unwrap_or_else(|| crate::system::home().join(".gemini").join("antigravity-cli").join("history.jsonl"));
        let wanted = folder.to_string_lossy().to_lowercase();
        fs::read_to_string(history).unwrap_or_default().lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|said| said["workspace"].as_str().is_some_and(|place| place.to_lowercase() == wanted))
    }

    /// The kept free sessions, for the window: running or paused.
    fn free_sessions_view(&self) -> Vec<Value> {
        let sessions = self.free_sessions.lock().unwrap().clone();
        sessions.iter().map(|entry| {
            let running = self.free_terminal(entry);
            json!({"id": entry["id"], "name": entry["name"], "account": entry["account"], "provider": entry["provider"],
                   "created": entry["created"], "finished": entry["finished"], "used": if entry["used"].is_null() { &entry["created"] } else { &entry["used"] }, "running": running.is_some(), "terminal": entry["terminal"],
                   "worked": (entry["worked"].as_f64().unwrap_or(0.0) + running.map(|t| t.worked()).unwrap_or(0.0)).round() as i64})
        }).collect()
    }

    /// A free session's panel: Claude takes its conversation by its id, in the
    /// conductor's folder; Antigravity, which names its own, gets a folder of
    /// its own and continues the last conversation there.
    fn free_session(&self, entry: &Value, resume: bool) -> Answer<Arc<Terminal>> {
        let account = self.account_of(entry["account"].as_str().unwrap_or("claude"));
        let is_claude = account.provider == "claude";
        let name = entry["name"].as_str().unwrap_or("Session libre").to_owned();
        let (folder, argv) = if is_claude {
            let conversation = entry["conversation"].as_str().unwrap_or("").to_owned();
            let mut extra = vec!["--allowedTools".to_owned(), Self::chief_allowed(), "-n".to_owned(), name.clone()];
            // Closed before a word was said, it has no conversation to take back.
            let home = account.home.clone().unwrap_or_else(|| crate::system::home().join(".claude"));
            let known = resume && claude_conversation_exists(&home, &conversation);
            extra.extend([if known { "--resume" } else { "--session-id" }.to_owned(), conversation]);
            (self.conductor_folder()?, self.claude_argv(&extra)?)
        } else {
            let folder = self.conductor_folder_at(&self.paths.data.join("free").join(entry["id"].as_str().unwrap_or("")))?;
            // Closed before a word, there is nothing there to continue.
            let extra = if resume && self.antigravity_spoke_in(&folder) { vec!["--continue".to_owned()] } else { Vec::new() };
            (folder, self.agy_argv(&extra)?)
        };
        let config = self.config();
        let mut env = self.session_env(&account);
        // Its tools say who asks: the free sessions share one folder, and one list of tools.
        env.insert(SESSION_VAR.to_owned(), entry["id"].as_str().unwrap_or("").to_owned());
        let terminal = self.open(Spec {
            title: name,
            argv,
            folder,
            env,
            kind: account.provider.clone(),
            task: None,
            model: config["settings"][if is_claude { "claude_model" } else { "agy_model" }].as_str().unwrap_or("").to_owned(),
            effort: if is_claude { config["settings"]["claude_effort"].as_str().unwrap_or("").to_owned() } else { String::new() },
        })?;
        if !is_claude {
            prepare_antigravity(terminal.clone(), None);
        }
        if let Some(kept) = self.free_sessions.lock().unwrap().iter_mut().find(|s| s["id"] == entry["id"]) {
            kept["terminal"] = json!(terminal.id);
        }
        self.wake();
        Ok(terminal)
    }

    /// Antigravity runs its commands in PowerShell, where the project's `bash` must be found too.
    fn session_env(&self, account: &Account) -> HashMap<String, String> {
        let mut env = account.env();
        if account.provider == "antigravity"
            && let Some(bin) = git_bash().as_deref().and_then(Path::parent).map(Path::to_path_buf)
        {
            let path = std::env::var("PATH").unwrap_or_default();
            env.insert("PATH".to_owned(), format!("{};{path}", bin.display()));
        }
        env
    }

    /// The tools a sub agent uses without being asked each time.
    fn subagent_allowed() -> String {
        AGENT_TOOLS.iter().chain([STEPS_TOOL, MOCKUP_TOOL].iter()).chain(["tell_chief"].iter()).chain(BLENDER_LOOKING.iter()).map(|name| format!("mcp__atelier__{name}")).collect::<Vec<_>>().join(",")
    }

    /// The tools a chief uses without being asked each time. Starting a super agent or a sub agent stays the player's to allow.
    fn chief_allowed() -> String {
        AGENT_TOOLS.iter().chain([STEPS_TOOL, MOCKUP_TOOL].iter()).chain(CHIEF_TOOLS.iter().filter(|name| !["start_mission", "start_subagent", "merge_task", "push_branch"].contains(*name))).chain(BLENDER_LOOKING.iter()).map(|name| format!("mcp__atelier__{name}")).collect::<Vec<_>>().join(",")
    }

    /// What a Claude super agent uses without being asked: its own tools, those for its
    /// sub agents and the local agents. Starting a sub agent stays the player's to allow.
    fn mission_allowed() -> String {
        AGENT_TOOLS.iter().chain([STEPS_TOOL, MOCKUP_TOOL].iter()).chain(MISSION_TOOLS.iter()).chain(SUPER_TOOLS.iter().filter(|name| **name != "start_subagent")).chain(BLENDER_LOOKING.iter()).map(|name| format!("mcp__atelier__{name}")).collect::<Vec<_>>().join(",")
    }

    /// A Claude mission's limits, as Antigravity's: the same list of commands it runs
    /// alone, checked by the same guard before each one; the others go to its chief.
    /// Edits stay in its copy; the web and its own settings are out of reach.
    fn claude_mission_settings(&self, task: &Value, ident: &str) -> Answer<PathBuf> {
        let config = self.config();
        let test = command_of(config["projects"][task["project"].as_str().unwrap_or("")].get("test"));
        let place = self.paths.data.join("policies");
        let rules = place.join(format!("{ident}.json"));
        config::write(&rules, &antigravity::mission_settings(&test, &self.always_allowed(task["project"].as_str().unwrap_or("")))).map_err(|e| e.to_string())?;
        // Claude Code runs its hooks in Git Bash: forward slashes, in quotes.
        let slashes = |path: &Path| path.to_string_lossy().replace('\\', "/");
        let guard = format!("\"{}\" --mission-hook \"{}\" --claude", slashes(&self.exe), slashes(&rules));
        let settings = json!({
            "hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": guard, "timeout": 10}]}]},
            "permissions": {"deny": ["WebFetch", "WebSearch", "Edit(.claude/**)", "Write(.claude/**)", "Edit(.git/**)", "Write(.git/**)"]},
        });
        let file = place.join(format!("{ident}-claude.json"));
        config::write(&file, &settings).map_err(|e| e.to_string())?;
        Ok(file)
    }

    /// Whether the cards show how far each session is: only then is it asked to say so.
    fn shows_progress(&self) -> bool {
        self.config()["settings"]["progress"] != "off"
    }

    fn mcp_server(&self, task: Option<&str>) -> Value {
        let mut args = vec!["--mcp".to_owned(), "--port".to_owned(), self.port.load(Ordering::SeqCst).to_string()];
        if let Some(task) = task {
            args.extend(["--task".to_owned(), task.to_owned()]);
        }
        if self.blender_port != crate::blender::PORT {
            args.extend(["--blender-port".to_owned(), self.blender_port.to_string()]);
        }
        json!({"atelier": {"command": self.exe.to_string_lossy(), "args": args}})
    }

    fn conductor_folder(&self) -> Result<PathBuf, String> {
        self.conductor_folder_at(&self.paths.data.join("conductor"))
    }

    fn conductor_folder_at(&self, folder: &Path) -> Result<PathBuf, String> {
        let folder = folder.to_path_buf();
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        for (name, steps) in [("CLAUDE.md", STEPS_BRIEF), ("GEMINI.md", STEPS_BRIEF_AGY)] {
            let rules = if self.shows_progress() { format!("{CONDUCTOR}\n{MOCKUP_BRIEF}\n{steps}\n") } else { format!("{CONDUCTOR}\n{MOCKUP_BRIEF}\n") };
            fs::write(folder.join(name), rules).map_err(|e| e.to_string())?;
        }
        let servers = self.mcp_server(None);
        config::write(&folder.join(".mcp.json"), &json!({"mcpServers": servers})).map_err(|e| e.to_string())?;
        config::write(&folder.join(".claude").join("settings.local.json"), &json!({"enabledMcpjsonServers": ["atelier"]})).map_err(|e| e.to_string())?;
        config::write(&folder.join(".agents").join("mcp_config.json"), &json!({"mcpServers": servers})).map_err(|e| e.to_string())?;
        Ok(folder)
    }

    pub fn terminals(&self) -> Vec<Arc<Terminal>> {
        self.terminals.lock().unwrap().clone()
    }

    pub fn close_terminal(&self, ident: &str) {
        let terminal = {
            let mut terminals = self.terminals.lock().unwrap();
            terminals.iter().position(|t| t.id == ident).map(|at| terminals.remove(at))
        };
        if let Some(terminal) = terminal {
            terminal.close();
            self.bank_work(&terminal);
        }
    }

    /// A session is closing: keep the time it worked; a free one shows paused.
    fn bank_work(&self, terminal: &Terminal) {
        let Some(task_id) = &terminal.spec.task else {
            let mut sessions = self.free_sessions.lock().unwrap();
            if let Some(entry) = sessions.iter_mut().find(|s| s["terminal"] == terminal.id.as_str()) {
                entry["worked"] = json!(entry["worked"].as_f64().unwrap_or(0.0) + terminal.worked());
                entry["used"] = json!(now());
                entry["terminal"] = Value::Null;
                drop(sessions);
                self.save_free_sessions();
            }
            return;
        };
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(task) = tasks.iter_mut().find(|t| t["id"] == task_id.as_str() && t["terminal"] == terminal.id.as_str()) {
            task["worked"] = json!(task["worked"].as_f64().unwrap_or(0.0) + terminal.worked());
            task["used"] = json!(now());
            task["terminal"] = Value::Null;
        }
        drop(tasks);
        self.save_tasks();
    }

    /// Everything stops with the window; the copies and conversations stay.
    pub fn shutdown(&self) {
        if let Some(dictation) = self.dictation.lock().unwrap().as_ref() {
            dictation.stop.store(true, Ordering::SeqCst);
        }
        for agent in self.agents() {
            agent.stop();
        }
        for terminal in self.terminals() {
            self.close_terminal(&terminal.id);
        }
        self.projects.stop_all();
        self.stop_hidden_blender();
        self.backend.stop();
    }

    // --- Tasks: one AI session per task, side by side ------------------------
    //
    // Each task gets its own copy of the project on its own branch, started
    // from the project's current branch, so sessions never step on each other.
    // Closing a task's panel pauses it; its copy and conversation stay until
    // it is deleted.

    fn save_tasks(&self) {
        let _saving = self.saving.lock().unwrap();
        let tasks: Vec<Value> = self.tasks.lock().unwrap().iter().map(|task| {
            let mut task = task.clone();
            task.as_object_mut().map(|t| t.remove("terminal"));
            task
        }).collect();
        let _ = config::write(&self.paths.data.join("tasks.json"), &Value::Array(tasks));
    }

    pub fn images_folder(&self, ident: &str) -> PathBuf {
        self.paths.images.join(ident)
    }

    /// The task's pictures, copied into its copy where the session reads them
    /// without asking: a folder added from outside (--add-dir) makes Claude Code
    /// ask the player to trust it at every start.
    fn images_in_copy(&self, folder: &Path, images: &[String]) -> Answer<Vec<String>> {
        if images.is_empty() {
            return Ok(Vec::new());
        }
        let place = self.session_screens(folder)?;
        images.iter().map(|image| {
            let from = Path::new(image);
            let to = place.join(from.file_name().ok_or("an image without a name")?);
            if !to.exists() {
                fs::copy(from, &to).map_err(|e| e.to_string())?;
            }
            Ok(to.to_string_lossy().into_owned())
        }).collect()
    }

    /// Where a session can open pictures: inside its copy, kept out of git.
    fn session_screens(&self, folder: &Path) -> Answer<PathBuf> {
        let place = folder.join(".agents").join("screens");
        fs::create_dir_all(&place).map_err(|e| e.to_string())?;
        keep_agents_out_of_git(folder);
        Ok(place)
    }

    /// The Ai-telier's pictures named in a text, copied where an Antigravity session
    /// can open them, and the text saying so. A chief can only name what it was shown.
    fn share_images(&self, text: &str, folder: &Path) -> Answer<String> {
        let root = self.paths.images.to_string_lossy().into_owned();
        let mut shared = text.to_owned();
        let named: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == '"' || c == '\'').filter(|word| word.starts_with(&root)).collect();
        for word in named {
            let file = Path::new(word.trim_end_matches([',', ';', ')', ':']));
            let inside = file.canonicalize().ok().zip(self.paths.images.canonicalize().ok()).is_some_and(|(file, root)| file.starts_with(root));
            if !inside || !file.is_file() {
                continue;
            }
            let copy = self.session_screens(folder)?.join(format!("{}-{}", crate::system::random_id(), file.file_name().unwrap_or_default().to_string_lossy()));
            fs::copy(file, &copy).map_err(|e| e.to_string())?;
            shared = shared.replace(&*file.to_string_lossy(), &copy.to_string_lossy());
        }
        Ok(shared)
    }

    /// Keeps a picture for a session and writes where it is at its prompt.
    /// The player then adds their words, and sends.
    pub fn attach_image(&self, terminal: &Terminal, raw: &[u8]) -> Answer<PathBuf> {
        let file = self.keep_image(terminal, raw)?;
        show_picture(terminal, &file);
        Ok(file)
    }

    /// Sends pictures and the words written with them, as one message. Each is given
    /// the time to be attached; `sending` is true until the message has gone.
    pub fn send_with_images(self: &Arc<Self>, terminal: &Arc<Terminal>, images: &[&[u8]], text: &str, sending: Arc<AtomicBool>) -> Answer<()> {
        let files = images.iter().map(|raw| self.keep_image(terminal, raw)).collect::<Answer<Vec<PathBuf>>>()?;
        sending.store(true, Ordering::SeqCst);
        let (atelier, terminal, text) = (self.clone(), terminal.clone(), text.to_owned());
        std::thread::spawn(move || {
            for file in &files {
                let attached = || terminal.screen_text().matches("[Image #").count();
                let before = attached();
                show_picture(&terminal, file);
                // Claude Code reads the file, then shows its mark; words pasted sooner could come before it.
                let started = std::time::Instant::now();
                while terminal.spec.kind == "claude" && attached() <= before && started.elapsed() < PICTURE_WAIT {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            // Enter alone is a message too: apart from the last paste, or it joins it.
            std::thread::sleep(Duration::from_millis(300));
            atelier.send_text(&terminal, &text);
            std::thread::sleep(Duration::from_millis(400));
            sending.store(false, Ordering::SeqCst);
        });
        Ok(())
    }

    /// A picture's file, where the session can open it.
    fn keep_image(&self, terminal: &Terminal, raw: &[u8]) -> Answer<PathBuf> {
        if !terminal.alive() {
            return bad("cette session est fermée");
        }
        let kind = check_images(std::slice::from_ref(&raw.to_vec()))?[0];
        // Claude Code takes a pasted picture's path as the picture itself: it can stay
        // with the Ai-telier's, where a chief may pass it on to a mission.
        let place = if terminal.spec.kind == "antigravity" {
            self.session_screens(&terminal.spec.folder)?
        } else {
            self.images_folder(terminal.spec.task.as_deref().unwrap_or("sessions"))
        };
        fs::create_dir_all(&place).map_err(|e| e.to_string())?;
        let file = (1..).map(|number| place.join(format!("screen-{number}.{kind}"))).find(|file| !file.exists()).expect("endless");
        fs::write(&file, raw).map_err(|e| e.to_string())?;
        Ok(file)
    }

    /// The microphone button: starts listening, or stops and writes what was said.
    pub fn toggle_dictation(self: &Arc<Self>, terminal: &Arc<Terminal>) -> Answer<()> {
        self.dictate(&terminal.id, Some(terminal.clone()))
    }

    /// The microphone of a session shown as a chat: what was said is not written in
    /// the terminal but comes back through `take_dictated`, for the chat's line.
    pub fn toggle_dictation_for_window(self: &Arc<Self>, terminal: &Arc<Terminal>) -> Answer<()> {
        if self.dictation_stage(&terminal.id).is_none() && !terminal.alive() {
            return bad("cette session est fermée");
        }
        self.dictate(&terminal.id, None)
    }

    /// The microphone of a window's text (a new task's, a mission's): what was said
    /// comes back through `take_dictated` under `key`, for the window to add it.
    pub fn toggle_text_dictation(self: &Arc<Self>, key: &str) -> Answer<()> {
        self.dictate(key, None)
    }

    fn dictate(self: &Arc<Self>, key: &str, terminal: Option<Arc<Terminal>>) -> Answer<()> {
        let mut dictation = self.dictation.lock().unwrap();
        if let Some(current) = dictation.as_mut() {
            if current.terminal != key {
                return bad("une dictée est déjà en cours dans une autre session ou fenêtre");
            }
            current.stop.store(true, Ordering::SeqCst);
            current.writing = true;
            return Ok(());
        }
        let config = self.config();
        let path = |key: &str| PathBuf::from(config[key].as_str().unwrap_or(""));
        let (whisper, model) = (path("whisper"), path("whisper_model"));
        if terminal.as_ref().is_some_and(|t| !t.alive()) {
            return bad("cette session est fermée");
        }
        if !whisper.is_file() || !model.is_file() {
            return bad("Whisper n'est pas installé");
        }
        if let Some(reason) = self.dictation_blocked() {
            return bad(reason);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let heard = Arc::new(Mutex::new(Vec::new()));
        *dictation = Some(Dictation { terminal: key.to_owned(), stop: stop.clone(), writing: false, heard: heard.clone() });
        let (atelier, key) = (self.clone(), key.to_owned());
        let folder = self.paths.data.join("voice");
        // Whisper only once the player has finished: nothing runs on the card while they speak.
        std::thread::spawn(move || {
            let result = (atelier.microphone)(stop.clone(), heard.clone());
            stop.store(true, Ordering::SeqCst); // it may have stopped by itself
            if let Some(current) = atelier.dictation.lock().unwrap().as_mut() {
                current.writing = true;
            }
            atelier.wake();
            let samples = std::mem::take(&mut *heard.lock().unwrap());
            let written = result.and_then(|_| {
                if !crate::voice::long_enough(&samples) {
                    return Err("Je n'ai rien entendu.".to_owned());
                }
                crate::voice::transcribe(&whisper, &model, &samples, &folder)
            }).and_then(|text| {
                if text.is_empty() {
                    return Err("Je n'ai rien entendu.".to_owned());
                }
                let line = console_block(&text).split_whitespace().collect::<Vec<_>>().join(" ");
                if let Some(terminal) = &terminal {
                    if !terminal.alive() {
                        return Err("cette session s'est fermée pendant la dictée".to_owned());
                    }
                    // Into the session's own input line, on one line and not sent: the
                    // player reads it there and edits it with all the program offers.
                    crate::view::paste(terminal, &line);
                }
                *atelier.dictated.lock().unwrap() = Some((key, line));
                Ok(())
            });
            *atelier.dictation_problem.lock().unwrap() = written.err();
            *atelier.dictation.lock().unwrap() = None;
            atelier.wake();
        });
        Ok(())
    }

    /// "listening" or "writing" for the session dictating, nothing for the others.
    pub fn dictation_stage(&self, terminal: &str) -> Option<&'static str> {
        self.dictation.lock().unwrap().as_ref().filter(|d| d.terminal == terminal).map(|d| if d.writing { "writing" } else { "listening" })
    }

    /// Why dictating cannot start, if the card has no room: Whisper and a local model
    /// on top of each other would both suffer. A card nobody can read is not a reason.
    pub fn dictation_blocked(&self) -> Option<String> {
        if self.backend.starting() {
            return Some("le modèle local est en train de se charger sur la carte graphique".to_owned());
        }
        let gpu = self.gpu_reading()?;
        let (used, total) = (gpu["used"].as_u64()?, gpu["total"].as_u64()?);
        if crate::voice::card_has_room(used, total) {
            return None;
        }
        Some(format!("pas assez de place sur la carte graphique pour Whisper ({used} Mo pris sur {total} Mo) : arrête le modèle local pour dicter"))
    }

    pub fn set_gpu_reading(&self, reading: Option<Value>) {
        self.gpu.lock().unwrap().1 = reading;
    }

    /// The voice of the last moments, for the bubble shown while the player speaks.
    pub fn dictation_levels(&self, terminal: &str) -> [f32; crate::voice::LEVEL_BARS] {
        self.dictation.lock().unwrap().as_ref().filter(|d| d.terminal == terminal)
            .map_or([0.0; crate::voice::LEVEL_BARS], |d| crate::voice::levels(&d.heard.lock().unwrap()))
    }

    /// What is on a session's screen, for whoever looks into why it stopped.
    pub fn terminal_screen(&self, id: &str) -> Answer {
        let terminal = self.terminals().into_iter().find(|t| t.id == id);
        terminal.map(|t| json!({"screen": t.screen_text()})).ok_or_else(|| Problem::Bad(format!("unknown terminal: {id}")))
    }

    /// What was just dictated into which session: the window gives it the keyboard.
    pub fn take_dictated(&self) -> Option<(String, String)> {
        self.dictated.lock().unwrap().take()
    }

    /// Sends a text to a session, as if typed at its prompt and sent. With
    /// nothing written, Enter alone: what is already at the prompt goes, or a menu answers.
    pub fn send_text(&self, terminal: &Arc<Terminal>, text: &str) {
        let text = console_block(text);
        if text.trim().is_empty() {
            terminal.write(b"\r".to_vec());
            return;
        }
        crate::view::paste(terminal, &text);
        let terminal = terminal.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            terminal.write(b"\r".to_vec());
        });
    }

    /// Takes one of a menu's choices, or ticks it. From the line of the free answer, where a
    /// number is only a letter, the cursor leaves it first.
    pub fn choose(&self, terminal: &Arc<Terminal>, menu: &Menu, at: usize) {
        if menu.by_cursor {
            let (terminal, menu) = (terminal.clone(), menu.clone());
            std::thread::spawn(move || {
                // Enter only once the cursor is seen on the choice: another one may be the opposite.
                let mut now = menu.at;
                while now != at {
                    terminal.write(if now < at { b"\x1b[B".to_vec() } else { b"\x1b[A".to_vec() });
                    now = if now < at { now + 1 } else { now - 1 };
                    if !menu_gets(&terminal, |seen| seen.question == menu.question && seen.at == now) {
                        return;
                    }
                }
                if menu_gets(&terminal, |seen| seen.question == menu.question && seen.options == menu.options && seen.at == at) {
                    terminal.write(b"\r".to_vec());
                }
            });
            return;
        }
        let key = (at + 1).to_string().into_bytes();
        if menu.free != Some(menu.at) {
            terminal.write(key);
            return;
        }
        let (terminal, free) = (terminal.clone(), menu.at);
        std::thread::spawn(move || {
            // What was left there would go along, as a note.
            terminal.write(b"\x15".to_vec());
            std::thread::sleep(Duration::from_millis(120));
            terminal.write(b"\x1b[A".to_vec());
            if menu_gets(&terminal, |menu| menu.at != free) {
                terminal.write(key);
            }
        });
    }

    /// Goes on from a question that takes several answers, with those ticked.
    pub fn go_on(&self, terminal: &Arc<Terminal>) {
        let terminal = terminal.clone();
        std::thread::spawn(move || goes_on(&terminal));
    }

    /// Answers a question in the player's own words, in the line it has for that. The words come
    /// back in `lost` if it does not take them.
    pub fn answer_freely(&self, terminal: &Arc<Terminal>, menu: &Menu, text: &str, lost: Arc<Mutex<Option<String>>>) {
        let Some(free) = menu.free else { return };
        let words = console_block(text).split_whitespace().collect::<Vec<_>>().join(" ");
        let (terminal, menu, text) = (terminal.clone(), menu.clone(), text.to_owned());
        std::thread::spawn(move || {
            let several = menu.several();
            if menu.at != free && menu.options[free].ticked != Some(true) {
                terminal.write((free + 1).to_string().into_bytes());
            }
            // With several answers, the number ticks it and the first letter goes to it.
            let there = menu_gets(&terminal, |now| if several { now.options.get(free).is_some_and(|o| o.ticked == Some(true)) || now.at == free } else { now.at == free });
            if there && menu.at == free {
                terminal.write(b"\x15".to_vec()); // what was left there
                std::thread::sleep(Duration::from_millis(120));
            }
            let start: String = words.chars().take(12).collect();
            let written = there && {
                crate::view::paste(&terminal, &words);
                menu_gets(&terminal, |now| now.question == menu.question && now.options.get(free).is_some_and(|o| o.words.starts_with(start.trim_end())))
            };
            if !written {
                *lost.lock().unwrap() = Some(text);
                return;
            }
            terminal.write(b"\r".to_vec());
            if several && menu_gets(&terminal, |now| now.at == now.options.len()) {
                terminal.write(b"\r".to_vec());
            }
        });
    }

    pub fn take_dictation_problem(&self) -> Option<String> {
        self.dictation_problem.lock().unwrap().take()
    }

    fn task_tools_file(&self, ident: &str) -> PathBuf {
        self.paths.data.join("mcp").join(format!("{ident}.json"))
    }

    fn task_session(&self, task: &Value, resume: bool) -> Answer<Arc<Terminal>> {
        let ident = task["id"].as_str().unwrap_or("").to_owned();
        let branch = task["branch"].as_str().unwrap_or("");
        let base = task["base_branch"].as_str().filter(|b| !b.is_empty()).or(task["base"].as_str()).unwrap_or("");
        let folder = PathBuf::from(task["folder"].as_str().unwrap_or(""));
        let title = task["title"].as_str().unwrap_or("").to_owned();
        let account = self.account_of(task["account"].as_str().unwrap_or("claude"));
        let images: Vec<String> = task["images"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_owned)).collect();
        let images = if account.provider == "claude" { self.images_in_copy(&folder, &images)? } else { images };
        let mut message = task["task"].as_str().unwrap_or("").to_owned();
        if !images.is_empty() {
            message.push_str("\n\nAttached images (look at each one):\n");
            message.push_str(&images.iter().map(|i| format!("- {i}")).collect::<Vec<_>>().join("\n"));
        }
        let mut brief = format!(
            "You work on one task in your own git working copy, on branch {branch}, started from {base}. Other sessions work on other tasks \
             in parallel, each on its own branch. Stay on your branch and commit your work there, following the project's rules. \
             Never merge into another branch and never push: the user decides that. Speak French to the user.\n\n{DELEGATE}");
        if task["super"] == true {
            brief.push_str("\n\n");
            brief.push_str(&mission_rules(&account.provider));
        }
        brief.push_str("\n\n");
        brief.push_str(MOCKUP_BRIEF);
        if self.shows_progress() {
            brief.push_str("\n\n");
            brief.push_str(if account.provider == "claude" { STEPS_BRIEF } else { STEPS_BRIEF_AGY });
        }
        let config = self.config();
        let mut first_message = None;
        let mut antigravity_session = false;
        let mut spec = Spec { title, argv: Vec::new(), folder: folder.clone(), env: self.session_env(&account), kind: account.provider.clone(),
                              task: Some(ident.clone()), model: String::new(), effort: String::new() };
        if account.provider == "claude" {
            let tools_file = self.task_tools_file(&ident);
            // A mission asks its chief and a sub agent reports to one; any other Claude session can be chosen as one.
            let mission = task["super"] == true;
            let subagent = task["subagent"] == true;
            let mut servers = self.mcp_server(Some(&ident));
            let role = if mission { "--mission" } else if subagent { "--subagent" } else { "--chief" };
            servers["atelier"]["args"].as_array_mut().expect("written as a list").push(json!(role));
            config::write(&tools_file, &json!({"mcpServers": servers})).map_err(|e| e.to_string())?;
            let allowed = if mission { Self::mission_allowed() } else if subagent { Self::subagent_allowed() } else { Self::chief_allowed() };
            if !mission {
                brief.push_str("\n\n");
                brief.push_str(if subagent { SUBAGENT_BRIEF } else { CHIEF_BRIEF });
            }
            let mut extra = vec!["--append-system-prompt".to_owned(), brief, "-n".to_owned(), spec.title.clone(),
                                 "--mcp-config".to_owned(), tools_file.to_string_lossy().into_owned(),
                                 "--allowedTools".to_owned(), allowed];
            if mission {
                let settings = self.claude_mission_settings(task, &ident)?;
                extra.extend(["--settings".to_owned(), settings.to_string_lossy().into_owned(), "--permission-mode".to_owned(), "acceptEdits".to_owned()]);
            }
            if resume {
                extra.push("--continue".to_owned());
            } else {
                extra.extend(["--".to_owned(), message]); // "--add-dir" takes several folders: it would swallow the task
            }
            // Its own model when it was started on one, picked up again too.
            spec.model = task["model"].as_str().or(config["settings"]["claude_model"].as_str()).unwrap_or("").to_owned();
            spec.argv = self.claude_argv_on(&spec.model, &extra)?;
            spec.effort = config["settings"]["claude_effort"].as_str().unwrap_or("").to_owned();
        } else {
            // Antigravity gets its tools from files in the copy, kept out of git.
            let mut servers = self.mcp_server(Some(&ident));
            let mut extra = Vec::new();
            if task["super"] == true {
                servers["atelier"]["args"].as_array_mut().expect("written as a list").push(json!("--mission"));
                let test = command_of(config["projects"][task["project"].as_str().unwrap_or("")].get("test"));
                let rules = self.paths.data.join("policies").join(format!("{ident}.json"));
                let mut settings = antigravity::mission_settings(&test, &self.always_allowed(task["project"].as_str().unwrap_or("")));
                // The player's choice for this project, from the window only. Its own copy, nothing wider; the rules above still hold.
                if config["projects"][task["project"].as_str().unwrap_or("")]["trust_missions"] == true {
                    settings["trustedWorkspaces"] = json!([folder.to_string_lossy()]);
                }
                if let (Some(fields), Some(more)) = (settings.as_object_mut(), self.mission_settings.as_ref().and_then(Value::as_object)) {
                    fields.extend(more.clone());
                }
                config::write(&rules, &settings).map_err(|e| e.to_string())?;
                // Through a file, out of its copy: the shell that starts a hook breaks on quotes. A hook that fails blocks the command.
                let guard_file = rules.with_extension("cmd");
                fs::write(&guard_file, format!("@\"{}\" --mission-hook \"{}\"\r\n", self.exe.display(), rules.display())).map_err(|e| e.to_string())?;
                let place = guard_file.to_string_lossy().replace(' ', "^ ");
                let hooks = json!({"mission-guard": {"PreToolUse": [{"matcher": "run_command", "hooks": [{"type": "command", "command": place, "timeout": 10}]}]}});
                config::write(&folder.join(".agents").join("hooks.json"), &hooks).map_err(|e| e.to_string())?;
                extra.extend(["--settings".to_owned(), rules.to_string_lossy().into_owned(), "--mode".to_owned(), "accept-edits".to_owned()]);
            }
            config::write(&folder.join(".agents").join("mcp_config.json"), &json!({"mcpServers": servers})).map_err(|e| e.to_string())?;
            keep_agents_out_of_git(&folder);
            if resume {
                extra.push("--continue".to_owned());
            } else {
                let message = self.share_images(&message, &folder)?;
                first_message = Some(console_block(&format!("{brief}\n\nYour task:\n\n{message}")));
            }
            spec.argv = self.agy_argv(&extra)?;
            antigravity_session = true;
            spec.model = config["settings"]["agy_model"].as_str().unwrap_or("").to_owned();
        }
        let terminal = self.open(spec)?;
        if antigravity_session {
            prepare_antigravity(terminal.clone(), first_message);
        }
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(entry) = tasks.iter_mut().find(|t| t["id"] == ident.as_str()) {
            entry["terminal"] = json!(terminal.id);
        }
        Ok(terminal)
    }

    fn free_slot(&self) -> String {
        // Claude Code asks once per folder whether to trust it: reusing a few
        // fixed folders means it asks once per slot, not once per task.
        let used: Vec<String> = self.tasks.lock().unwrap().iter().filter_map(|t| t["folder"].as_str().map(str::to_lowercase)).collect();
        (1..).map(|n| format!("tache-{n}"))
            .find(|name| {
                let folder = self.paths.tasks_work.join(name);
                !used.contains(&folder.to_string_lossy().to_lowercase()) && !folder.exists()
            })
            .expect("there is always a free number")
    }

    pub fn start_task(&self, task: &str, project: Option<&str>, images: Vec<Vec<u8>>, account: Option<&str>) -> Answer {
        self.begin_task(task, project, images, account, None, None, None, None)
    }

    /// A chief's Claude session on one task, in parallel: always Claude, whichever account new tasks use.
    pub fn start_subagent(&self, task: &str, project: Option<&str>, from_branch: Option<&str>) -> Answer {
        self.begin_task(task, project, Vec::new(), Some(&self.subagent_account()), Some("subagent"), from_branch.filter(|b| !b.is_empty()), None, None)
    }

    /// The same on a model of its own, whatever new sessions use: a lighter one spares the quota.
    pub fn start_subagent_on(&self, model: Option<&str>, task: &str, project: Option<&str>, from_branch: Option<&str>) -> Answer {
        let model = known_model(model)?;
        self.begin_task(task, project, Vec::new(), Some(&self.subagent_account()), Some("subagent"), from_branch.filter(|b| !b.is_empty()), None, model)
    }

    /// Keeps which session asked for this agent: what the agent says goes to it. One that
    /// cannot lead (another agent, a session the Ai-telier does not know) is left out.
    fn asked_by(&self, started: Answer, asker: Option<&str>) -> Answer {
        let mut started = started?;
        let Some(asker) = asker else { return Ok(started) };
        let leads = self.task(asker).map(|t| t["super"] != true && t["subagent"] != true).unwrap_or_else(|_| self.free_entry(asker).is_ok());
        if leads {
            started["asked_by"] = json!(asker);
            if let Some(entry) = self.tasks.lock().unwrap().iter_mut().find(|t| t["id"] == started["id"]) {
                entry["asked_by"] = json!(asker);
            }
            self.save_tasks();
            self.wake();
        }
        Ok(started)
    }

    fn subagent_account(&self) -> String {
        let usual = self.account_of(self.config()["settings"]["account"].as_str().unwrap_or("claude"));
        if usual.provider == "claude" { usual.id } else { "claude".to_owned() }
    }

    /// The same for a super agent: from its own branch, and reporting to it. A sub
    /// agent starts nobody.
    pub fn start_subagent_of(&self, parent: &str, task: &str) -> Answer {
        self.start_subagent_of_on(None, parent, task)
    }

    pub fn start_subagent_of_on(&self, model: Option<&str>, parent: &str, task: &str) -> Answer {
        let model = known_model(model)?;
        let leader = self.task(parent)?;
        if leader["super"] != true {
            return bad("only the chief and the super agents start sub agents");
        }
        let at_work = self.subagents_of(parent).iter().filter(|t| self.running_terminal(t).is_some()).count();
        if at_work >= SUBAGENTS_OF_ONE {
            return bad(format!("{at_work} sub agents already work for you: wait for one, then merge_task, close_task or remove_task it"));
        }
        self.begin_task(task, leader["project"].as_str(), Vec::new(), Some(&self.subagent_account()), Some("subagent"), leader["branch"].as_str(), Some(parent), model)
    }

    fn subagents_of(&self, parent: &str) -> Vec<Value> {
        self.tasks.lock().unwrap().iter().filter(|t| t["parent"] == parent).cloned().collect()
    }

    /// Who leads an agent now: the session that started it, while it runs, else the chief.
    fn leader(&self, parent: &str) -> Option<Arc<Terminal>> {
        self.task(parent).ok().and_then(|task| self.running_terminal(&task))
            .or_else(|| self.free_entry(parent).ok().and_then(|entry| self.free_terminal(&entry)))
            .or_else(|| self.chief())
    }

    /// How many super agents may run at once, as the player set it.
    pub fn super_limit(&self) -> usize {
        self.config()["settings"]["super_limit"].as_str().and_then(|v| v.parse().ok()).unwrap_or(SUPER_LIMITS[0])
    }

    pub fn supers_running(&self) -> usize {
        let tasks = self.tasks.lock().unwrap().clone();
        tasks.iter().filter(|t| t["super"] == true && self.running_terminal(t).is_some()).count()
    }

    /// The sessions that can be a chief: Claude Code's (free ones, then tasks), then
    /// Antigravity's free ones, which have the conductor's tools and instructions too.
    /// Never a mission or a sub agent: each answers to a chief.
    /// With no choice made, the first of them: Claude, when one is open.
    pub fn chief_candidates(&self) -> Vec<Arc<Terminal>> {
        let answering: Vec<String> = self.tasks.lock().unwrap().iter()
            .filter(|t| t["super"] == true || t["subagent"] == true)
            .filter_map(|t| t["id"].as_str().map(str::to_owned)).collect();
        let mut found: Vec<Arc<Terminal>> = self.terminals().into_iter()
            .filter(|t| t.alive() && (t.spec.kind == "claude" || (t.spec.kind == "antigravity" && t.spec.task.is_none())))
            .filter(|t| !t.spec.task.as_ref().is_some_and(|task| answering.contains(task)))
            .collect();
        found.sort_by_key(|t| (t.spec.kind != "claude", t.spec.task.is_some()));
        found
    }

    /// The session the requests go to: the one the player chose, or the first there is.
    pub fn chief(&self) -> Option<Arc<Terminal>> {
        let candidates = self.chief_candidates();
        let chosen = self.chosen_chief.lock().unwrap().clone();
        candidates.iter().find(|t| Some(&t.id) == chosen.as_ref()).cloned().or_else(|| candidates.into_iter().next())
    }

    pub fn choose_chief(&self, terminal: &str) {
        *self.chosen_chief.lock().unwrap() = Some(terminal.to_owned());
    }

    /// Writes a request in the chief's console. An idle session only wakes up on a message.
    fn tell_chief(&self, request: &mut Value) {
        let task = self.task(request["task"].as_str().unwrap_or("")).unwrap_or_default();
        let Some(chief) = self.leader(&led_by(&task)) else { return };
        // Stopped on a question to the player: the Enter after a message would answer it.
        // Left untold, so that it is tried again.
        if stopped_on_a_question(&chief) {
            return;
        }
        let line = format!(
            "[Ai-telier] Demande {} du super agent « {} » : lancer `{}` dans sa copie. Sa raison, donnée par lui : {}. Applique tes règles sur les demandes, puis réponds avec answer_request.",
            request["id"].as_str().unwrap_or(""), console_line(request["title"].as_str().unwrap_or(""), 80),
            console_line(request["command"].as_str().unwrap_or(""), 800), console_line(request["why"].as_str().unwrap_or(""), 400));
        send_message(&chief, &line);
        request["told"] = json!(true);
    }

    /// A super agent's or a sub agent's message for its chief, kept until a chief is there to read it.
    pub fn report_to_chief(&self, ident: &str, message: &str) -> Answer {
        let task = self.task(ident)?;
        if task["super"] != true && task["subagent"] != true {
            return bad("only a super agent or a sub agent tells its chief");
        }
        let message = message.trim();
        if message.is_empty() {
            return bad("a message is needed");
        }
        let who = if task["subagent"] == true { "sub agent" } else { "super agent" };
        let line = format!("[Ai-telier] Message du {who} « {} » ({}, branche {}) : {}",
                           console_line(task["title"].as_str().unwrap_or(""), 80), ident, task["branch"].as_str().unwrap_or(""), console_line(message, 3000));
        let mut waiting = self.unread_reports.lock().unwrap();
        waiting.push((led_by(&task), line.clone()));
        self.deliver_reports(&mut waiting);
        let told = !waiting.iter().any(|(_, kept)| *kept == line);
        Ok(json!({"told": told, "note": if told { "your chief has it" } else { "your chief cannot read now: it will get this as soon as it can" }}))
    }

    /// What the chief and the super agents have not read yet, to those that can read it now:
    /// reports, then requests not told yet, then the messages kept for agents.
    pub fn deliver_waiting_reports(&self) {
        self.deliver_reports(&mut self.unread_reports.lock().unwrap());
        {
            // The asker only retries while it polls: after that, this is who tells.
            let mut requests = self.requests.lock().unwrap();
            let mut told = false;
            for request in requests.iter_mut().filter(|r| r["status"] == "waiting" && r["told"] != true) {
                self.tell_chief(request);
                told |= request["told"] == true;
            }
            if told {
                self.save_requests(&requests);
            }
        }
        // One message for each agent: a second paste right away would join the first.
        let mut looked_at: Vec<String> = Vec::new();
        self.kept_messages.lock().unwrap().retain(|(ident, line)| {
            if self.task(ident).is_err() {
                return false;
            }
            if looked_at.contains(ident) {
                return true;
            }
            looked_at.push(ident.clone());
            let Ok(mission) = self.running_mission(ident) else { return true };
            if stopped_on_a_question(&mission) {
                return true;
            }
            send_message(&mission, line);
            false
        });
    }

    fn deliver_reports(&self, waiting: &mut Vec<(String, String)>) {
        waiting.retain(|(parent, line)| {
            let Some(leader) = self.leader(parent) else { return true };
            // Stopped on a question to the player: the Enter after a message would answer it.
            if stopped_on_a_question(&leader) {
                return true;
            }
            send_message(&leader, line);
            false
        });
    }

    /// Once a super agent or a sub agent has finished answering its chief, its last words go
    /// to whoever leads it by themselves, so that nobody has to open its panel to read them. Not
    /// when it just told its chief itself, nor when it was answering the player, nor
    /// while a super agent only waits for its own sub agents.
    pub fn pass_on_results(&self) {
        let mut agents: Vec<(Value, Arc<Terminal>)> = {
            let tasks = self.tasks.lock().unwrap().clone();
            tasks.into_iter().filter(|t| t["super"] == true || t["subagent"] == true)
                .filter_map(|t| { let terminal = self.running_terminal(&t)?; Some((t, terminal)) }).collect()
        };
        // A super agent after its sub agents: what they just said is for it to answer first.
        agents.sort_by_key(|(task, _)| task["parent"].is_null());
        let busy: Vec<String> = agents.iter().filter(|(_, terminal)| terminal.view()["working"] == true || stopped_on_a_question(terminal))
            .filter_map(|(task, _)| task["parent"].as_str().map(str::to_owned)).collect();
        let mut followed = self.followed.lock().unwrap();
        for (task, terminal) in agents {
            let leads = |parent: &str| task["id"] == parent;
            if busy.iter().any(|parent| leads(parent)) || self.unread_reports.lock().unwrap().iter().any(|(parent, _)| leads(parent)) {
                continue;
            }
            if terminal.view()["working"] == true || stopped_on_a_question(&terminal) {
                continue;
            }
            // A task's folder is used again by later ones: an older file is another task's.
            let Some(path) = self.transcript(&terminal).filter(|path| written_since(path, terminal.started)) else { continue };
            let follower = followed.entry(terminal.id.clone()).or_default();
            follower.follow(Some(path.clone()));
            let items = &follower.conversation.items;
            let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let heard = &task["heard"];
            let before = if heard["file"] == file.as_str() { heard["items"].as_u64().unwrap_or(0) as usize } else { 0 };
            if items.len() <= before {
                continue;
            }
            let Some(result) = crate::chat::result(items) else { continue };
            let now_heard = json!({"file": file, "items": items.len(), "words": head(&result.words, 200)});
            // A conversation continued in another file starts with what was already said;
            // a task from before this was kept: what it said until now is old.
            let old = heard.is_null() || (heard["file"] != now_heard["file"] && heard["words"] == now_heard["words"]);
            let ident = task["id"].as_str().unwrap_or("");
            if let Some(entry) = self.tasks.lock().unwrap().iter_mut().find(|t| t["id"] == ident) {
                entry["heard"] = now_heard;
            }
            self.save_tasks();
            if old || result.told || !result.for_chief {
                continue;
            }
            let who = if task["subagent"] == true { "sub agent" } else { "super agent" };
            let line = format!("[Ai-telier] Résultat du {who} « {} » ({ident}, branche {}), envoyé automatiquement à la fin de son travail : {}",
                               console_line(task["title"].as_str().unwrap_or(""), 80), task["branch"].as_str().unwrap_or(""), console_line(&result.words, 3000));
            self.unread_reports.lock().unwrap().push((led_by(&task), line));
        }
    }

    /// The tokens each session spent, its model and what it does, read from its conversation.
    pub fn read_spent(&self) {
        let terminals = self.terminals();
        let mut followed = self.followed.lock().unwrap();
        followed.retain(|id, _| terminals.iter().any(|terminal| terminal.id == *id));
        for terminal in terminals.iter().filter(|t| t.alive()) {
            // A task's folder is used again by later ones: an older file is another task's.
            let path = self.transcript(terminal).filter(|path| terminal.spec.task.is_none() || written_since(path, terminal.started));
            let Some(path) = path else { continue };
            let follower = followed.entry(terminal.id.clone()).or_default();
            let new = follower.follow(Some(path));
            let (talk, tokens) = (&follower.conversation, follower.conversation.tokens());
            *terminal.spent.lock().unwrap() = json!({"read": tokens.read, "written": tokens.written, "again": tokens.again, "doing": crate::chat::doing(&talk.items),
                                                   "steps": talk.steps.as_ref().map(crate::steps::Steps::value),
                                                   "mockup": talk.mockup.as_ref().map(|(path, title)| json!({"path": path, "title": title}))});
            if new {
                *terminal.last_words.lock().unwrap() = crate::chat::result(&talk.items).map(|end| crate::terminal::LastWords {
                    question: crate::chat::ends_on_a_question(&end.words), text: crate::chat::closing(&end.words), for_chief: end.for_chief,
                }).unwrap_or_default();
            }
            // Claude's is read apart, with what /model changes; until then, the last answer's.
            let mut model = terminal.live_model.lock().unwrap();
            if !talk.model.is_empty() && (terminal.spec.kind == "antigravity" || model.is_empty()) {
                *model = claude_info::model_label(&talk.model);
            }
        }
    }

    fn running_mission(&self, ident: &str) -> Answer<Arc<Terminal>> {
        let task = self.task(ident)?;
        if task["super"] != true && task["subagent"] != true {
            return bad("this task is neither a super agent nor a sub agent");
        }
        self.running_terminal(&task).ok_or_else(|| Problem::Bad("this agent is paused".to_owned()))
    }

    pub fn mission_screen(&self, ident: &str) -> Answer {
        Ok(json!({"screen": self.running_mission(ident)?.screen_text()}))
    }

    pub fn tell_mission(&self, ident: &str, message: &str) -> Answer {
        let message = console_block(message);
        if message.trim().is_empty() {
            return bad("a message is needed");
        }
        let mission = self.running_mission(ident)?;
        let message = if mission.spec.kind == "antigravity" { self.share_images(&message, &mission.spec.folder)? } else { message };
        let line = format!("[Ai-telier, de la part de ton chef] {message}");
        // Held until the message is sent or kept, so that the monitor cannot reorder them.
        let mut kept = self.kept_messages.lock().unwrap();
        // Behind those already kept for it, or on a question the Enter would answer.
        if kept.iter().any(|(agent, _)| agent == ident) || stopped_on_a_question(&mission) {
            kept.push((ident.to_owned(), line));
            return Ok(json!({"ok": true, "told": false, "note": "the agent is stopped on a question to the player; it will get this by itself once it is answered, do not send it again"}));
        }
        send_message(&mission, &line);
        Ok(json!({"ok": true, "told": true}))
    }

    /// A super agent asks its chief to run a command it may not run itself.
    pub fn ask_chief(&self, ident: &str, command: &str, why: &str) -> Answer {
        let task = self.task(ident)?;
        if task["super"] != true {
            return bad("only a super agent asks its chief");
        }
        let command = command.trim();
        if command.is_empty() {
            return bad("a command is needed");
        }
        if let Some(reason) = forbidden(command) {
            return Ok(json!({"status": "refused", "reason": reason}));
        }
        let mut requests = self.requests.lock().unwrap();
        if let Some(known) = requests.iter_mut().find(|r| r["task"] == ident && r["command"] == command && r["delivered"] != true) {
            if known["status"] == "done" || known["status"] == "refused" {
                known["delivered"] = json!(true);
            }
            let known = known.clone();
            self.save_requests(&requests);
            return Ok(known);
        }
        let mut request = json!({"id": new_ident(), "task": ident, "title": task["title"], "project": task["project"], "command": command, "why": why,
                                 "status": "waiting", "asked": now()});
        self.tell_chief(&mut request);
        requests.push(request.clone());
        self.save_requests(&requests);
        drop(requests);
        self.count_request(task["project"].as_str().unwrap_or(""), command);
        Ok(request)
    }

    /// One more time a group of commands is asked, kept on disk across openings.
    fn count_request(&self, project: &str, command: &str) {
        if project.is_empty() {
            return;
        }
        let family = request_family(command);
        let mut counts = self.request_counts.lock().unwrap();
        match counts.iter_mut().find(|c| c["project"] == project && c["family"] == family.as_str()) {
            Some(known) => {
                known["count"] = json!(known["count"].as_u64().unwrap_or(0) + 1);
                known["example"] = json!(command);
                known["last"] = json!(now());
            }
            None => counts.push(json!({"project": project, "family": family, "count": 1, "example": command, "last": now()})),
        }
        let _ = config::write(&self.paths.data.join("request_counts.json"), &Value::Array(counts.clone()));
    }

    /// The groups of commands asked OFTEN_ASKED times or more, not yet allowed
    /// for good nor set aside by the player: the most asked first.
    pub fn often_asked(&self) -> Vec<Value> {
        let mut often: Vec<Value> = self.request_counts.lock().unwrap().iter()
            .filter(|c| c["count"].as_u64().unwrap_or(0) >= OFTEN_ASKED && c["ignored"] != true)
            .filter(|c| {
                let (project, family) = (c["project"].as_str().unwrap_or(""), c["family"].as_str().unwrap_or(""));
                // Never offered what could not be allowed.
                self.has_project(project) && too_wide(family).is_none() && !allowed_by(&self.always_allowed(project), family)
            })
            .cloned().collect();
        often.sort_by_key(|c| std::cmp::Reverse(c["count"].as_u64().unwrap_or(0)));
        often
    }

    /// The player does not want this group offered again.
    pub fn ignore_often_asked(&self, project: &str, family: &str) {
        let mut counts = self.request_counts.lock().unwrap();
        if let Some(known) = counts.iter_mut().find(|c| c["project"] == project && c["family"] == family) {
            known["ignored"] = json!(true);
        }
        let _ = config::write(&self.paths.data.join("request_counts.json"), &Value::Array(counts.clone()));
    }

    /// Where a request stands. Asked again and again while it waits, so a chief
    /// opened later still hears of it.
    pub fn request_status(&self, ident: &str) -> Answer {
        let mut requests = self.requests.lock().unwrap();
        let request = requests.iter_mut().find(|r| r["id"] == ident).ok_or(Problem::NotFound)?;
        if request["status"] == "waiting" && request["told"] != true {
            self.tell_chief(request);
        }
        if request["status"] == "done" || request["status"] == "refused" {
            request["delivered"] = json!(true);
        }
        let request = request.clone();
        self.save_requests(&requests);
        Ok(request)
    }

    /// Kept on disk, the newest KEPT_REQUESTS, so the player reads them after a restart.
    fn save_requests(&self, requests: &[Value]) {
        let kept = &requests[requests.len().saturating_sub(KEPT_REQUESTS)..];
        let _ = config::write(&self.paths.data.join("requests.json"), &Value::Array(kept.to_vec()));
    }

    /// The requests of this session, the newest first: for the player to read, and to allow some for good.
    pub fn recent_requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().iter().rev().take(40).cloned().collect()
    }

    pub fn waiting_requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().iter().filter(|r| r["status"] == "waiting").cloned().collect()
    }

    /// The chief's answer. A yes runs the command in the mission's copy, once.
    pub fn answer_request(self: &Arc<Self>, ident: &str, approve: bool, reason: &str) -> Answer {
        let mut requests = self.requests.lock().unwrap();
        let request = requests.iter_mut().find(|r| r["id"] == ident).ok_or(Problem::NotFound)?;
        if request["status"] != "waiting" {
            return bad("this request has already been answered");
        }
        *self.answered_at.lock().unwrap() = now();
        let command = request["command"].as_str().unwrap_or("").to_owned();
        request["reason"] = json!(reason);
        let refusal = forbidden(&command);
        if !approve || refusal.is_some() {
            if let Some(refusal) = refusal {
                request["reason"] = json!(refusal);
            }
            request["status"] = json!("refused");
            let request = request.clone();
            self.save_requests(&requests);
            return Ok(request);
        }
        let me = self.clone();
        let folder = PathBuf::from(self.task(request["task"].as_str().unwrap_or(""))?["folder"].as_str().unwrap_or(""));
        request["status"] = json!("running");
        let view = request.clone();
        self.save_requests(&requests);
        let ident = ident.to_owned();
        std::thread::spawn(move || {
            let (status, output) = run_request(&me.paths.data.join("requests"), &ident, &command, &folder);
            let mut requests = me.requests.lock().unwrap();
            if let Some(request) = requests.iter_mut().find(|r| r["id"] == ident.as_str()) {
                request["status"] = json!("done");
                request["exit"] = json!(status);
                request["output"] = json!(output);
            }
            me.save_requests(&requests);
            drop(requests);
            me.wake();
        });
        Ok(view)
    }

    fn room_for_a_super(&self) -> Answer<()> {
        let limit = self.super_limit();
        if self.supers_running() >= limit {
            return bad(format!("Déjà {limit} super agents en cours : mets-en un en pause, ou attends qu'il finisse."));
        }
        Ok(())
    }

    /// A super agent: a session on one mission, in its own copy and branch like a
    /// task, under a limit so the quota lasts. Antigravity CLI unless the player chose
    /// one of their Claude accounts for the super agents.
    pub fn start_mission(&self, mission: &str, project: Option<&str>, from_branch: Option<&str>) -> Answer {
        self.room_for_a_super()?;
        let account = self.super_account();
        self.begin_task(mission, project, Vec::new(), Some(&account), Some("super"), from_branch.filter(|b| !b.is_empty()), None, None)
    }

    /// The account the super agents run on.
    pub fn super_account(&self) -> String {
        let chosen = self.config()["settings"]["super_account"].as_str().unwrap_or("").to_owned();
        if self.accounts().iter().any(|a| a.id == chosen) { chosen } else { "antigravity".to_owned() }
    }

    /// A project's branches, the most recent first, and the one open in its folder.
    pub fn project_branches(&self, project: Option<&str>) -> Answer {
        let Some(project) = project.filter(|p| !p.is_empty()).map(str::to_owned).or_else(|| self.active_project()) else {
            return bad("unknown project: none");
        };
        if !self.has_project(&project) {
            return bad(format!("unknown project: {project}"));
        }
        let repo = self.project_path(&project);
        let listed = git(&["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)%09%(subject)", "refs/heads"], &repo)?;
        let branches: Vec<Value> = listed.lines().filter_map(|line| line.split_once('\t')).map(|(name, last)| json!({"name": name, "last_commit": last})).collect();
        Ok(json!({"project": project, "open": git_value(&["branch", "--show-current"], &repo).trim(), "branches": branches}))
    }

    #[allow(clippy::too_many_arguments)]
    fn begin_task(&self, task: &str, project: Option<&str>, images: Vec<Vec<u8>>, account: Option<&str>, role: Option<&str>, from_branch: Option<&str>, parent: Option<&str>, model: Option<&str>) -> Answer {
        let Some(project) = project.filter(|p| !p.is_empty()).map(str::to_owned).or_else(|| self.active_project()) else {
            return bad("unknown project: none");
        };
        if !self.has_project(&project) {
            return bad(format!("unknown project: {project}"));
        }
        let task = task.trim();
        if task.is_empty() {
            return bad("a task is needed");
        }
        let kinds = check_images(&images)?;
        let chosen = account.map(str::to_owned).unwrap_or_else(|| self.config.lock().unwrap()["settings"]["account"].as_str().unwrap_or("claude").to_owned());
        let account = self.account_of(&chosen);
        // The program missing: say so before making a copy.
        if account.provider == "claude" { self.claude_argv(&[])?; } else { self.agy_argv(&[])?; }
        let repo = self.project_path(&project);
        let ident = new_ident();
        let start = match from_branch {
            Some(branch) => format!("refs/heads/{branch}"),
            None => "HEAD".to_owned(),
        };
        let Ok(base) = git(&["rev-parse", "--verify", "--quiet", &start], &repo) else {
            return bad(format!("il n'y a pas de branche {} dans ce projet", from_branch.unwrap_or("")));
        };
        let base = base.trim().to_owned();
        let base_branch = match from_branch {
            Some(branch) => branch.to_owned(),
            None => git(&["branch", "--show-current"], &repo)?.trim().to_owned(),
        };
        let slot = self.free_slot();
        let folder = self.worktree(&repo, &ident, &self.paths.tasks_work, &slot, &start)?;
        let first = task.lines().next().unwrap_or("");
        let title = if first.chars().count() > TITLE_LIMIT { format!("{}…", head(first, TITLE_LIMIT)) } else { first.to_owned() };
        let mut entry = json!({"id": ident, "project": project, "task": task, "title": title,
                               "branch": format!("atelier/{ident}"), "base": base, "base_branch": base_branch,
                               "folder": folder.to_string_lossy(), "created": now(), "account": account.id});
        if let Some(role) = role {
            entry[role] = json!(true);
            entry["heard"] = json!({});
        }
        if let Some(parent) = parent {
            entry["parent"] = json!(parent);
        }
        if let Some(model) = model {
            entry["model"] = json!(model);
        }
        if !images.is_empty() {
            let place = self.images_folder(&ident);
            fs::create_dir_all(&place).map_err(|e| e.to_string())?;
            let mut paths = Vec::new();
            for (number, (raw, kind)) in images.iter().zip(&kinds).enumerate() {
                let path = place.join(format!("image-{}.{kind}", number + 1));
                fs::write(&path, raw).map_err(|e| e.to_string())?;
                paths.push(path.to_string_lossy().into_owned());
            }
            entry["images"] = json!(paths);
        }
        self.tasks.lock().unwrap().push(entry.clone());
        self.save_tasks();
        self.task_session(&entry, false)?;
        if let Some(me) = self.me.upgrade() {
            let (ident, task) = (ident.clone(), task.to_owned());
            std::thread::spawn(move || me.name_task(&ident, &task));
        }
        self.task_view(&ident)
    }

    /// Gives a task a short title, written from its text: its first words stay if
    /// nothing better comes.
    fn name_task(&self, ident: &str, task: &str) {
        let question = format!("{TITLE_ASK}\n\n<task>\n{}\n</task>", head(task, 4000));
        let Some(title) = (self.titler)(&question).ok().and_then(|said| short_title(&said)) else { return };
        let mut tasks = self.tasks.lock().unwrap();
        let Some(entry) = tasks.iter_mut().find(|t| t["id"] == ident) else { return };
        if entry["named"] == true {
            return;
        }
        entry["title"] = json!(title);
        drop(tasks);
        self.save_tasks();
        self.wake();
    }

    fn task(&self, ident: &str) -> Answer<Value> {
        self.tasks.lock().unwrap().iter().find(|t| t["id"] == ident).cloned().ok_or(Problem::NotFound)
    }

    fn running_terminal(&self, task: &Value) -> Option<Arc<Terminal>> {
        let wanted = task["terminal"].as_str()?;
        self.terminals.lock().unwrap().iter().find(|t| t.id == wanted && t.alive()).cloned()
    }

    pub fn resume_task(&self, ident: &str) -> Answer {
        let task = self.task(ident)?;
        if self.running_terminal(&task).is_none() {
            if task["super"] == true {
                self.room_for_a_super()?;
            }
            self.task_session(&task, true)?;
        }
        self.task_view(ident)
    }

    pub fn run_task_tests(&self, ident: &str) -> Answer {
        let task = self.task(ident)?;
        let command = command_of(self.config()["projects"][task["project"].as_str().unwrap_or("")].get("test"));
        if command.is_empty() {
            return bad(format!("no tests for {}", task["project"].as_str().unwrap_or("")));
        }
        self.projects.run_tests_at(&format!("task:{ident}"), Path::new(task["folder"].as_str().unwrap_or("")), command);
        self.task_view(ident)
    }

    pub fn task_tests_output(&self, ident: &str) -> Answer<String> {
        self.task(ident)?;
        Ok(self.projects.output_of(&format!("task:{ident}")))
    }

    pub fn task_diff(&self, ident: &str) -> Answer<String> {
        let task = self.task(ident)?;
        let root = PathBuf::from(task["folder"].as_str().unwrap_or(""));
        let base = task["base"].as_str().unwrap_or("HEAD");
        git(&["add", "-A", "-N"], &root)?; // new files show too, nothing is staged
        let log = git(&["log", "--oneline", &format!("{base}..HEAD")], &root)?;
        let diff = format!("{}\n{}", git(&["diff", "--stat", base], &root)?, git(&["diff", base], &root)?);
        let commits = if log.trim().is_empty() { String::new() } else { format!("Commits:\n{}\n\n", log.trim()) };
        let all = format!("{commits}{diff}");
        Ok(if all.trim().is_empty() { "(no change)".to_owned() } else { all.trim().to_owned() })
    }

    /// A task's work, file by file, for the player to read before keeping it.
    pub fn task_changes(&self, ident: &str) -> Answer<Changes> {
        let task = self.task(ident)?;
        let root = PathBuf::from(task["folder"].as_str().unwrap_or(""));
        changes_in(&root, task["base"].as_str().unwrap_or("HEAD"), task["base_branch"].as_str().unwrap_or(""))
    }

    /// A local agent's work, the same way. Only one started by the player
    /// can be merged from there: a task's agent is its task's to merge.
    pub fn agent_changes(&self, ident: &str) -> Answer<Changes> {
        let agent = self.agent(ident)?;
        let base = if agent.setup.base.is_empty() { "HEAD" } else { agent.setup.base.as_str() };
        changes_in(&agent.setup.root, base, &agent.setup.base_branch)
    }

    /// Keeps a local agent's work, as for a task; not while it works.
    pub fn merge_agent(&self, ident: &str) -> Answer<()> {
        let agent = self.agent(ident)?;
        if agent.working() {
            return bad("cet agent travaille encore : attends qu'il ait fini, ou arrête-le");
        }
        if agent.setup.parent.is_some() {
            return bad("cet agent travaille pour une tâche : c'est elle qui relit et fusionne son travail");
        }
        let repo = self.project_path(&agent.setup.project);
        merge_branch(&repo, &agent.setup.root, &format!("atelier/{ident}"), &agent.setup.base_branch, &agent.setup.title)?;
        self.discard(ident)
    }

    /// Keeps a task's work: what it left unsaved is committed on its branch,
    /// that branch is merged into the one it started from, where that one is open
    /// (the project's folder, or its super agent's copy), and the task goes away with its copy. Nothing moves when
    /// the merge cannot be made cleanly.
    pub fn merge_task(&self, ident: &str) -> Answer<()> {
        let task = self.task(ident)?;
        let root = PathBuf::from(task["folder"].as_str().unwrap_or(""));
        let field = |key: &str| task[key].as_str().unwrap_or("").to_owned();
        // A super agent's sub agent goes into its leader's branch, open in its leader's copy.
        let leader = task["parent"].as_str().and_then(|parent| self.task(parent).ok()).filter(|leader| leader["branch"] == task["base_branch"]);
        let repo = leader.and_then(|leader| leader["folder"].as_str().map(PathBuf::from)).filter(|folder| folder.is_dir())
            .unwrap_or_else(|| self.project_path(task["project"].as_str().unwrap_or("")));
        merge_branch(&repo, &root, &field("branch"), &field("base_branch"), &field("title"))?;
        self.discard_task(ident)
    }

    pub fn discard_task(&self, ident: &str) -> Answer<()> {
        self.drop_task(ident, false)
    }

    /// Deletes a task with its copy, as `discard_task`, but its branch stays in
    /// the project with every commit made.
    pub fn discard_task_but_branch(&self, ident: &str) -> Answer<()> {
        self.drop_task(ident, true)
    }

    /// The files of a task's copy changed and not committed, read now.
    pub fn unsaved_files(&self, ident: &str) -> usize {
        let Ok(task) = self.task(ident) else { return 0 };
        let folder = Path::new(task["folder"].as_str().unwrap_or(""));
        if folder.is_dir() { git_value(&["status", "--porcelain"], folder).lines().count() } else { 0 }
    }

    /// The chief's merge, when the player asks for it: a task's work into the
    /// branch it started from, as the window's « Fusionner » does.
    pub fn merge_task_for_chief(&self, ident: &str) -> Answer {
        let task = self.task(ident)?;
        self.merge_task(ident)?;
        self.wake();
        Ok(json!({"merged": true, "branch": task["branch"], "into": task["base_branch"], "project": task["project"],
                  "note": "the work is in that branch of the project's folder, not pushed; the task, its copy and its branch are gone"}))
    }

    /// Sends a branch of a project to its GitHub (`origin`): the one open in its
    /// folder unless named. Never asks for a password in a window: if it needs one,
    /// it says so.
    pub fn push_branch(&self, project: Option<&str>, branch: Option<&str>) -> Answer {
        let name = project.map(str::to_owned).or_else(|| self.active_project()).unwrap_or_default();
        if !self.has_project(&name) {
            return bad(format!("unknown project: {name}"));
        }
        let repo = self.project_path(&name);
        let branch = match branch.filter(|b| !b.trim().is_empty()) {
            Some(branch) => branch.trim().to_owned(),
            None => git_value(&["branch", "--show-current"], &repo),
        };
        if branch.is_empty() {
            return bad("the project's folder is on no branch: name the branch to push");
        }
        let done = quiet("git")
            .args(["-c", "credential.interactive=false", "push", "origin", &branch])
            .current_dir(&repo)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| Problem::Bad(e.to_string()))?;
        let said = format!("{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr)).trim().to_owned();
        if !done.status.success() {
            return bad(format!("the push of « {branch} » failed, nothing was sent: {said}"));
        }
        Ok(json!({"pushed": true, "project": name, "branch": branch, "said": said}))
    }

    /// Closes a task's session (a mission's, a sub agent's): it shows paused, and
    /// its copy, branch and conversation stay, to resume it later.
    pub fn close_task(&self, ident: &str) -> Answer {
        let task = self.tasks.lock().unwrap().iter().find(|t| t["id"] == ident).cloned().ok_or(Problem::NotFound)?;
        if let Some(terminal) = task["terminal"].as_str() {
            self.close_terminal(terminal);
        }
        self.wake();
        Ok(json!({"id": ident, "closed": true, "note": "its session is closed; its copy, branch and conversation stay: the user can resume it from the Ai-telier"}))
    }

    /// Marks a task finished: its session closes and it goes with the finished
    /// ones, everything of it kept. Or takes that mark back.
    pub fn finish_task(&self, ident: &str, finished: bool) -> Answer<()> {
        let task = self.task(ident)?;
        if let Some(terminal) = task["terminal"].as_str().filter(|_| finished) {
            self.close_terminal(terminal);
        }
        let mut tasks = self.tasks.lock().unwrap();
        let entry = tasks.iter_mut().find(|t| t["id"] == ident).ok_or(Problem::NotFound)?;
        entry["finished"] = if finished { json!(now()) } else { Value::Null };
        drop(tasks);
        self.save_tasks();
        self.wake();
        Ok(())
    }

    /// The same for a kept free session.
    pub fn finish_free_session(&self, ident: &str, finished: bool) -> Answer<()> {
        let entry = self.free_entry(ident)?;
        if let Some(terminal) = entry["terminal"].as_str().filter(|_| finished) {
            self.close_terminal(terminal);
        }
        let mut sessions = self.free_sessions.lock().unwrap();
        let entry = sessions.iter_mut().find(|s| s["id"] == ident).ok_or(Problem::NotFound)?;
        entry["finished"] = if finished { json!(now()) } else { Value::Null };
        drop(sessions);
        self.save_free_sessions();
        self.wake();
        Ok(())
    }

    /// Takes a task off the Ai-telier for good: its session, its copy, its local
    /// agents. Its branch stays, with its commits. Refused while its copy holds
    /// changes not committed, which would be lost.
    pub fn remove_task(&self, ident: &str) -> Answer {
        let task = self.tasks.lock().unwrap().iter().find(|t| t["id"] == ident).cloned().ok_or(Problem::NotFound)?;
        let folder = Path::new(task["folder"].as_str().unwrap_or(""));
        if folder.is_dir() {
            let changes = git(&["status", "--porcelain"], folder).map_err(Problem::Bad)?;
            if !changes.trim().is_empty() {
                return bad(format!("its copy has {} file(s) changed and not committed: commit them on its branch first (tell_mission), or leave it", changes.lines().count()));
            }
        }
        self.drop_task(ident, true)?;
        self.wake();
        Ok(json!({"id": ident, "removed": true, "branch": task["branch"], "note": "its session and copy are gone; its branch stays, with its commits"}))
    }

    fn drop_task(&self, ident: &str, keep_branch: bool) -> Answer<()> {
        let task = {
            let mut tasks = self.tasks.lock().unwrap();
            let at = tasks.iter().position(|t| t["id"] == ident).ok_or(Problem::NotFound)?;
            tasks.remove(at)
        };
        if let Some(wanted) = task["terminal"].as_str() {
            let terminal = {
                let mut terminals = self.terminals.lock().unwrap();
                terminals.iter().position(|t| t.id == wanted).map(|at| terminals.remove(at))
            };
            if let Some(terminal) = terminal {
                terminal.close();
            }
        }
        for agent in self.agents() {
            if agent.setup.parent.as_deref() == Some(ident) {
                let _ = self.discard(&agent.setup.ident);
            }
        }
        let _ = fs::remove_file(self.task_tools_file(ident));
        let _ = fs::remove_file(self.paths.data.join("prompts").join(format!("{ident}.md")));
        for rules in [format!("{ident}.json"), format!("{ident}-claude.json"), format!("{ident}.cmd")] {
            let _ = fs::remove_file(self.paths.data.join("policies").join(rules));
        }
        let repo = self.project_path(task["project"].as_str().unwrap_or(""));
        remove_copy(&repo, Path::new(task["folder"].as_str().unwrap_or("")));
        if let Some(branch) = task["branch"].as_str()
            && !keep_branch {
            let _ = git(&["branch", "-D", branch], &repo);
        }
        let _ = fs::remove_dir_all(self.images_folder(ident));
        self.stats.lock().unwrap().remove(ident);
        self.save_tasks();
        Ok(())
    }

    pub fn task_view(&self, ident: &str) -> Answer {
        let task = self.task(ident)?;
        Ok(self.view_of(&task))
    }

    fn view_of(&self, task: &Value) -> Value {
        let ident = task["id"].as_str().unwrap_or("");
        let attached = task["terminal"].as_str().and_then(|wanted| self.terminals.lock().unwrap().iter().find(|t| t.id == wanted).cloned());
        let running = attached.as_ref().is_some_and(|t| t.alive());
        let stats = self.stats.lock().unwrap().get(ident).cloned().unwrap_or_default();
        let worked = task["worked"].as_f64().unwrap_or(0.0) + attached.as_ref().map(|t| t.worked()).unwrap_or(0.0);
        json!({"id": ident, "project": task["project"], "task": task["task"], "title": task["title"],
               "branch": task["branch"], "base_branch": task["base_branch"], "running": running, "account": task["account"], "super": task["super"] == true, "subagent": task["subagent"] == true,
               "terminal": if running { task["terminal"].clone() } else { Value::Null },
               "parent": task["parent"], "asked_by": task["asked_by"], "commits": stats.commits, "changes": stats.changes, "added": stats.lines.0, "removed": stats.lines.1,
               "tests": self.projects.run_view(&format!("task:{ident}")),
               "worked": worked.round() as i64, "elapsed": (now() - task["created"].as_f64().unwrap_or(0.0)).round() as i64,
               "created": task["created"], "finished": task["finished"], "folder": task["folder"],
               "used": if task["used"].is_null() { &task["created"] } else { &task["used"] }})
    }

    /// Commits and changes of each task: git is too slow to ask every frame.
    pub fn refresh_stats(&self) {
        let tasks = self.tasks.lock().unwrap().clone();
        for task in tasks {
            let folder = PathBuf::from(task["folder"].as_str().unwrap_or(""));
            if !folder.is_dir() {
                continue;
            }
            let changes = git_value(&["status", "--porcelain"], &folder).lines().count() as u64;
            let range = format!("{}..HEAD", task["base"].as_str().unwrap_or("HEAD"));
            let commits = git_value(&["rev-list", "--count", &range], &folder).parse().unwrap_or(0);
            let lines = lines_of(&git_value(&["diff", "--shortstat", task["base"].as_str().unwrap_or("HEAD")], &folder));
            self.stats.lock().unwrap().insert(task["id"].as_str().unwrap_or("").to_owned(), Stats { commits, changes, lines });
        }
    }

    // --- Settings and projects -----------------------------------------------

    pub fn change_setting(&self, key: &str, value: &str) -> Answer<()> {
        let allowed = match key {
            "claude_model" => CLAUDE_MODELS.iter().any(|m| m.0 == value),
            "claude_effort" => CLAUDE_EFFORTS.iter().any(|m| m.0 == value),
            "agent_effort" => AGENT_EFFORTS.iter().any(|m| m.0 == value),
            "project" => self.has_project(value),
            "account" => self.accounts().iter().any(|a| a.id == value),
            "agy_model" => value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.'),
            "sound_volume" => value.parse::<u8>().is_ok_and(|volume| volume <= 100),
            "super_limit" => SUPER_LIMITS.iter().any(|limit| limit.to_string() == value),
            "super_account" => self.accounts().iter().any(|a| a.id == value),
            "window" => crate::ui::saved_window(value).is_some(),
            "side" => value == "open" || value == "closed",
            "theme" => value == "dark" || value == "light",
            "accent" => crate::theme::ACCENTS.iter().any(|a| a.id == value),
            "motion" | "flash" | "progress" => value == "on" || value == "off",
            "aesthetic" | "overlap" => value == "on" || value == "off",
            "finish" => crate::theme::FINISHES.iter().any(|f| f.0 == value),
            "medals" => value == "free" || value == "bar",
            "text_size" => value.parse::<u32>().is_ok_and(|size| (100..=200).contains(&size)),
            "layout" => value == "roulette" || value == "grid",
            "aesthetic_for" => ["both", "claude", "antigravity"].contains(&value),
            "page" => ["home", "work", "projects", "models", "connections", "model", "settings", "usage"].contains(&value),
            "page_project" => value.is_empty() || self.has_project(value),
            _ => false,
        };
        if !allowed {
            return bad(format!("bad setting: {key} = {value}"));
        }
        self.config.lock().unwrap()["settings"][key] = json!(value);
        self.save_config();
        Ok(())
    }

    /// Adds a folder as a project and makes it the current one. Tasks and
    /// agents need git (each gets its own copy and branch): a folder without
    /// it is only made a repository when the window asks (init), after asking.
    pub fn add_project(&self, name: &str, path: &str, test: &str, roblox: bool, init: bool) -> Answer<()> {
        let name = name.trim();
        if !valid_name(name) {
            return bad("a name of 1 to 40 letters, digits, spaces, - or _");
        }
        if self.has_project(name) {
            return bad(format!("there is already a project called {name}"));
        }
        let raw = path.trim().trim_matches('"');
        let expanded = match raw.strip_prefix('~') {
            Some(rest) => format!("{}{rest}", crate::system::home().display()),
            None => raw.to_owned(),
        };
        let folder = PathBuf::from(expanded.replace('/', "\\"));
        if raw.is_empty() || !folder.is_absolute() || !folder.is_dir() {
            return bad(format!("no such folder: {raw}"));
        }
        let top = git_value(&["rev-parse", "--show-toplevel"], &folder);
        let folder = if top.is_empty() { folder } else { PathBuf::from(top.replace('/', "\\")) }; // a folder inside a repository: the repository
        let same = |text: &str| text.replace('\\', "/").trim_end_matches('/').to_lowercase();
        let shown = folder.to_string_lossy().into_owned();
        for (other, settings) in self.config()["projects"].as_object().into_iter().flatten() {
            if same(settings["path"].as_str().unwrap_or("")) == same(&shown) {
                return bad(format!("this folder is already the project {other}"));
            }
        }
        if top.is_empty() {
            if !init {
                return Err(Problem::NeedsGit("this folder is not under git yet".to_owned()));
            }
            git(&["init", "-q"], &folder)?;
        }
        if git(&["rev-parse", "--verify", "HEAD"], &folder).is_err() {
            if !init {
                return Err(Problem::NeedsGit("this repository has no commit yet".to_owned()));
            }
            git(&["add", "-A"], &folder)?;
            let mut args = Vec::new();
            if git_value(&["config", "user.name"], &folder).is_empty() {
                args.extend(["-c", "user.name=Ai-telier", "-c", "user.email=atelier@localhost"]);
            }
            args.extend(["commit", "-q", "--allow-empty", "-m", "Start with the Ai-telier"]);
            git(&args, &folder)?;
        }
        let test = test.trim();
        let mut entry = json!({"path": shown.replace('\\', "/"), "test": if test.is_empty() { Value::Null } else { json!(test) }});
        if roblox {
            entry["serve"] = json!(["rojo", "serve"]);
        }
        {
            let mut config = self.config.lock().unwrap();
            config["projects"][name] = entry;
            config["settings"]["project"] = json!(name);
        }
        self.save_config();
        Ok(())
    }

    /// Whether this project's missions start without asking to trust their copy.
    /// The commands the player lets this project's missions run without asking.
    pub fn always_allowed(&self, project: &str) -> Vec<String> {
        self.config()["projects"][project]["always_allow"].as_array().into_iter().flatten()
            .filter_map(|rule| rule.as_str().map(str::to_owned)).collect()
    }

    /// The player lets this project's missions run a command, and the same with
    /// more words, without asking anyone. From the window only: no agent can
    /// reach this. Refused when it would let through what a mission must never
    /// do, or any code at all.
    pub fn always_allow(&self, project: &str, rule: &str) -> Answer<String> {
        if !self.has_project(project) {
            return bad(format!("unknown project: {project}"));
        }
        let rule = rule.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(reason) = too_wide(&rule) {
            return bad(reason);
        }
        let mut rules = self.always_allowed(project);
        if !rules.contains(&rule) {
            rules.push(rule.clone());
        }
        self.set_always_allowed(project, rules);
        Ok(rule)
    }

    fn skill_homes(&self) -> crate::skills::Homes {
        crate::skills::Homes { claude: self.paths.claude_home.clone(), gemini: self.paths.gemini_home.clone() }
    }

    fn project_folders(&self) -> Vec<(String, PathBuf)> {
        self.config()["projects"].as_object().into_iter().flatten()
            .filter_map(|(name, project)| project["path"].as_str().map(|path| (name.clone(), PathBuf::from(path))))
            .collect()
    }

    /// The skills of Claude Code (the player's, each project's, the account's)
    /// and of Antigravity (the player's, each project's).
    pub fn skills(&self) -> Vec<crate::skills::Skill> {
        crate::skills::list(&self.skill_homes(), &self.project_folders())
    }

    fn skill(&self, folder: &str) -> Answer<crate::skills::Skill> {
        Ok(self.skills().into_iter().find(|s| s.folder == Path::new(folder)).ok_or_else(|| format!("no such skill: {folder}"))?)
    }

    /// The player turns one of their skills on or off, from the window. The
    /// program sees it at the next session it starts.
    pub fn set_skill(&self, folder: &str, on: bool) -> Answer<()> {
        crate::skills::set(&self.skill(folder)?, on)?;
        Ok(())
    }

    /// Whether a skill of Claude's is already in Antigravity, on or off.
    pub fn skill_in_antigravity(&self, skill: &crate::skills::Skill) -> bool {
        crate::skills::antigravity_place(&self.skill_homes(), skill, &self.project_folders()).is_some_and(|p| p.exists())
    }

    /// The player copies a skill of Claude's for Antigravity, from the window:
    /// gives the words in it only Claude understands, to read again.
    pub fn copy_skill_to_antigravity(&self, folder: &str) -> Answer<Vec<String>> {
        let copied = crate::skills::copy_to_antigravity(&self.skill_homes(), &self.skill(folder)?, &self.project_folders())?;
        Ok(copied.to_check)
    }

    pub fn forget_allowed(&self, project: &str, rule: &str) -> Answer<()> {
        if !self.has_project(project) {
            return bad(format!("unknown project: {project}"));
        }
        let rules = self.always_allowed(project).into_iter().filter(|known| known != rule).collect();
        self.set_always_allowed(project, rules);
        Ok(())
    }

    /// Keeps the list, and gives it at once to the missions of the project at work:
    /// their guard reads its rules before each command.
    fn set_always_allowed(&self, project: &str, rules: Vec<String>) {
        self.config.lock().unwrap()["projects"][project]["always_allow"] = json!(rules);
        self.save_config();
        let config = self.config();
        let test = command_of(config["projects"][project].get("test"));
        let allow = antigravity::mission_settings(&test, &rules)["permissions"]["allow"].clone();
        let missions: Vec<Value> = self.tasks.lock().unwrap().iter().filter(|t| t["super"] == true && t["project"] == project).cloned().collect();
        for mission in missions {
            let file = self.paths.data.join("policies").join(format!("{}.json", mission["id"].as_str().unwrap_or("")));
            let Ok(text) = fs::read_to_string(&file) else { continue };
            let Ok(mut settings) = serde_json::from_str::<Value>(&text) else { continue };
            settings["permissions"]["allow"] = allow.clone();
            let _ = config::write(&file, &settings);
        }
        self.wake();
    }

    /// The player lets this project's missions run Python and Blender at low rights (`run_python`, `run_blender`).
    pub fn set_confined_code(&self, name: &str, allowed: bool) -> Answer<()> {
        if !self.has_project(name) {
            return bad(format!("unknown project: {name}"));
        }
        self.config.lock().unwrap()["projects"][name]["confined_code"] = json!(allowed);
        self.save_config();
        Ok(())
    }

    /// A mission's Python or Blender code, run at low rights in its copy: it
    /// reads like the user, but writes only in art/3d, its copy's and the
    /// project's, and stops after a few minutes. Only where the player turned
    /// it on for the project.
    pub fn run_confined(&self, ident: &str, kind: &str, code: &str) -> Answer {
        let task = self.task(ident)?;
        if task["super"] != true {
            return bad("only a super agent runs code this way");
        }
        let project = task["project"].as_str().unwrap_or("").to_owned();
        if self.config()["projects"][project.as_str()]["confined_code"] != true {
            return bad("the user has not allowed Python and Blender for this project's super agents: ask your chief with ask_chief instead");
        }
        if code.trim().is_empty() {
            return bad("some code is needed");
        }
        let program = match kind {
            "python" => crate::system::on_path("python").or_else(|| crate::system::on_path("py")).ok_or_else(|| Problem::Bad("Python is not installed".to_owned()))?,
            "blender" => self.config()["blender"].as_str().map(PathBuf::from).filter(|p| p.is_file()).or_else(crate::blender::find)
                .ok_or_else(|| Problem::Bad("Blender is not installed".to_owned()))?,
            _ => return bad(format!("unknown kind: {kind}")),
        };
        let copy = PathBuf::from(task["folder"].as_str().unwrap_or(""));
        let writable = [copy.join("art").join("3d"), self.project_path(&project).join("art").join("3d")];
        for folder in &writable {
            crate::confined::mark_low(folder).map_err(Problem::Bad)?;
        }
        let scratch = crate::confined::scratch(&self.paths.data).map_err(Problem::Bad)?;
        let run = format!("{ident}-{}", crate::system::random_id());
        let script = scratch.join(format!("{run}.py"));
        fs::write(&script, code).map_err(|e| e.to_string())?;
        let script_text = script.to_string_lossy().into_owned();
        let args: Vec<String> = if kind == "python" { vec![script_text] } else { vec!["-b".to_owned(), "--factory-startup".to_owned(), "--python".to_owned(), script_text] };
        let temp = scratch.join("tmp").to_string_lossy().into_owned();
        let env = vec![("TEMP".to_owned(), temp.clone()), ("TMP".to_owned(), temp), ("PYTHONDONTWRITEBYTECODE".to_owned(), "1".to_owned()),
                       ("ATELIER_ART".to_owned(), writable[0].to_string_lossy().into_owned()),
                       ("ATELIER_PROJECT_ART".to_owned(), writable[1].to_string_lossy().into_owned())];
        let log = scratch.join(format!("{run}.log"));
        let ran = crate::confined::run(&program, &args, &copy, &env, &log, Duration::from_secs(CONFINED_LIMIT));
        let _ = fs::remove_file(&script);
        let _ = fs::remove_file(&log);
        let ran = ran.map_err(Problem::Bad)?;
        Ok(json!({"exit": ran.code, "stopped": ran.stopped, "output": tail(&ran.output, 8000),
                  "writable": writable.iter().map(|f| f.to_string_lossy().into_owned()).collect::<Vec<_>>(),
                  "note": if ran.stopped { format!("stopped after {CONFINED_LIMIT} s") } else { "it could write only in the writable folders".to_owned() }}))
    }

    pub fn set_project_trust(&self, name: &str, trusted: bool) -> Answer<()> {
        if !self.has_project(name) {
            return bad(format!("unknown project: {name}"));
        }
        self.config.lock().unwrap()["projects"][name]["trust_missions"] = json!(trusted);
        self.save_config();
        Ok(())
    }

    /// Whether a project is a Roblox game: Rojo and Studio are offered for those.
    /// A command of its own to serve it comes back if it is one again.
    pub fn set_project_roblox(&self, name: &str, roblox: bool) -> Answer<()> {
        if !self.has_project(name) {
            return bad(format!("unknown project: {name}"));
        }
        if !roblox {
            self.projects.stop_rojo(name);
        }
        {
            let mut config = self.config.lock().unwrap();
            let project = &mut config["projects"][name];
            let served = !command_of(project.get("serve")).is_empty();
            if roblox && !served {
                let before = project["serve_before"].take();
                project["serve"] = if command_of(Some(&before)).is_empty() { json!(["rojo", "serve"]) } else { before };
            } else if !roblox && served {
                project["serve_before"] = project["serve"].take();
            }
        }
        self.save_config();
        Ok(())
    }

    /// Forgets a project; its folder is left as it is.
    pub fn remove_project(&self, name: &str) -> Answer<()> {
        if !self.has_project(name) {
            return bad(format!("unknown project: {name}"));
        }
        let busy = self.tasks.lock().unwrap().iter().any(|t| t["project"] == name)
            || self.agents.lock().unwrap().iter().any(|a| a.setup.project == name);
        if busy {
            return bad("Supprime d'abord ses tâches et ses agents.");
        }
        self.projects.stop_rojo(name);
        {
            let mut config = self.config.lock().unwrap();
            config["projects"].as_object_mut().ok_or("projects")?.remove(name);
            if config["settings"]["project"] == name {
                config["settings"]["project"] = json!("");
            }
        }
        self.save_config();
        Ok(())
    }

    /// The project a session means: the one named, else its task's, else the chosen one.
    fn project_for(&self, body: &Value) -> String {
        if let Some(project) = body["project"].as_str().filter(|p| !p.is_empty()) {
            return project.to_owned();
        }
        let of_task = body["task"].as_str().and_then(|id| self.task(id).ok()).and_then(|t| t["project"].as_str().map(str::to_owned));
        of_task.or_else(|| self.active_project()).unwrap_or_default()
    }

    /// The categories the player can put a project in: the usual ones, then theirs.
    pub fn categories(&self) -> Vec<String> {
        let mut all: Vec<String> = CATEGORIES.iter().map(|c| c.to_string()).collect();
        let config = self.config();
        let theirs = config["settings"]["categories"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned);
        let used = config["projects"].as_object().into_iter().flatten().filter_map(|(_, p)| p["category"].as_str().map(str::to_owned));
        for category in theirs.chain(used) {
            if !all.contains(&category) {
                all.push(category);
            }
        }
        all
    }

    /// Puts a project in a category, made if new.
    pub fn set_project_category(&self, name: &str, category: &str) -> Answer {
        let category = category.trim();
        if !self.has_project(name) {
            return bad(format!("unknown project: {name}"));
        }
        if !valid_name(category) {
            return bad("une catégorie de 1 à 40 lettres, chiffres, espaces, - ou _");
        }
        {
            let mut config = self.config.lock().unwrap();
            config["projects"][name]["category"] = json!(category);
            if !CATEGORIES.contains(&category) {
                let mut theirs: Vec<Value> = config["settings"]["categories"].as_array().cloned().unwrap_or_default();
                if !theirs.iter().any(|c| c == category) {
                    theirs.push(json!(category));
                    config["settings"]["categories"] = json!(theirs);
                }
            }
        }
        self.save_config();
        self.wake();
        Ok(json!({"project": name, "category": category}))
    }

    // --- The 3D models -------------------------------------------------------

    /// Where a project's 3D models are kept, one folder each.
    pub fn models_folder(&self, project: &str) -> PathBuf {
        self.project_path(project).join("art").join("3d")
    }

    /// The 3D models saved in a project, or in all of them: newest first.
    /// What a project's page shows besides its discussions, read from its folder:
    /// `history`, `commit` (with a hash), `docs`, `doc` (with a note's path), `metrics`,
    /// `map`, `art` (with a kind). Only reads.
    pub fn insight(&self, project: &str, what: &str, detail: &str) -> Answer {
        if !self.has_project(project) {
            return bad(format!("unknown project: {project}"));
        }
        let folder = self.project_path(project);
        let read = |answer: Result<Value, String>| answer.map_err(Problem::Bad);
        match what {
            "history" => read(crate::insights::history(&folder, 300).map(|c| json!(c))),
            "commit" => read(crate::insights::commit_files(&folder, detail).map(|c| json!(c))),
            "docs" => Ok(json!(crate::insights::docs(&folder))),
            "doc" => read(crate::insights::read_doc(&folder, detail).map(|t| json!(t))),
            "metrics" => Ok(crate::insights::metrics(&folder)),
            "map" => read(crate::insights::code_map(&folder)),
            "art" => read(crate::insights::art(&folder, detail).map(|a| json!(a))),
            _ => bad(format!("nothing called {what}")),
        }
    }

    pub fn models(&self, project: Option<&str>) -> Answer {
        let projects: Vec<String> = match project.filter(|p| !p.is_empty()) {
            Some(project) if !self.has_project(project) => return bad(format!("unknown project: {project}")),
            Some(project) => vec![project.to_owned()],
            None => self.config()["projects"].as_object().map(|p| p.keys().cloned().collect()).unwrap_or_default(),
        };
        let mut models: Vec<Value> = projects.iter().flat_map(|project| models_in(project, &self.models_folder(project))).collect();
        models.sort_by(|a, b| b["updated"].as_f64().unwrap_or(0.0).total_cmp(&a["updated"].as_f64().unwrap_or(0.0)));
        Ok(json!({"models": models}))
    }

    /// Saves what the Blender scene holds as a model of a project: its .blend, an
    /// FBX for Roblox Studio, a picture and what it is made of, in
    /// art/3d/<name>/ of the project. Saved again under the same name, it is updated.
    pub fn save_model(&self, name: &str, title: Option<&str>, project: Option<&str>) -> Answer {
        let Some(project) = project.filter(|p| !p.is_empty()).map(str::to_owned).or_else(|| self.active_project()) else {
            return bad("unknown project: none");
        };
        if !self.has_project(&project) {
            return bad(format!("unknown project: {project}"));
        }
        let slug = model_slug(name);
        if slug.is_empty() {
            return bad("a model needs a name, such as « epee longue »");
        }
        let title = title.map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned).unwrap_or_else(|| name.trim().to_owned());
        let folder = self.models_folder(&project).join(&slug);
        let wait = Duration::from_secs(120);
        crate::blender::command(self.blender_port, "execute_code",
                                json!({"code": crate::blender::save_code(&folder, &slug, &title, &project)}), wait)?;
        let picture = folder.join("preview.png");
        let shown = json!({"filepath": picture.to_string_lossy(), "width": 512, "height": 512, "yaw": -35, "pitch": 20, "zoom": 1});
        if crate::blender::command(self.blender_port, "atelier_view", shown, wait).is_err() {
            // Blender's own window: its add-on knows only its 3D view's picture.
            let _ = crate::blender::command(self.blender_port, "get_viewport_screenshot",
                                            json!({"max_size": 512, "filepath": picture.to_string_lossy(), "format": "png"}), wait);
        }
        self.wake();
        models_in(&project, &self.models_folder(&project)).into_iter().find(|m| m["name"] == slug.as_str())
            .ok_or_else(|| Problem::Bad(format!("Blender did not write the model in {}", folder.display())))
    }

    /// A session saw the hidden Blender's scene at this change.
    pub fn blender_was_looked_at(&self, changes: u64) {
        *self.blender_looked.lock().unwrap() = Some(changes);
    }

    /// A session's save: refused while the scene has changed since it was last
    /// looked at, so that a model is never called done unseen. Blender's own
    /// window keeps no count of changes: there, it is saved as asked.
    pub fn save_looked_model(&self, name: &str, title: Option<&str>, project: Option<&str>) -> Answer {
        let Ok(now) = crate::blender::changes(self.blender_port) else {
            return self.save_model(name, title, project);
        };
        if *self.blender_looked.lock().unwrap() != Some(now) {
            return bad("not saved: the model has changed since you last looked at it. Look at it with blender_look_around, compare it with the reference (proportions, parts that float or go through each other, colours), fix what is wrong, look again, then save");
        }
        let saved = self.save_model(name, title, project)?;
        // Saving is a change of its own: what was seen is still what is saved.
        if let Ok(after) = crate::blender::changes(self.blender_port) {
            self.blender_was_looked_at(after);
        }
        Ok(saved)
    }

    /// Opens a saved model in the Blender panel, in place of its scene.
    pub fn open_model(&self, project: &str, name: &str) -> Answer {
        if !self.has_project(project) {
            return bad(format!("unknown project: {project}"));
        }
        let blend = self.models_folder(project).join(name).join(format!("{name}.blend"));
        if model_slug(name) != name || !blend.is_file() {
            return bad(format!("no model {name} in {project}"));
        }
        if self.window_blender_alive() == Some(true) || (crate::blender::answers(self.blender_port) && !self.hidden_blender_alive()) {
            return bad(format!("Blender est ouvert dans sa fenêtre : ouvre-le là, avec Fichier > Ouvrir : {}", blend.display()));
        }
        if self.hidden_blender_alive() {
            crate::blender::command(self.blender_port, "atelier_open", json!({"filepath": blend.to_string_lossy()}), Duration::from_secs(60))?;
            self.show_blender()?;
        } else {
            let scene = self.blender_scene();
            fs::create_dir_all(scene.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
            fs::copy(&blend, &scene).map_err(|e| e.to_string())?;
            self.show_blender()?;
        }
        Ok(json!({"opened": name, "project": project}))
    }

    pub fn project_view(&self, name: &str) -> Answer {
        if !self.has_project(name) {
            return bad(format!("unknown project: {name}"));
        }
        Ok(self.projects.view(name, &self.config()["projects"][name]))
    }

    /// Every link of a project as it stands: Roblox Studio through Rojo, its GitHub
    /// (read again at most once a minute, unless `github_now`), and the accounts as
    /// last read. Starts programs and waits on the network: never from a frame.
    pub fn connections(&self, project: &str, github_now: bool) -> Value {
        let config = self.config();
        let known = !project.is_empty() && self.has_project(project);
        let settings = &config["projects"][project];
        let roblox = known && !command_of(settings.get("serve")).is_empty();
        let (rojo, studio) = if roblox { (self.projects.rojo_running(project), self.projects.studio()) } else { (false, false) };
        let github = if known {
            let fresh = self.github.lock().unwrap().get(project).filter(|(at, _)| !github_now && now() - at < 60.0).map(|(_, reading)| reading.clone());
            fresh.unwrap_or_else(|| {
                let reading = crate::connections::github(Path::new(settings["path"].as_str().unwrap_or("")));
                self.github.lock().unwrap().insert(project.to_owned(), (now(), reading.clone()));
                reading
            })
        } else {
            Value::Null
        };
        let accounts: Vec<Value> = self.logins().into_iter().map(|(account, login)| json!({
            "id": account.id, "name": account.name, "provider": account.provider,
            "connected": login["connected"], "email": login["email"],
        })).collect();
        json!({
            "project": project,
            "roblox": roblox,
            "studio": {"rojo": rojo, "ours": roblox && self.projects.rojo_ours(project), "open": studio,
                       "ready": crate::connections::studio_ready(rojo, studio), "steps": crate::connections::studio_steps(rojo, studio)},
            "github": github,
            "blender": self.blender_state(),
            "accounts": accounts,
        })
    }

    /// Blender's program: the one set in the config (`blender`), or the newest on this PC.
    pub fn blender_path(&self) -> Option<PathBuf> {
        match self.config()["blender"].as_str() {
            Some(set) => Some(PathBuf::from(set)).filter(|exe| exe.is_file()),
            None => crate::blender::find(),
        }
    }

    /// Whether the bundled add-on is in this Blender, as last put there.
    fn blender_addon_in(&self, exe: &Path) -> bool {
        self.config()["blender_addon"] == format!("{}|{}", exe.display(), crate::blender::addon_mark()).as_str()
    }

    /// What the Ai-telier sees of Blender. Knocks on the add-on's door: never from a frame.
    pub fn blender_state(&self) -> Value {
        let exe = self.blender_path();
        let addon = exe.as_deref().is_some_and(|exe| self.blender_addon_in(exe));
        let hidden = self.hidden_blender_alive();
        // Its own window, linked: the panel's Blender answers too, but has none.
        let open = crate::blender::answers(self.blender_port) && !hidden;
        json!({
            "path": exe.as_ref().map(|e| e.display().to_string()),
            "installed": exe.is_some(), "addon": addon, "open": open, "ready": open,
            "busy": self.blender_busy.load(Ordering::SeqCst), "said": *self.blender_said.lock().unwrap(),
            "hidden": hidden, "pane": self.blender_pane(),
            // Opened by the Ai-telier, then closed before or after linking.
            "window_closed": self.window_blender_alive() == Some(false) && !open,
            "steps": crate::blender::steps(exe.is_some(), addon, open),
        })
    }

    /// Puts the add-on into Blender if it is not there yet, then opens Blender,
    /// unless it already answers. In the background: installing takes a few seconds.
    pub fn open_blender(self: &Arc<Self>) -> Answer<()> {
        let Some(exe) = self.blender_path() else { return bad("Blender n'est pas installé") };
        if self.blender_busy.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.blender_said.lock().unwrap().clear();
        let me = self.clone();
        std::thread::spawn(move || {
            let made = me.make_blender_ready(&exe);
            if let Err(problem) = made {
                *me.blender_said.lock().unwrap() = problem;
            }
            me.blender_busy.store(false, Ordering::SeqCst);
            me.wake();
        });
        Ok(())
    }

    fn make_blender_ready(&self, exe: &Path) -> Result<(), String> {
        if !self.blender_addon_in(exe) {
            crate::blender::install_addon(exe, &self.paths.data.join("blender").join("blender_mcp.py"))?;
            self.config.lock().unwrap()["blender_addon"] = json!(format!("{}|{}", exe.display(), crate::blender::addon_mark()));
            self.save_config();
        }
        // The panel's Blender hands its scene over to the window.
        if self.hidden_blender_alive() {
            let _ = crate::blender::command(self.blender_port, "atelier_hand_over", json!({}), Duration::from_secs(30));
            self.stop_hidden_blender();
            // The add-on gives up for good when it finds its port taken: wait until it is free.
            let freed = std::time::Instant::now();
            while crate::blender::answers(self.blender_port) && freed.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if crate::blender::answers(self.blender_port) {
            return Ok(());
        }
        // Its own window: nothing of it is the Ai-telier's to close. What it says
        // goes to a log, to know why its add-on did not link, if it does not.
        let mut window = quiet(exe);
        let scene = self.blender_scene();
        if scene.is_file() {
            window.arg(&scene);
        }
        let folder = self.paths.data.join("blender");
        let _ = fs::create_dir_all(&folder);
        let log = fs::File::create(folder.join("window.log")).ok();
        let err = log.as_ref().and_then(|log| log.try_clone().ok());
        let child = window
            .env("BLENDERMCP_NO_UPDATE_CHECK", "1")
            .env("BLENDER_PORT", self.blender_port.to_string())
            .stdin(Stdio::null())
            .stdout(log.map(Stdio::from).unwrap_or_else(Stdio::null))
            .stderr(err.map(Stdio::from).unwrap_or_else(Stdio::null))
            .spawn()
            .map_err(|e| format!("Blender ne s'ouvre pas : {e}"))?;
        *self.blender_window.lock().unwrap() = Some(child);
        Ok(())
    }

    /// Blender's window opened by the Ai-telier: None if it never was, else whether it still runs.
    pub fn window_blender_alive(&self) -> Option<bool> {
        let mut window = self.blender_window.lock().unwrap();
        window.as_mut().map(|child| matches!(child.try_wait(), Ok(None)))
    }

    /// The scene the Blender panel works on, kept between two openings.
    pub fn blender_scene(&self) -> PathBuf {
        self.paths.data.join("blender").join("scene.blend")
    }

    /// Whether the Blender panel is open.
    pub fn blender_pane(&self) -> bool {
        self.blender_pane.load(Ordering::SeqCst)
    }

    /// Whether the Blender without a window, the panel's, still runs.
    pub fn hidden_blender_alive(&self) -> bool {
        let mut hidden = self.blender_hidden.lock().unwrap();
        match hidden.as_mut().map(|child| child.try_wait()) {
            Some(Ok(None)) => true,
            Some(_) => {
                *hidden = None;
                false
            }
            None => false,
        }
    }

    /// Opens the Blender panel, with Blender started without a window for it, unless
    /// a Blender already answers (its own window, or the panel's). Returns whether
    /// that Blender is in its own window.
    pub fn show_blender(&self) -> Answer<bool> {
        let shown = || {
            self.blender_pane.store(true, Ordering::SeqCst);
            self.wake();
        };
        // Blender's window being opened: its add-on must find its port free.
        if self.blender_busy.load(Ordering::SeqCst) || self.window_blender_alive() == Some(true) {
            shown();
            return Ok(true);
        }
        if self.hidden_blender_alive() {
            shown();
            return Ok(false);
        }
        if crate::blender::answers(self.blender_port) {
            shown();
            return Ok(true);
        }
        let Some(exe) = self.blender_path() else { return bad("Blender n'est pas installé") };
        shown();
        let child = crate::blender::start_hidden(&exe, &self.paths.data.join("blender").join("atelier_view.py"), &self.blender_scene(),
                                                 self.blender_port, std::process::id())?;
        *self.blender_hidden.lock().unwrap() = Some(child);
        Ok(false)
    }

    /// Closes the Blender panel, and the Blender without a window with it: its scene is saved.
    pub fn hide_blender(&self) {
        self.blender_pane.store(false, Ordering::SeqCst);
        self.stop_hidden_blender();
        self.wake();
    }

    /// Asks the panel's Blender to stop, and makes sure it did.
    fn stop_hidden_blender(&self) {
        let Some(mut child) = self.blender_hidden.lock().unwrap().take() else { return };
        if matches!(child.try_wait(), Ok(None)) {
            let _ = crate::blender::command(self.blender_port, "quit", json!({}), Duration::from_secs(5));
            for _ in 0..50 {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = child.kill();
        }
        let _ = child.wait();
    }

    /// Starts the panel's scene again from Blender's own first scene: a cube, a light, a camera.
    pub fn new_blender_scene(&self) -> Answer<()> {
        if !self.hidden_blender_alive() {
            return bad("Blender n'est pas ouvert dans l'Ai-telier");
        }
        crate::blender::command(self.blender_port, "atelier_new", json!({}), Duration::from_secs(30))?;
        Ok(())
    }

    pub fn start_rojo(&self, name: &str) -> Answer<()> {
        Ok(self.projects.start_rojo(name, &self.config()["projects"][name])?)
    }

    pub fn run_project_tests(&self, name: &str) -> Answer<()> {
        let config = self.config();
        let settings = &config["projects"][name];
        let command = command_of(settings.get("test"));
        if command.is_empty() {
            return bad(format!("no tests for {name}"));
        }
        self.projects.run_tests_at(name, Path::new(settings["path"].as_str().unwrap_or("")), command);
        Ok(())
    }

    // --- What everything reads -----------------------------------------------

    /// Takes a new reading of the processors: the load since the one before.
    pub fn read_processor(&self) {
        let now = crate::system::processor_times();
        let mut processor = self.processor.lock().unwrap();
        if let (Some(before), Some(after)) = (processor.0, now) {
            processor.1 = crate::system::processor_percent(before, after);
        }
        processor.0 = now;
    }

    pub fn gpu_reading(&self) -> Option<Value> {
        self.gpu.lock().unwrap().1.clone()
    }

    pub fn account_info(&self) -> Option<Value> {
        self.account.lock().unwrap().clone()
    }

    pub fn usage_info(&self) -> Option<Value> {
        self.usage.lock().unwrap().clone()
    }

    /// Plays a sound at the volume the player set.
    pub fn play_sound(&self, sound: crate::sounds::Sound) {
        let volume = self.config()["settings"]["sound_volume"].as_str().and_then(|v| v.parse().ok()).unwrap_or(100);
        (self.sound)(sound, volume);
    }

    /// Every account with its limits as last read, in the order they were added: `connected` is
    /// null until its login is read. Antigravity's limits are in `agy_usage`.
    fn plans_view(&self) -> Vec<Value> {
        let (main, added) = (self.usage_info(), self.added_usage.lock().unwrap().clone());
        self.logins().into_iter().map(|(account, login)| {
            let limits = match (&account.home, account.provider.as_str()) {
                (Some(_), _) => json!(added.get(&account.id)),
                (None, "claude") => main.as_ref().map_or(Value::Null, |main| main["limits"].clone()),
                _ => Value::Null,
            };
            json!({"name": account.name, "provider": account.provider, "added": account.home.is_some(), "connected": login["connected"], "limits": limits})
        }).collect()
    }

    /// What the plans allow, read now: Claude's, then Antigravity's.
    pub fn read_usage(&self) {
        let claude = self.config()["claude"].as_str().unwrap_or("").to_owned();
        let mut readings = Vec::new();
        if let Some(limits) = claude_info::usage(&claude, &self.paths.usage) {
            readings.extend(crate::quota::claude_reading(&limits, now()));
            *self.usage.lock().unwrap() = Some(json!({"limits": limits, "checked": now()}));
        }
        for account in self.accounts().into_iter().filter(|account| account.provider == "claude" && account.home.is_some()) {
            if let Some(limits) = claude_info::usage_in(&claude, &self.paths.usage, account.home.as_deref()) {
                self.added_usage.lock().unwrap().insert(account.id, limits);
            }
        }
        readings.extend(crate::quota::antigravity_readings(&self.read_agy_usage(), now()));
        if !readings.is_empty() {
            let mut ledger = self.ledger.lock().unwrap();
            ledger.follow(&self.paths.claude_home, &self.paths.gemini_home, now());
            // A file held open elsewhere is written at the next reading.
            let _ = ledger.note(&self.paths.data.join(crate::quota::FILE), &readings, now());
        }
    }

    pub fn refresh_usage(&self) {
        self.usage_now.store(true, Ordering::SeqCst);
    }

    /// The panels, a kept free session's or a task's under its name as it is now.
    fn terminals_view(&self) -> Vec<Value> {
        let sessions = self.free_sessions.lock().unwrap().clone();
        let tasks = self.tasks.lock().unwrap().clone();
        self.terminals().iter().map(|terminal| {
            let mut view = terminal.view();
            if let Some(entry) = sessions.iter().find(|s| s["terminal"] == terminal.id.as_str()) {
                view["title"] = entry["name"].clone();
                view["free"] = entry["id"].clone();
            } else if let Some(task) = tasks.iter().find(|t| t["terminal"] == terminal.id.as_str()) {
                view["title"] = task["title"].clone();
            }
            view
        }).collect()
    }

    pub fn state(&self) -> Value {
        let agents: Vec<Value> = self.agents().iter().map(|a| a.view()).collect();
        let speed: f64 = self.agents().iter().filter(|a| a.status() == "running").map(|a| a.speed()).sum();
        let tasks: Vec<Value> = self.tasks.lock().unwrap().iter().map(|t| self.view_of(t)).collect();
        let config = self.config();
        let project_list: Vec<Value> = config["projects"].as_object().into_iter().flatten().map(|(name, settings)| {
            json!({"name": name, "path": settings["path"], "roblox": !command_of(settings.get("serve")).is_empty(),
                   "test": command_of(settings.get("test")).join(" "), "category": category_of(settings)})
        }).collect();
        json!({"model": self.backend.view(), "agents": agents, "tasks": tasks,
               "project": self.active_project(), "project_list": project_list, "categories": self.categories(),
               "terminals": self.terminals_view(), "free_sessions": self.free_sessions_view(),
               "speed": ((speed * 10.0).round() / 10.0).abs(), "settings": config["settings"],
               "agy_usage": self.agy_usage.lock().unwrap().clone(), "agy_models": self.agy_models.lock().unwrap().clone(), "agy_update": self.agy_update_state(), "gpu": self.gpu_reading(), "requests": self.waiting_requests().len(), "often_asked": self.often_asked().len(), "request_ids": self.waiting_requests().iter().map(|r| r["id"].clone()).collect::<Vec<_>>(), "answered_at": *self.answered_at.lock().unwrap(), "chief": self.chief().is_some(), "chief_id": self.chief().map(|t| t.id.clone()), "processor": self.processor.lock().unwrap().1, "account": self.account_info(), "usage": self.usage_info(), "plans": self.plans_view()})
    }

    /// The slow readings, in the background, so the window never waits: task
    /// stats, the card, each panel's real model, the plan's limits.
    /// The files a task leaves beside the app (its tools, its rules, its first
    /// words), once the task itself is gone: left by an older version, or by a
    /// task removed while the app was closing. Only files named after a task.
    pub fn sweep_leftovers(&self) -> usize {
        let known: HashSet<String> = self.tasks.lock().unwrap().iter().filter_map(|t| t["id"].as_str().map(str::to_owned)).collect();
        let mut swept = 0;
        for (folder, ends) in [("policies", &["-claude.json", ".json", ".cmd"][..]), ("mcp", &[".json"][..]), ("prompts", &[".md"][..])] {
            let Ok(entries) = fs::read_dir(self.paths.data.join(folder)) else { continue };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Some(ident) = ends.iter().find_map(|end| name.strip_suffix(end)) else { continue };
                if entry.path().is_file() && looks_like_a_task(ident) && !known.contains(ident) && fs::remove_file(entry.path()).is_ok() {
                    swept += 1;
                }
            }
        }
        swept
    }

    pub fn start_monitor(self: &Arc<Self>) {
        self.sweep_leftovers();
        // Its own updater stays off (system::keep_updaters_quiet): it is updated here instead.
        self.update_antigravity();
        let me = self.clone();
        std::thread::spawn(move || {
            let mut last_usage = 0.0;
            let mut tick = 0u64;
            // Nothing to read on a PC without an NVIDIA card: stop asking.
            let mut has_gpu = true;
            loop {
                me.read_processor();
                me.pass_on_results();
                me.read_spent();
                me.deliver_waiting_reports();
                if tick % 3 == 0 {
                    me.refresh_stats();
                }
                // nvidia-smi is a program started each time: every ten seconds is enough.
                if tick % 5 == 0 {
                    if has_gpu {
                        let reading = read_gpu();
                        has_gpu = reading.is_some();
                        *me.gpu.lock().unwrap() = (now(), reading);
                    }
                    me.read_models();
                }
                if tick % 30 == 0 {
                    me.refresh_logins();
                }
                if me.usage_now.swap(false, Ordering::SeqCst) || now() - last_usage > USAGE_EVERY {
                    last_usage = now();
                    me.read_usage();
                    if me.agy_models.lock().unwrap().is_empty() {
                        me.refresh_models();
                    }
                }
                me.wake();
                tick += 1;
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }

    /// Each Claude Code panel's real model, read from its conversation (it may change with /model).
    fn read_models(&self) {
        for terminal in self.terminals() {
            if terminal.spec.kind != "claude" {
                continue;
            }
            let found = claude_info::session_model(&terminal.spec.folder, terminal.started, terminal.spec.task.is_some(), None);
            if !found.is_empty() {
                *terminal.live_model.lock().unwrap() = claude_info::model_label(&found);
            }
        }
    }

    // --- The conductors' tools, over HTTP ------------------------------------

    pub fn route(self: &Arc<Self>, method: &str, parts: &[String], body: Value) -> (u16, Value) {
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        let text = |key: &str| body[key].as_str().map(str::to_owned);
        let answer: Answer = match (method, parts.as_slice()) {
            ("GET", ["api", "state"]) => Ok(self.state()),
            ("GET", ["api", "agent", id]) => self.agent(id).map(|agent| {
                let mut view = agent.view();
                view["events"] = agent.events_json();
                view
            }),
            ("GET", ["api", "agent", id, "status"]) => self.agent_status(id),
            ("GET", ["api", "agent", id, "diff"]) => self.agent_diff(id).map(|diff| json!({"diff": diff})),
            ("GET", ["api", "task", id, "diff"]) => self.task_diff(id).map(|diff| json!({"diff": diff})),
            ("POST", ["api", "task", id, "close"]) => self.close_task(id),
            ("POST", ["api", "task", id, "remove"]) => self.remove_task(id),
            ("POST", ["api", "task", id, "merge"]) => self.merge_task_for_chief(id),
            ("POST", ["api", "push"]) => self.push_branch(text("project").as_deref(), text("branch").as_deref()),
            ("POST", ["api", "model", "start"]) => Ok(self.model_view(Some(self.start_model()))),
            ("GET", ["api", "model"]) => Ok(self.model_view(None)),
            ("POST", ["api", "tasks"]) => self.start_task(&text("task").unwrap_or_default(), text("project").as_deref(), Vec::new(), None),
            ("POST", ["api", "agents"]) => self
                .spawn(&text("task").unwrap_or_default(), text("project").as_deref(), text("parent").as_deref(), text("title").as_deref())
                .map(|agent| agent.view()),
            ("POST", ["api", "agent", id, "stop"]) => self.agent(id).map(|agent| {
                agent.stop();
                json!({"ok": true})
            }),
            ("POST", ["api", "agent", id, "discard"]) => self.discard(id).map(|_| json!({"ok": true})),
            ("POST", ["api", "missions"]) => self.asked_by(self.start_mission(&text("mission").unwrap_or_default(), text("project").as_deref(), text("from_branch").as_deref()), text("asked_by").as_deref()),
            ("POST", ["api", "subagents"]) if body["parent"].is_string() => self.start_subagent_of_on(text("model").as_deref(), body["parent"].as_str().unwrap_or(""), &text("task").unwrap_or_default()),
            ("POST", ["api", "subagents"]) => self.asked_by(self.start_subagent_on(text("model").as_deref(), &text("task").unwrap_or_default(), text("project").as_deref(), text("from_branch").as_deref()), text("asked_by").as_deref()),
            ("POST", ["api", "branches"]) => self.project_branches(text("project").as_deref()),
            ("POST", ["api", "mission", id, "report"]) => self.report_to_chief(id, &text("message").unwrap_or_default()),
            ("POST", ["api", "mission", id, "run", kind]) => self.run_confined(id, kind, &text("code").unwrap_or_default()),
            ("POST", ["api", "mission", id, "message"]) => self.tell_mission(id, &text("message").unwrap_or_default()),
            ("GET", ["api", "mission", id, "screen"]) => self.mission_screen(id),
            ("GET", ["api", "terminal", id, "screen"]) => self.terminal_screen(id),
            ("POST", ["api", "requests"]) => self.ask_chief(&text("task").unwrap_or_default(), &text("command").unwrap_or_default(), &text("why").unwrap_or_default()),
            ("GET", ["api", "requests"]) => Ok(json!(self.waiting_requests())),
            ("GET", ["api", "request", id]) => self.request_status(id),
            ("POST", ["api", "request", id]) => self.answer_request(id, body["approve"] == true, &text("reason").unwrap_or_default()),
            ("POST", ["api", "blender", "show"]) => self.show_blender().map(|window| json!({"ok": true, "window": window})),
            ("POST", ["api", "blender", "models"]) => {
                let project = if body["all"] == true { None } else { Some(self.project_for(&body)) };
                self.models(project.as_deref())
            }
            ("POST", ["api", "blender", "save"]) => self.save_looked_model(&text("name").unwrap_or_default(), text("title").as_deref(), Some(&self.project_for(&body))),
            ("POST", ["api", "blender", "looked"]) => {
                self.blender_was_looked_at(body["changes"].as_u64().unwrap_or(0));
                Ok(json!({"looked": body["changes"]}))
            }
            ("POST", ["api", "blender", "open"]) => self.open_model(&self.project_for(&body), &text("name").unwrap_or_default()),
            ("POST", ["api", "project", name, "category"]) => self.set_project_category(name, &text("category").unwrap_or_default()),
            ("POST", ["api", "show"]) => {
                self.show.store(true, Ordering::SeqCst);
                self.wake();
                Ok(json!({"ok": true}))
            }
            _ => return (404, json!({"error": "not found"})),
        };
        match answer {
            Ok(value) => (200, value),
            Err(Problem::NotFound) => (404, json!({"error": "no such agent"})),
            Err(Problem::NeedsGit(text)) => (400, json!({"error": text, "needs_git": true})),
            Err(Problem::Bad(text)) => (400, json!({"error": text})),
        }
    }
}

/// Runs an approved command in a mission's copy: its exit code and the end of its output.
fn run_request(place: &Path, ident: &str, command: &str, folder: &Path) -> (i32, String) {
    let _ = fs::create_dir_all(place);
    let path = place.join(format!("{ident}.log"));
    let Some(bash) = git_bash() else { return (-1, "Git Bash is missing".to_owned()) };
    let files = fs::File::create(&path).and_then(|out| Ok((out.try_clone()?, out)));
    let Ok((out, err)) = files else { return (-1, "no room for its output".to_owned()) };
    let started = quiet(bash).args(["-c", command]).current_dir(folder)
        .stdin(std::process::Stdio::null()).stdout(out).stderr(err).spawn();
    let mut child = match started {
        Ok(child) => child,
        Err(error) => return (-1, error.to_string()),
    };
    let begun = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) if begun.elapsed().as_secs() >= REQUEST_LIMIT => {
                let _ = child.kill();
                let _ = child.wait();
                let text = fs::read_to_string(&path).unwrap_or_default();
                return (-1, format!("{}\n[stopped after {REQUEST_LIMIT} s]", tail(&text, 8000)));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(error) => return (-1, error.to_string()),
        }
    };
    let bytes = fs::read(&path).unwrap_or_default();
    let _ = fs::remove_file(&path);
    (status, tail(&String::from_utf8_lossy(&bytes), 8000).to_owned())
}

fn save_agent(paths: &Paths, agent: &Agent) {
    let mut view = agent.view();
    view["events"] = agent.events_json();
    let path = paths.data.join("agents").join(format!("{}.json", agent.setup.ident));
    if let Some(folder) = path.parent() {
        let _ = fs::create_dir_all(folder);
    }
    let _ = fs::write(path, view.to_string());
}

/// A task's id, as new_ident makes them ("1120-153637-ff39"): nothing else is swept.
fn looks_like_a_task(ident: &str) -> bool {
    let parts: Vec<&str> = ident.split('-').collect();
    parts.len() == 3 && parts[0].len() == 4 && parts[1].len() == 6 && !parts[2].is_empty()
        && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// How many of the super agents' requests are kept from one opening to the next.
pub const KEPT_REQUESTS: usize = 200;

/// The requests of the last openings. Their agents stopped with the app: one
/// still waiting, or still running, is left without an answer, and none goes
/// back to an agent that asks the same again.
fn load_requests(paths: &Paths) -> Vec<Value> {
    let read = kept_list(&paths.data.join("requests.json"));
    let mut kept: Vec<Value> = read.into_iter().filter(|r| r["id"].is_string() && r["command"].is_string()).collect();
    kept.drain(..kept.len().saturating_sub(KEPT_REQUESTS));
    for request in &mut kept {
        let reason = match request["status"].as_str() {
            Some("waiting") => Some("l'Ai-telier a été fermé avant la réponse"),
            Some("running") => Some("l'Ai-telier a été fermé pendant qu'elle tournait"),
            _ => None,
        };
        if let Some(reason) = reason {
            request["status"] = json!("lapsed");
            request["reason"] = json!(reason);
        }
        request["delivered"] = json!(true);
        request["told"] = json!(true);
    }
    kept
}

fn load_free_sessions(paths: &Paths) -> Vec<Value> {
    kept_list(&paths.data.join("free_sessions.json"))
        .into_iter()
        .filter(|entry| entry["id"].is_string())
        .collect()
}

/// A new conversation's id for Claude Code, in the form it takes (a version 4 UUID).
fn conversation_id() -> String {
    let hex: String = (0..4).map(|_| crate::system::random_id()).collect();
    format!("{}-{}-4{}-{}{}-{}", &hex[0..8], &hex[8..12], &hex[13..16],
            ["8", "9", "a", "b"][usize::from_str_radix(&hex[16..17], 16).unwrap_or(0) % 4], &hex[17..20], &hex[20..32])
}

/// Whether Claude Code keeps this conversation, under any of its project folders.
fn claude_conversation_exists(home: &Path, conversation: &str) -> bool {
    !conversation.is_empty() && fs::read_dir(home.join("projects")).into_iter().flatten().flatten()
        .any(|folder| folder.path().join(format!("{conversation}.jsonl")).is_file())
}

fn load_tasks(paths: &Paths) -> Vec<Value> {
    kept_list(&paths.data.join("tasks.json"))
        .into_iter()
        .filter(|task| task["folder"].as_str().is_some_and(|folder| Path::new(folder).is_dir()))
        .collect()
}

/// A name written by the player, on one line and not too long.
fn given_name(name: &str) -> Answer<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return bad("un nom vide ne dit rien : écris-en un");
    }
    Ok(name.chars().take(TITLE_LIMIT).collect())
}

/// Removes a copy of the project. The session just closed may still hold its
/// folder for a moment.
fn remove_copy(repo: &Path, folder: &Path) {
    let shown = folder.to_string_lossy();
    for _ in 0..10 {
        if git(&["worktree", "remove", "--force", &shown], repo).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    let _ = fs::remove_dir_all(folder);
    let _ = git(&["worktree", "prune"], repo);
}

/// The categories every player has.
pub const CATEGORIES: [&str; 4] = ["Jeux", "Outils", "Sites", "Autres"];

/// A project's category: the one chosen, else « Jeux » for a Roblox game.
pub fn category_of(settings: &Value) -> String {
    if let Some(category) = settings["category"].as_str().filter(|c| !c.is_empty()) {
        return category.to_owned();
    }
    let path = Path::new(settings["path"].as_str().unwrap_or(""));
    let roblox = !command_of(settings.get("serve")).is_empty() || path.join("default.project.json").is_file();
    if roblox { "Jeux" } else { "Autres" }.to_owned()
}

/// A model's folder and file name: lowercase letters, digits and _, without accents.
pub fn model_slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        let plain = match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' | 'ì' => 'i',
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            'ÿ' => 'y',
            other => other,
        };
        if plain.is_ascii_alphanumeric() {
            slug.push(plain);
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let slug = slug.trim_end_matches('_');
    head(slug, 48).trim_end_matches('_').to_owned()
}

/// The models in a project's models folder, each as its meta.json says, with its files.
fn models_in(project: &str, folder: &Path) -> Vec<Value> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    entries.flatten().filter(|e| e.path().is_dir()).filter_map(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        let place = entry.path();
        let blend = place.join(format!("{name}.blend"));
        if !blend.is_file() {
            return None;
        }
        let meta: Value = fs::read_to_string(place.join("meta.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        let modified = fs::metadata(&blend).and_then(|m| m.modified()).ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        let file = |path: PathBuf| if path.is_file() { json!(path.to_string_lossy()) } else { Value::Null };
        Some(json!({
            "name": name,
            "title": meta["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(&name),
            "project": project,
            "folder": place.to_string_lossy(),
            "blend": blend.to_string_lossy(),
            "fbx": file(place.join(format!("{name}.fbx"))),
            "preview": file(place.join("preview.png")),
            "updated": meta["updated"].as_f64().unwrap_or(modified),
            "created": meta["created"].as_f64().unwrap_or(modified),
            "triangles": meta["triangles"],
            "materials": meta["materials"],
        }))
    }).collect()
}

fn valid_name(name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut chars = name.chars();
    chars.next().is_some_and(word) && name.chars().count() <= 40 && chars.all(|c| word(c) || " .'-".contains(c))
}

/// The extension of each image, or why one is refused.
pub fn check_images(images: &[Vec<u8>]) -> Answer<Vec<&'static str>> {
    if images.len() > IMAGE_COUNT {
        return bad(format!("at most {IMAGE_COUNT} images"));
    }
    images.iter().map(|raw| {
        if raw.len() > IMAGE_LIMIT {
            return bad("une image fait plus de 10 Mo");
        }
        image_kind(raw).map(Ok).unwrap_or_else(|| bad("seulement des images PNG, JPEG, GIF et WebP"))
    }).collect()
}

pub fn image_kind(raw: &[u8]) -> Option<&'static str> {
    if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if raw.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if raw.starts_with(b"GIF8") {
        Some("gif")
    } else if raw.len() >= 12 && &raw[..4] == b"RIFF" && &raw[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// The graphics card's memory and load, or None without nvidia-smi.
fn read_gpu() -> Option<Value> {
    let done = quiet("nvidia-smi")
        .args(["--query-gpu=name,memory.used,memory.total,utilization.gpu", "--format=csv,noheader,nounits"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&done.stdout);
    let parts: Vec<&str> = text.lines().next()?.split(',').map(str::trim).collect();
    let [name, used, total, load] = parts.as_slice() else { return None };
    Some(json!({"name": name, "used": used.parse::<u64>().ok()?, "total": total.parse::<u64>().ok()?, "load": load.parse::<u64>().ok()?}))
}

/// The same labels the window offers, for anything that wants them.
pub fn choices() -> BTreeMap<&'static str, Vec<(&'static str, &'static str)>> {
    BTreeMap::from([("claude_model", CLAUDE_MODELS.to_vec()), ("claude_effort", CLAUDE_EFFORTS.to_vec())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_names() {
        assert!(valid_name("LaMenace"));
        assert!(valid_name("Mon jeu-2 d'été"));
        assert!(!valid_name(""));
        assert!(!valid_name(" x"));
        assert!(!valid_name("a/b"));
        assert!(!valid_name(&"x".repeat(41)));
    }

    #[test]
    fn images_are_checked() {
        assert_eq!(image_kind(b"\x89PNG\r\n\x1a\nrest"), Some("png"));
        assert_eq!(image_kind(b"\xff\xd8\xffrest"), Some("jpg"));
        assert_eq!(image_kind(b"GIF89a"), Some("gif"));
        assert_eq!(image_kind(b"RIFF1234WEBPrest"), Some("webp"));
        assert_eq!(image_kind(b"not an image"), None);
        assert!(check_images(&[b"nope".to_vec()]).is_err());
        assert!(check_images(&vec![b"GIF8".to_vec(); 11]).is_err(), "too many");
        let mut big = b"GIF8".to_vec();
        big.resize(IMAGE_LIMIT + 1, 0);
        assert!(check_images(&[big]).is_err(), "too big");
    }

    #[test]
    fn the_conductor_is_told_how_to_work() {
        assert!(DELEGATE.contains("single file: never two at once"));
        assert!(DELEGATE.contains("1 or 2 files to change"));
        assert!(DELEGATE.contains("paste into its instructions"));
        assert!(DELEGATE.contains("never wait for a commit"));
        assert!(DELEGATE.contains("never start it"));
    }

    #[test]
    fn the_notes_name_the_traps_seen_in_the_tests() {
        assert!(LUAU_NOTES.contains("start at index 1"));
        assert!(LUAU_NOTES.contains("require(ReplicatedStorage.Shared.Name)"));
        assert!(AGENT_NOTES.contains("HELP:"));
    }
}
