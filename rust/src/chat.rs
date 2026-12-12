//! The aesthetic mode's chat: a Claude Code session shown as a conversation.
//!
//! Claude Code writes every conversation to a file, one JSON object a line
//! (`<home>/projects/<folder>/<id>.jsonl`). That file is read, not the
//! terminal's screen, which is drawn for a person and changes with each version.
//! Only the menus Claude asks the player through (a numbered list, one option
//! under the cursor) are read off the screen, to answer them with buttons.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// One thing in the conversation, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// What the player wrote.
    Asked(String),
    /// What Claude answered.
    Said(String),
    /// Tools in a row, of one family: shown as one line, unfolded on demand.
    Tools(Tools),
    /// A short note: the player stopped Claude, for one.
    Note(String),
}

/// A part of what the player wrote: their own words, or a text they pasted,
/// which the desktop app wraps in `<pasted_content …>` tags.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Typed(String),
    Pasted(String),
}

/// What the player wrote, the pasted texts apart and without their tags.
/// A tag left open runs to the end.
pub fn pieces(text: &str) -> Vec<Piece> {
    let mut found = Vec::new();
    let mut push = |piece: Piece| {
        let (Piece::Typed(t) | Piece::Pasted(t)) = &piece;
        if !t.trim().is_empty() {
            found.push(match piece {
                Piece::Typed(t) => Piece::Typed(t.trim().to_owned()),
                Piece::Pasted(t) => Piece::Pasted(t.trim_matches(['\n', '\r']).to_owned()),
            });
        }
    };
    let mut rest = text;
    while let Some(start) = rest.find("<pasted_content") {
        let Some(open_end) = rest[start..].find('>') else { break };
        push(Piece::Typed(rest[..start].to_owned()));
        let inside = &rest[start + open_end + 1..];
        match inside.find("</pasted_content") {
            Some(close) => {
                push(Piece::Pasted(inside[..close].to_owned()));
                let after = &inside[close..];
                rest = after.find('>').map_or("", |end| &after[end + 1..]);
            }
            None => {
                push(Piece::Pasted(inside.to_owned()));
                rest = "";
            }
        }
    }
    push(Piece::Typed(rest.to_owned()));
    found
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tools {
    pub family: Family,
    pub calls: Vec<Call>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    /// What it was asked, in a line or a few.
    pub detail: String,
    /// What it answered, cut short. Empty until it answers.
    pub result: String,
    pub failed: bool,
    /// Lines added and removed, for an edit.
    pub added: usize,
    pub removed: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Family {
    Read,
    Search,
    Edit,
    Run,
    Web,
    Plan,
    Agent,
    Atelier,
    Other,
}

impl Family {
    pub fn of(tool: &str) -> Family {
        match tool {
            "Read" | "NotebookRead" => Family::Read,
            "Grep" | "Glob" | "LS" | "ToolSearch" => Family::Search,
            "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => Family::Edit,
            "Bash" | "PowerShell" | "BashOutput" | "KillShell" | "Monitor" => Family::Run,
            "WebFetch" | "WebSearch" => Family::Web,
            "TodoWrite" | "TaskCreate" | "TaskUpdate" | "ExitPlanMode" | "EnterPlanMode" => Family::Plan,
            "Task" | "Agent" => Family::Agent,
            name if name.starts_with("mcp__atelier__") => Family::Atelier,
            _ => Family::Other,
        }
    }

    /// Several in a row read as one line.
    pub fn grouped(self) -> bool {
        matches!(self, Family::Read | Family::Search)
    }
}

impl Tools {
    /// The line that stands for them, in French.
    pub fn summary(&self) -> String {
        let count = self.calls.len();
        let first = &self.calls[0];
        let plural = |one: &str, many: &str| if count > 1 { format!("{many} ({count})") } else { one.to_owned() };
        match self.family {
            Family::Read if count > 1 => format!("A lu {count} fichiers"),
            Family::Read => format!("A lu {}", file_name(&first.detail)),
            Family::Search => plural("A cherché dans le projet", "A cherché dans le projet"),
            Family::Edit => {
                let names: Vec<String> = self.calls.iter().map(|c| file_name(&c.detail)).collect();
                let mut unique = names.clone();
                unique.dedup();
                format!("A modifié {}", unique.join(", "))
            }
            Family::Run => format!("A lancé : {}", first_line(&first.detail, 70)),
            Family::Web => plural("A cherché sur le web", "A cherché sur le web"),
            Family::Plan => "A mis à jour sa liste de tâches".to_owned(),
            Family::Agent => format!("A lancé un sous-agent : {}", first_line(&first.detail, 60)),
            Family::Atelier => format!("Ai-telier : {}", first.name.trim_start_matches("mcp__atelier__").replace('_', " ")),
            Family::Other => format!("Outil : {}", short_tool_name(&first.name)),
        }
    }

    pub fn added(&self) -> usize {
        self.calls.iter().map(|c| c.added).sum()
    }

    pub fn removed(&self) -> usize {
        self.calls.iter().map(|c| c.removed).sum()
    }

    pub fn failed(&self) -> bool {
        self.calls.iter().any(|c| c.failed)
    }

    /// Still waiting for an answer: it is running.
    pub fn running(&self) -> bool {
        self.calls.iter().any(|c| c.result.is_empty() && !c.failed)
    }
}

fn short_tool_name(name: &str) -> String {
    // mcp__server__tool: the tool, and its server.
    let parts: Vec<&str> = name.split("__").collect();
    match parts.as_slice() {
        ["mcp", server, tool] => format!("{} ({server})", tool.replace('_', " ")),
        _ => name.to_owned(),
    }
}

fn file_name(path: &str) -> String {
    let line = path.lines().next().unwrap_or("");
    line.rsplit(['/', '\\']).next().unwrap_or(line).to_owned()
}

fn first_line(text: &str, limit: usize) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    if line.chars().count() > limit {
        format!("{}…", line.chars().take(limit).collect::<String>())
    } else {
        line.to_owned()
    }
}

/// At most `lines` lines and `chars` characters of a tool's answer.
fn cut(text: &str, lines: usize, chars: usize) -> String {
    let mut out: String = text.lines().take(lines).collect::<Vec<_>>().join("\n");
    if out.chars().count() > chars {
        out = out.chars().take(chars).collect::<String>() + "…";
    } else if text.lines().count() > lines {
        out.push_str("\n…");
    }
    out
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// What a tool was asked, for a person.
fn detail_of(name: &str, input: &Value) -> String {
    let field = |key: &str| input[key].as_str().unwrap_or("").to_owned();
    match Family::of(name) {
        Family::Read | Family::Edit => {
            let path = field("file_path");
            if path.is_empty() { field("notebook_path") } else { path }
        }
        Family::Search => [field("pattern"), field("query"), field("path")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  "),
        Family::Run => {
            let command = field("command");
            if command.is_empty() { field("description") } else { command }
        }
        Family::Web => [field("query"), field("url")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "),
        Family::Agent => {
            let description = field("description");
            if description.is_empty() { first_line(&field("prompt"), 80) } else { description }
        }
        _ => {
            let text = input.to_string();
            if text == "{}" { String::new() } else { cut(&text, 6, 400) }
        }
    }
}

/// Lines added and removed by an edit, from what it was asked.
fn lines_changed(name: &str, input: &Value) -> (usize, usize) {
    let count = |key: &str, from: &Value| from[key].as_str().map(|s| if s.is_empty() { 0 } else { s.lines().count() }).unwrap_or(0);
    match name {
        "Edit" => (count("new_string", input), count("old_string", input)),
        "MultiEdit" => input["edits"].as_array().map(|edits| edits.iter().fold((0, 0), |(a, r), e| (a + count("new_string", e), r + count("old_string", e)))).unwrap_or((0, 0)),
        "Write" => (count("content", input), 0),
        "NotebookEdit" => (count("new_source", input), 0),
        _ => (0, 0),
    }
}

/// Builds the conversation, a line at a time.
#[derive(Default)]
pub struct Conversation {
    pub items: Vec<Item>,
    /// A line cut in two by a read made while it was being written.
    rest: String,
}

impl Conversation {
    pub fn feed(&mut self, text: &str) {
        self.rest.push_str(text);
        let Some(end) = self.rest.rfind('\n') else { return };
        let complete: String = self.rest.drain(..=end).collect();
        for line in complete.lines() {
            if let Ok(value) = serde_json::from_str::<Value>(line) {
                self.line(&value);
            }
        }
    }

    fn line(&mut self, line: &Value) {
        if line["isSidechain"] == true || line["isMeta"] == true || line["isCompactSummary"] == true {
            return;
        }
        let content = &line["message"]["content"];
        match line["type"].as_str() {
            Some("user") => match content {
                Value::String(text) => self.asked(text),
                Value::Array(blocks) => {
                    for block in blocks {
                        match block["type"].as_str() {
                            Some("text") => self.asked(block["text"].as_str().unwrap_or("")),
                            Some("tool_result") => self.answered(block),
                            _ => {}
                        }
                    }
                }
                _ => {}
            },
            Some("assistant") => {
                for block in content.as_array().into_iter().flatten() {
                    match block["type"].as_str() {
                        Some("text") => {
                            let text = block["text"].as_str().unwrap_or("").trim();
                            if !text.is_empty() {
                                self.items.push(Item::Said(text.to_owned()));
                            }
                        }
                        Some("tool_use") => self.called(block),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn asked(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if text.starts_with("[Request interrupted") {
            self.items.push(Item::Note("Interrompu".to_owned()));
            return;
        }
        // Claude Code's own: commands typed, their output, reminders, hooks.
        if text.starts_with('<') {
            return;
        }
        self.items.push(Item::Asked(text.to_owned()));
    }

    fn called(&mut self, block: &Value) {
        let name = block["name"].as_str().unwrap_or("").to_owned();
        let input = &block["input"];
        let (added, removed) = lines_changed(&name, input);
        let call = Call { id: block["id"].as_str().unwrap_or("").to_owned(), detail: detail_of(&name, input), name: name.clone(),
                          result: String::new(), failed: false, added, removed };
        let family = Family::of(&name);
        if let Some(Item::Tools(last)) = self.items.last_mut()
            && last.family == family && (family.grouped() || (family == Family::Edit && last.calls.iter().all(|c| c.detail == call.detail)))
        {
            last.calls.push(call);
            return;
        }
        self.items.push(Item::Tools(Tools { family, calls: vec![call] }));
    }

    fn answered(&mut self, block: &Value) {
        let id = block["tool_use_id"].as_str().unwrap_or("");
        let text = text_of(&block["content"]);
        let failed = block["is_error"] == true;
        for item in self.items.iter_mut().rev() {
            if let Item::Tools(tools) = item
                && let Some(call) = tools.calls.iter_mut().find(|c| c.id == id)
            {
                call.result = if text.trim().is_empty() { "(rien)".to_owned() } else { cut(&text, 20, 1500) };
                call.failed = failed;
                return;
            }
        }
    }
}

/// Claude Code's folder name for a working folder: each sign that is not a
/// letter or a digit becomes a dash (`C:\Dev` is `C--Dev`).
pub fn folder_slug(folder: &Path) -> String {
    folder.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// The file of a session's conversation: by its id when it is known, otherwise
/// the newest one of its folder (a task has a folder of its own).
pub fn transcript(home: &Path, folder: &Path, conversation: Option<&str>) -> Option<PathBuf> {
    let projects = home.join("projects");
    if let Some(id) = conversation.filter(|id| !id.is_empty()) {
        let direct = projects.join(folder_slug(folder)).join(format!("{id}.jsonl"));
        if direct.is_file() {
            return Some(direct);
        }
        return fs::read_dir(&projects).ok()?.flatten().map(|f| f.path().join(format!("{id}.jsonl"))).find(|p| p.is_file());
    }
    fs::read_dir(projects.join(folder_slug(folder))).ok()?.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max()
        .map(|(_, path)| path)
}

/// A conversation kept up to date from its file: only what was added is read.
#[derive(Default)]
pub struct Follower {
    pub path: Option<PathBuf>,
    read: u64,
    pub conversation: Conversation,
}

impl Follower {
    /// Reads what is new. A different file (a new conversation) starts over.
    pub fn follow(&mut self, path: Option<PathBuf>) -> bool {
        if path != self.path {
            *self = Follower { path, ..Follower::default() };
        }
        let Some(path) = &self.path else { return false };
        let Ok(mut file) = fs::File::open(path) else { return false };
        let length = file.metadata().map(|m| m.len()).unwrap_or(0);
        if length < self.read {
            let path = self.path.take();
            *self = Follower::default();
            return self.follow(path);
        }
        if length == self.read || file.seek(SeekFrom::Start(self.read)).is_err() {
            return false;
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return false;
        }
        self.read += bytes.len() as u64;
        self.conversation.feed(&String::from_utf8_lossy(&bytes));
        true
    }
}

/// A menu Claude Code shows the player: a question and numbered choices.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub question: String,
    /// What it is about: the lines over the question, in its box (a command, a file).
    pub about: Vec<String>,
    pub options: Vec<String>,
}

/// The menu at the bottom of a session's screen, if one waits for an answer:
/// numbered lines from 1, one of them under the cursor (❯).
pub fn menu(screen: &str) -> Option<Menu> {
    let raw: Vec<&str> = screen.lines().collect();
    let lines: Vec<String> = screen.lines().map(|l| l.trim_matches(|c: char| c.is_whitespace() || "│┃║|╭╮╰╯─━".contains(c)).to_owned()).collect();
    let option = |line: &str| -> Option<(usize, String, bool)> {
        let chosen = line.starts_with('❯') || line.starts_with('>');
        let rest = line.trim_start_matches(['❯', '>']).trim_start();
        let dot = rest.find(". ")?;
        let number: usize = rest[..dot].parse().ok()?;
        Some((number, rest[dot + 2..].trim().to_owned(), chosen))
    };
    // From the bottom: options counted down to 1, each a few lines at most
    // above the next (the lines between explain an option).
    let mut last = lines.len();
    while let Some(bottom) = (0..last).rev().find(|&i| option(&lines[i]).is_some()) {
        let (number, text, chosen) = option(&lines[bottom]).expect("found above");
        let mut found = vec![(text, chosen)];
        let (mut at, mut wanted) = (bottom, number);
        while wanted > 1 {
            let above = (at.saturating_sub(4)..at).rev().find(|&i| option(&lines[i]).is_some_and(|(n, _, _)| n == wanted - 1));
            let Some(above) = above else { break };
            let (_, text, chosen) = option(&lines[above]).expect("found above");
            found.insert(0, (text, chosen));
            at = above;
            wanted -= 1;
        }
        if wanted == 1 && found.len() >= 2 && found.iter().any(|(_, chosen)| *chosen) {
            let asked_at = (0..at).rev().find(|&i| !lines[i].is_empty());
            let question = asked_at.map(|i| lines[i].clone()).unwrap_or_default();
            // Up the box it is drawn in, to its top edge; never far. Outside a box, nothing.
            let mut about = Vec::new();
            let mut boxed = false;
            for i in (0..asked_at.unwrap_or(0)).rev().take(8) {
                if raw[i].contains('╭') || raw[i].contains("───") {
                    boxed = true;
                    break;
                }
                if !lines[i].is_empty() {
                    about.insert(0, lines[i].clone());
                }
            }
            if !boxed {
                about.clear();
            }
            return Some(Menu { question, about, options: found.into_iter().map(|(text, _)| text).collect() });
        }
        last = bottom;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn feed(lines: &[Value]) -> Vec<Item> {
        let mut conversation = Conversation::default();
        for line in lines {
            conversation.feed(&format!("{line}\n"));
        }
        conversation.items
    }

    fn user(content: Value) -> Value {
        json!({"type": "user", "message": {"role": "user", "content": content}})
    }

    fn assistant(blocks: Value) -> Value {
        json!({"type": "assistant", "message": {"role": "assistant", "id": "m1", "content": blocks}})
    }

    fn tool(id: &str, name: &str, input: Value) -> Value {
        json!({"type": "tool_use", "id": id, "name": name, "input": input})
    }

    fn result(id: &str, text: &str, error: bool) -> Value {
        user(json!([{"type": "tool_result", "tool_use_id": id, "content": text, "is_error": error}]))
    }

    #[test]
    fn pasted_texts_are_set_apart_without_their_tags() {
        use Piece::*;
        assert_eq!(pieces("Bonjour"), [Typed("Bonjour".to_owned())]);
        assert_eq!(pieces("Regarde :\n<pasted_content id=\"98db\">\nline 1\nline 2\n</pasted_content id=\"98db\">\n et dis-moi"),
                   [Typed("Regarde :".to_owned()), Pasted("line 1\nline 2".to_owned()), Typed("et dis-moi".to_owned())]);
        assert_eq!(pieces("<pasted_content>a</pasted_content><pasted_content>  b</pasted_content>"),
                   [Pasted("a".to_owned()), Pasted("  b".to_owned())], "only the tags' own lines go, not the text's spaces");
        assert_eq!(pieces("x <pasted_content id=\"1\">never closed"), [Typed("x".to_owned()), Pasted("never closed".to_owned())]);
        assert_eq!(pieces("a < b and <pasted_content"), [Typed("a < b and <pasted_content".to_owned())], "a broken tag stays text");
        assert!(pieces("  \n ").is_empty());
    }

    #[test]
    fn the_conversation_keeps_what_people_say_and_folds_the_tools() {
        let items = feed(&[
            json!({"type": "session-owner"}),
            user(json!("<command-name>/usage</command-name>")),
            json!({"type": "user", "isMeta": true, "message": {"content": "Caveat: hidden"}}),
            user(json!("Ajoute un bouton pour tout vendre.")),
            assistant(json!([{"type": "thinking", "thinking": "hmm"}])),
            assistant(json!([{"type": "text", "text": "D'accord, je regarde.\n"}])),
            assistant(json!([tool("r1", "Read", json!({"file_path": "C:/p/src/Shop.luau"}))])),
            result("r1", "line 1\nline 2", false),
            assistant(json!([tool("r2", "Read", json!({"file_path": "C:/p/src/Sell.luau"})), tool("g1", "Grep", json!({"pattern": "sell"}))])),
            result("r2", "", false),
            assistant(json!([tool("e1", "Edit", json!({"file_path": "C:/p/src/SellAll.luau", "old_string": "a\nb\nc", "new_string": "a\nb\nc\nd\ne"}))])),
            assistant(json!([tool("e2", "Edit", json!({"file_path": "C:/p/src/SellAll.luau", "old_string": "x", "new_string": "y"}))])),
            result("e1", "ok", false),
            assistant(json!([tool("b1", "Bash", json!({"command": "./tools/test.sh\necho done", "description": "Run tests"}))])),
            result("b1", "FAILED 2", true),
            json!({"type": "assistant", "isSidechain": true, "message": {"content": [{"type": "text", "text": "a sub agent's own talk"}]}}),
            user(json!([{"type": "text", "text": "[Request interrupted by user]"}])),
            assistant(json!([tool("m1", "mcp__atelier__spawn_agent", json!({"task": "x"})), tool("o1", "mcp__claude-artifacts__guide", json!({}))])),
        ]);
        assert_eq!(items[0], Item::Asked("Ajoute un bouton pour tout vendre.".to_owned()), "Claude Code's own lines are left out");
        assert_eq!(items[1], Item::Said("D'accord, je regarde.".to_owned()));
        let Item::Tools(reads) = &items[2] else { panic!("{:?}", items[2]) };
        assert_eq!(reads.calls.len(), 2, "reads in a row: one line");
        assert_eq!(reads.summary(), "A lu 2 fichiers");
        assert_eq!(reads.calls[0].result, "line 1\nline 2");
        assert_eq!(reads.calls[1].result, "(rien)");
        let Item::Tools(search) = &items[3] else { panic!() };
        assert_eq!(search.summary(), "A cherché dans le projet");
        assert!(search.running(), "no answer yet");
        let Item::Tools(edits) = &items[4] else { panic!() };
        assert_eq!(edits.summary(), "A modifié SellAll.luau");
        assert_eq!((edits.added(), edits.removed()), (6, 4), "both edits of the same file");
        let Item::Tools(run) = &items[5] else { panic!() };
        assert_eq!(run.summary(), "A lancé : ./tools/test.sh");
        assert!(run.failed());
        assert_eq!(items[6], Item::Note("Interrompu".to_owned()), "a sub agent's talk is not shown");
        let Item::Tools(atelier) = &items[7] else { panic!() };
        assert_eq!(atelier.summary(), "Ai-telier : spawn agent");
        let Item::Tools(other) = &items[8] else { panic!() };
        assert_eq!(other.summary(), "Outil : guide (claude-artifacts)");
        assert_eq!(items.len(), 9, "{items:#?}");
    }

    #[test]
    fn one_read_names_its_file_and_odd_lines_change_nothing() {
        let items = feed(&[
            json!("not an object"),
            json!({"type": "assistant", "message": {"content": "a string, not blocks"}}),
            assistant(json!([tool("r1", "Read", json!({"file_path": "C:\\p\\README.md"}))])),
            assistant(json!([tool("w1", "Write", json!({"file_path": "C:/p/new.txt", "content": "1\n2\n3"}))])),
            assistant(json!([tool("w2", "Write", json!({"file_path": "C:/p/other.txt", "content": ""}))])),
            assistant(json!([{"type": "text", "text": "   "}])),
            user(json!([{"type": "text", "text": "<system-reminder>x</system-reminder>"}, {"type": "text", "text": "Et ça ?"}])),
        ]);
        let Item::Tools(read) = &items[0] else { panic!() };
        assert_eq!(read.summary(), "A lu README.md");
        let Item::Tools(write) = &items[1] else { panic!() };
        assert_eq!((write.summary().as_str(), write.added()), ("A modifié new.txt", 3));
        let Item::Tools(other) = &items[2] else { panic!() };
        assert_eq!(other.summary(), "A modifié other.txt", "another file: its own line");
        assert_eq!(items[3], Item::Asked("Et ça ?".to_owned()));
        assert_eq!(items.len(), 4);
    }

    #[test]
    fn a_line_cut_in_two_is_read_once_whole() {
        let mut conversation = Conversation::default();
        let line = user(json!("Bonjour")).to_string();
        let (a, b) = line.split_at(10);
        conversation.feed(a);
        assert!(conversation.items.is_empty());
        conversation.feed(&format!("{b}\n"));
        assert_eq!(conversation.items, [Item::Asked("Bonjour".to_owned())]);
    }

    #[test]
    fn the_file_is_followed_and_only_what_is_new_is_read() {
        let top = std::env::temp_dir().join(format!("atelier-chat-{}", crate::system::random_id()));
        let home = top.join("home");
        let folder = PathBuf::from(r"C:\Users\Someone\.atelier\tasks\t1");
        let place = home.join("projects").join(folder_slug(&folder));
        assert_eq!(folder_slug(&folder), "C--Users-Someone--atelier-tasks-t1");
        fs::create_dir_all(&place).unwrap();
        assert_eq!(transcript(&home, &folder, None), None);

        let old = place.join("old.jsonl");
        fs::write(&old, format!("{}\n", user(json!("ancien")))).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let new = place.join("new.jsonl");
        fs::write(&new, format!("{}\n", user(json!("un")))).unwrap();
        assert_eq!(transcript(&home, &folder, None), Some(new.clone()), "the newest");
        assert_eq!(transcript(&home, &folder, Some("old")), Some(old.clone()), "by its id");
        let elsewhere = home.join("projects").join("C--Dev");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("abc.jsonl"), "").unwrap();
        assert_eq!(transcript(&home, &folder, Some("abc")), Some(elsewhere.join("abc.jsonl")), "an id is found in any folder");
        assert_eq!(transcript(&home, &folder, Some("none")), None);

        let mut follower = Follower::default();
        assert!(follower.follow(Some(new.clone())));
        assert!(!follower.follow(Some(new.clone())), "nothing new");
        let mut file = fs::OpenOptions::new().append(true).open(&new).unwrap();
        std::io::Write::write_all(&mut file, format!("{}\n", user(json!("deux"))).as_bytes()).unwrap();
        assert!(follower.follow(Some(new.clone())));
        assert_eq!(follower.conversation.items, [Item::Asked("un".to_owned()), Item::Asked("deux".to_owned())]);
        assert!(follower.follow(Some(old.clone())), "another conversation: from the start");
        assert_eq!(follower.conversation.items, [Item::Asked("ancien".to_owned())]);
        fs::write(&old, "").unwrap();
        follower.follow(Some(old.clone()));
        assert!(follower.conversation.items.is_empty(), "a file written over: read again");
        let _ = fs::remove_dir_all(&top);
    }

    #[test]
    fn a_menu_on_the_screen_becomes_choices() {
        let permission = "\
 ╭──────────────────────────────────────────────╮
 │ Bash command                                 │
 │                                              │
 │   ./tools/test.sh                            │
 │   Run the tests                              │
 │                                              │
 │ Do you want to proceed?                      │
 │ ❯ 1. Yes                                     │
 │   2. Yes, and don't ask again for ./tools/test.sh commands in C:\\Dev │
 │   3. No, and tell Claude what to do differently (esc) │
 ╰──────────────────────────────────────────────╯";
        assert_eq!(menu(permission), Some(Menu {
            question: "Do you want to proceed?".to_owned(),
            about: vec!["Bash command".to_owned(), "./tools/test.sh".to_owned(), "Run the tests".to_owned()],
            options: vec!["Yes".to_owned(), "Yes, and don't ask again for ./tools/test.sh commands in C:\\Dev".to_owned(), "No, and tell Claude what to do differently (esc)".to_owned()],
        }));

        let question = "Quelle couleur pour le bouton ?\n\n  1. Rouge\n     Le plus visible\n❯ 2. Vert\n     Calme\n  3. Autre chose\n\nEnter to select · Esc to cancel";
        let found = menu(question).unwrap();
        assert_eq!(found.question, "Quelle couleur pour le bouton ?");
        assert_eq!(found.options, ["Rouge", "Vert", "Autre chose"], "lines under an option are its explanation");
        assert!(found.about.is_empty(), "no box: nothing more: {:?}", found.about);

        let answer = "Voici le plan :\n1. Lire le code\n2. Écrire le bouton\n3. Tester\n\n────────\n❯ \n────────";
        assert_eq!(menu(answer), None, "a numbered list in Claude's answer is no menu: no option under the cursor");
        assert_eq!(menu("❯ 2. Vert\n  3. Bleu"), None, "not from 1");
        assert_eq!(menu(""), None);
        assert_eq!(menu("❯ 1. Seul"), None, "one option is no choice");
    }
}

/// By hand, on a real conversation: `ATELIER_TRANSCRIPT=<file> cargo test --lib chat_real -- --ignored --nocapture`.
#[cfg(test)]
#[test]
#[ignore]
fn chat_real_conversation_reads_whole() {
    let path = std::env::var("ATELIER_TRANSCRIPT").expect("ATELIER_TRANSCRIPT");
    let mut follower = Follower::default();
    let started = std::time::Instant::now();
    follower.follow(Some(PathBuf::from(path)));
    let items = &follower.conversation.items;
    let count = |f: &dyn Fn(&Item) -> bool| items.iter().filter(|i| f(i)).count();
    println!("{} items in {:?}: asked {}, said {}, tools {}, notes {}", items.len(), started.elapsed(),
             count(&|i| matches!(i, Item::Asked(_))), count(&|i| matches!(i, Item::Said(_))),
             count(&|i| matches!(i, Item::Tools(_))), count(&|i| matches!(i, Item::Note(_))));
    for item in items.iter().take(12) {
        match item {
            Item::Asked(t) => println!("ASKED {}", first_line(t, 80)),
            Item::Said(t) => println!("SAID  {}", first_line(t, 80)),
            Item::Tools(t) => println!("TOOLS {} ({} calls, running {})", t.summary(), t.calls.len(), t.running()),
            Item::Note(t) => println!("NOTE  {t}"),
        }
    }
    assert!(!items.is_empty());
}
