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

use crate::steps::Steps;

/// A picture of the conversation, as it was sent; drawn by the window.
#[derive(Clone)]
pub struct Picture {
    /// Tells pictures apart without comparing them whole.
    pub key: u64,
    pub size: [u32; 2],
    bytes: std::sync::Arc<Vec<u8>>,
}

impl Picture {
    /// None when it is not a picture that can be shown.
    pub fn new(bytes: Vec<u8>) -> Option<Picture> {
        use std::hash::{Hash, Hasher};
        let (width, height) = reader(&bytes)?.into_dimensions().ok()?;
        let mut hasher = std::hash::DefaultHasher::new();
        bytes.hash(&mut hasher);
        Some(Picture { key: hasher.finish(), size: [width, height], bytes: std::sync::Arc::new(bytes) })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Its pixels, four bytes each. Slow for a big one: away from the window.
    pub fn pixels(&self) -> Option<(u32, u32, Vec<u8>)> {
        let pixels = reader(&self.bytes)?.decode().ok()?.into_rgba8();
        Some((pixels.width(), pixels.height(), pixels.into_raw()))
    }
}

fn reader(bytes: &[u8]) -> Option<image::ImageReader<std::io::Cursor<&[u8]>>> {
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()
}

impl PartialEq for Picture {
    fn eq(&self, other: &Picture) -> bool {
        self.key == other.key
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.size[0], self.size[1])
    }
}

/// What the Ai-telier writes before a picture's path for Antigravity, which has to be told to look.
pub const LOOK: &str = "Regarde cette image : ";

/// The pictures an Antigravity message names that way, and the message without
/// them. Only those the Ai-telier put in the session's own folder.
fn named_pictures(text: &str) -> (String, Vec<PathBuf>) {
    let (mut kept, mut found, mut rest) = (String::new(), Vec::new(), text);
    while let Some(start) = rest.find(LOOK) {
        let after = &rest[start + LOOK.len()..];
        let (path, left) = match after.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => after.split_at(after.find(char::is_whitespace).unwrap_or(after.len())),
        };
        if path.replace('/', "\\").contains("\\.agents\\screens\\") {
            kept.push_str(&rest[..start]);
            found.push(PathBuf::from(path));
        } else {
            kept.push_str(&rest[..rest.len() - left.len()]);
        }
        rest = left;
    }
    kept.push_str(rest);
    (kept.trim().to_owned(), found)
}

/// A message without Claude Code's marks for its pictures ("[Image #2]").
fn without_marks(text: &str) -> String {
    let (mut kept, mut rest) = (String::new(), text);
    while let Some(start) = rest.find("[Image #") {
        let number = &rest[start + "[Image #".len()..];
        let digits = number.chars().take_while(char::is_ascii_digit).count();
        kept.push_str(&rest[..start]);
        if digits > 0 && number[digits..].starts_with(']') {
            rest = number[digits + 1..].trim_start_matches(' ');
        } else {
            kept.push_str("[Image #");
            rest = number;
        }
    }
    kept.push_str(rest);
    kept.trim().to_owned()
}

/// One thing in the conversation, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// What the player wrote.
    Asked(String),
    /// The pictures sent with it, before its words.
    Pictures(Vec<Picture>),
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
    /// The name of a mock-up.
    pub title: String,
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
    /// A page it made, to be looked at.
    Mockup,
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
            "mcp__atelier__show_steps" => Family::Plan,
            "mcp__atelier__show_mockup" => Family::Mockup,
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
            Family::Mockup => "A montré une maquette".to_owned(),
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

/// A mock-up's name: the one given, or its file's.
fn mockup_title(input: &Value) -> String {
    let named = |key: &str| input[key].as_str().unwrap_or("").trim().to_owned();
    let title = first_line(&named("title"), 60);
    if title.is_empty() { std::path::Path::new(&named("path")).file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default() } else { title }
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
        Family::Mockup => field("path"),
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

/// The tokens a conversation spent: read for the first time, written, and read
/// again from the cache, which costs far less.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tokens {
    pub read: u64,
    pub written: u64,
    pub again: u64,
}

impl Tokens {
    fn plus(self, other: Tokens) -> Tokens {
        Tokens { read: self.read + other.read, written: self.written + other.written, again: self.again + other.again }
    }
}

/// Builds the conversation, a line at a time.
#[derive(Default)]
pub struct Conversation {
    pub items: Vec<Item>,
    /// The model that answered last, by its own id.
    pub model: String,
    /// How far it is, when it keeps a list of its steps.
    pub steps: Option<Steps>,
    /// The last mock-up it showed: its file, then its name.
    pub mockup: Option<(String, String)>,
    /// What the answers before the last one spent, then the last one: Claude Code
    /// writes one answer over several lines, each with the tokens of the whole.
    spent: Tokens,
    last_answer: (String, Tokens),
    /// A line cut in two by a read made while it was being written.
    rest: String,
    /// Antigravity's tool calls still waiting for their answer, in order: its
    /// answers come one step each, in the order the calls were made.
    waiting: std::collections::VecDeque<String>,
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

    pub fn tokens(&self) -> Tokens {
        self.spent.plus(self.last_answer.1)
    }

    fn count(&mut self, answer: &str, model: &str, tokens: Tokens) {
        if tokens != Tokens::default() && !model.is_empty() {
            self.model = model.to_owned();
        }
        if answer.is_empty() || self.last_answer.0 != answer {
            self.spent = self.tokens();
        }
        self.last_answer = (answer.to_owned(), tokens);
    }

    fn line(&mut self, line: &Value) {
        let number = |value: &Value| value.as_u64().unwrap_or(0);
        if line.get("input_tokens").is_some() || line.get("output_tokens").is_some() {
            let tokens = Tokens { read: number(&line["input_tokens"]), written: number(&line["output_tokens"]), again: number(&line["cache_read_tokens"]) };
            self.count("", line["model"].as_str().unwrap_or(""), tokens);
        } else if let Some(usage) = line["message"].get("usage").filter(|_| line["type"] == "assistant") {
            let tokens = Tokens { read: number(&usage["input_tokens"]) + number(&usage["cache_creation_input_tokens"]),
                                  written: number(&usage["output_tokens"]), again: number(&usage["cache_read_input_tokens"]) };
            self.count(line["message"]["id"].as_str().unwrap_or(""), line["message"]["model"].as_str().unwrap_or(""), tokens);
        }
        if line.get("step_index").is_some() {
            return self.antigravity_line(line);
        }
        if line["isSidechain"] == true || line["isMeta"] == true || line["isCompactSummary"] == true {
            return;
        }
        let content = &line["message"]["content"];
        match line["type"].as_str() {
            Some("user") => match content {
                Value::String(text) => self.asked(text),
                Value::Array(blocks) => {
                    use base64::Engine;
                    let pictures: Vec<Picture> = blocks.iter().filter(|block| block["type"] == "image")
                        .filter_map(|block| base64::engine::general_purpose::STANDARD.decode(block["source"]["data"].as_str()?).ok())
                        .filter_map(Picture::new).collect();
                    let shown = !pictures.is_empty();
                    if shown {
                        self.items.push(Item::Pictures(pictures));
                    }
                    for block in blocks {
                        match block["type"].as_str() {
                            Some("text") if shown => self.asked(&without_marks(block["text"].as_str().unwrap_or(""))),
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

    /// A step of Antigravity's conversation file
    /// (`<home>/antigravity-cli/brain/<id>/.system_generated/logs/transcript.jsonl`):
    /// what the player wrote, what the model answered and the tools it called,
    /// then each tool's answer as a step of its own.
    fn antigravity_line(&mut self, line: &Value) {
        let content = line["content"].as_str().unwrap_or("");
        match line["type"].as_str() {
            Some("USER_INPUT") => {
                // The request in its tags, after the settings changed and the like.
                let request = match (content.find("<USER_REQUEST>"), content.find("</USER_REQUEST>")) {
                    (Some(start), Some(end)) if end > start => &content[start + "<USER_REQUEST>".len()..end],
                    _ => content,
                };
                let (words, named) = named_pictures(request);
                let pictures: Vec<Picture> = named.iter().filter_map(|path| Picture::new(fs::read(path).ok()?)).collect();
                if pictures.len() == named.len() && !named.is_empty() {
                    self.items.push(Item::Pictures(pictures));
                    self.asked(&words);
                } else {
                    // One is gone: its name is all there is left to show.
                    self.asked(request);
                }
            }
            Some("PLANNER_RESPONSE") => {
                let text = content.trim();
                if !text.is_empty() {
                    self.items.push(Item::Said(text.to_owned()));
                }
                for (at, call) in line["tool_calls"].as_array().into_iter().flatten().enumerate() {
                    let id = format!("{}-{at}", line["step_index"]);
                    let (name, input) = antigravity_tool(call);
                    self.called(&serde_json::json!({"id": id, "name": name, "input": input}));
                    self.waiting.push_back(id);
                }
            }
            Some("GENERIC") => {
                let Some(id) = self.waiting.pop_front() else { return };
                // Its first lines say when it started and ended.
                let answer: Vec<&str> = content.lines().skip_while(|l| l.starts_with("Created At:") || l.starts_with("Completed At:")).collect();
                let failed = line["status"] == "ERROR";
                let text = if failed { line["error"].as_str().map(str::to_owned).unwrap_or_else(|| answer.join("\n")) } else { answer.join("\n") };
                self.answered(&serde_json::json!({"tool_use_id": id, "content": text, "is_error": failed}));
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
        if text.starts_with('<') && !text.starts_with("<pasted_content") {
            return;
        }
        // Something new to do: a list all done is the last one's.
        self.steps = self.steps.take().filter(|steps| !steps.finished());
        self.items.push(Item::Asked(text.to_owned()));
    }

    fn called(&mut self, block: &Value) {
        let name = block["name"].as_str().unwrap_or("").to_owned();
        let input = &block["input"];
        if let Some(steps) = Steps::given(&name, input) {
            self.steps = Some(steps);
        }
        if Family::of(&name) == Family::Mockup && let Some(path) = input["path"].as_str().filter(|path| !path.is_empty()) {
            self.mockup = Some((path.to_owned(), mockup_title(input)));
        }
        let (added, removed) = lines_changed(&name, input);
        let call = Call { id: block["id"].as_str().unwrap_or("").to_owned(), detail: detail_of(&name, input), title: if Family::of(&name) == Family::Mockup { mockup_title(input) } else { String::new() }, name: name.clone(),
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

/// An Antigravity tool call as the Claude Code tool that does the same, to be
/// shown the same way. Its arguments are each written as JSON in a string.
fn antigravity_tool(call: &Value) -> (String, Value) {
    let mut args = serde_json::Map::new();
    for (key, value) in call["args"].as_object().into_iter().flatten() {
        let parsed = value.as_str().and_then(|text| serde_json::from_str::<Value>(text).ok()).unwrap_or_else(|| value.clone());
        args.insert(key.clone(), parsed);
    }
    let arg = |key: &str| args.get(key).cloned().unwrap_or(Value::Null);
    let name = call["name"].as_str().unwrap_or("");
    use serde_json::json;
    match name {
        "read_file" | "view_file" => ("Read".to_owned(), json!({"file_path": arg("Path")})),
        "list_dir" => ("LS".to_owned(), json!({"path": arg("Path")})),
        "grep_search" | "find_by_name" => ("Grep".to_owned(), json!({"pattern": arg("Query"), "path": arg("SearchPath")})),
        "run_command" => ("Bash".to_owned(), json!({"command": arg("CommandLine")})),
        "write_file" => ("Write".to_owned(), json!({"file_path": arg("Path"), "content": arg("Content")})),
        "edit_file" => {
            let new = if arg("New").is_null() { arg("Replacement") } else { arg("New") };
            let old = if arg("Old").is_null() { arg("Target") } else { arg("Old") };
            let edits = arg("Edits");
            if edits.is_array() {
                let edits: Vec<Value> = edits.as_array().into_iter().flatten().map(|e| {
                    let field = |a: &str, b: &str| if e[a].is_null() { e[b].clone() } else { e[a].clone() };
                    json!({"new_string": field("New", "Replacement"), "old_string": field("Old", "Target")})
                }).collect();
                ("MultiEdit".to_owned(), json!({"file_path": arg("Path"), "edits": edits}))
            } else {
                ("Edit".to_owned(), json!({"file_path": arg("Path"), "new_string": new, "old_string": old}))
            }
        }
        "search_web" => ("WebSearch".to_owned(), json!({"query": arg("query")})),
        "read_url" | "read_url_content" => ("WebFetch".to_owned(), json!({"url": arg("Url")})),
        "update_steps" | "manage_task" => ("TodoWrite".to_owned(), Value::Object(args)),
        "invoke_subagent" => ("Agent".to_owned(), json!({"prompt": arg("Prompt")})),
        "call_mcp_tool" => {
            let server = arg("ServerName").as_str().unwrap_or("").to_owned();
            let tool = arg("ToolName").as_str().unwrap_or("").to_owned();
            (format!("mcp__{server}__{tool}"), arg("Arguments"))
        }
        "ask_chief" | "tell_chief" => (format!("mcp__atelier__{name}"), Value::Object(args)),
        other => (other.to_owned(), Value::Object(args)),
    }
}

/// How much of the end of Antigravity's history is read: hundreds of messages.
const HISTORY_TAIL: u64 = 256 * 1024;

/// Where Antigravity keeps a conversation, by its id.
pub fn antigravity_transcript(home: &Path, conversation: &str) -> PathBuf {
    home.join("antigravity-cli").join("brain").join(conversation).join(".system_generated").join("logs").join("transcript.jsonl")
}

/// The conversation an Antigravity session in this folder is having: the last
/// one its history (`<home>/antigravity-cli/history.jsonl`, a line for each
/// message sent) gives for this folder since `since` (Unix seconds).
pub fn antigravity_conversation(home: &Path, folder: &Path, since: f64) -> Option<String> {
    // Only its end: it keeps every message ever sent.
    let mut file = fs::File::open(home.join("antigravity-cli").join("history.jsonl")).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(HISTORY_TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let history = String::from_utf8_lossy(&bytes);
    let same = |workspace: &str| {
        let tidy = |p: &str| p.replace('/', "\\").trim_end_matches('\\').to_lowercase();
        tidy(workspace) == tidy(&folder.to_string_lossy())
    };
    history.lines().rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .take_while(|entry| entry["timestamp"].as_f64().is_none_or(|ms| ms / 1000.0 >= since))
        .find(|entry| same(entry["workspace"].as_str().unwrap_or("")) && entry["conversationId"].as_str().is_some_and(|id| !id.is_empty()))
        .and_then(|entry| entry["conversationId"].as_str().map(str::to_owned))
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

/// What an agent is doing, from the last tool it called in this turn.
pub fn doing(items: &[Item]) -> String {
    match items.iter().rev().find(|item| matches!(item, Item::Tools(_) | Item::Asked(_))) {
        Some(Item::Tools(tools)) => tools.summary(),
        _ => String::new(),
    }
}

/// What an agent said last, its turn over.
#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub words: String,
    /// The turn was asked by its chief (its task, or a message since), not by the player.
    pub for_chief: bool,
    /// It told its chief itself, and did nothing after.
    pub told: bool,
}

/// What an agent's turn ended on: nothing while a tool runs, or when it was interrupted.
pub fn result(items: &[Item]) -> Option<Outcome> {
    let last = items.iter().rposition(|item| !matches!(item, Item::Said(_))).map_or(0, |at| at + 1);
    let words: Vec<&str> = items[last..].iter().filter_map(|item| match item { Item::Said(text) => Some(text.as_str()), _ => None }).collect();
    if words.is_empty() || matches!(items[..last].last(), Some(Item::Note(_))) {
        return None;
    }
    let first = items.iter().position(|item| matches!(item, Item::Asked(_)));
    let asked = items.iter().rposition(|item| matches!(item, Item::Asked(_)));
    let for_chief = asked == first || matches!(asked.map(|at| &items[at]), Some(Item::Asked(text)) if text.contains("[Ai-telier"));
    let told = items[asked.unwrap_or(0)..].iter().rev().find_map(|item| match item { Item::Tools(tools) => tools.calls.last(), _ => None })
        .is_some_and(|call| call.name.ends_with("tell_chief") && !call.failed);
    Some(Outcome { words: words.join("\n"), for_chief, told })
}

/// How much of its last message is shown at once, in signs: more only if it ends on one long paragraph.
const CLOSING: usize = 480;

/// The end of a message, to be read without the rest: its last paragraphs, whole.
pub fn closing(words: &str) -> String {
    let mut parts: Vec<String> = vec![String::new()];
    let mut code = false;
    for line in words.trim().lines() {
        if line.trim().is_empty() && !code {
            parts.push(String::new());
            continue;
        }
        code ^= line.trim_start().starts_with("```");
        let part = parts.last_mut().expect("never empty");
        if !part.is_empty() {
            part.push('\n');
        }
        part.push_str(line);
    }
    parts.retain(|part| !part.is_empty());
    let mut kept: Vec<String> = Vec::new();
    let mut length = 0;
    while let Some(part) = parts.pop() {
        length += part.chars().count();
        // What announces a list stays with it.
        if !kept.is_empty() && length > CLOSING && !part.trim_end().ends_with(':') {
            break;
        }
        kept.insert(0, part);
    }
    kept.join("\n\n")
}

/// Whether a message ends on a question: one in its last paragraph, not in a code block or a link.
pub fn ends_on_a_question(words: &str) -> bool {
    let closing = closing(words);
    let last = closing.rsplit("\n\n").next().unwrap_or("");
    let signs: Vec<char> = last.chars().collect();
    !last.contains("```") && signs.iter().enumerate()
        .any(|(at, sign)| *sign == '?' && signs.get(at + 1).is_none_or(|next| !next.is_alphanumeric() && !"=/&`".contains(*next)))
}

/// One of a menu's choices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub words: String,
    /// What Claude says of it, under it.
    pub about: String,
    /// In a question that takes several answers: whether it is one of them.
    pub ticked: Option<bool>,
}

/// A menu Claude Code shows the player: a question and numbered choices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Menu {
    pub question: String,
    /// What it is about: the lines over the question, in its box (a command, a file).
    pub about: Vec<String>,
    /// Asked together: the names of the questions, with ✔ on those answered.
    pub headers: Vec<String>,
    pub options: Vec<Choice>,
    /// The choice that is a line to write another answer in.
    pub free: Option<usize>,
    /// Where the cursor is: one of the options, or past them on the line that goes on.
    pub at: usize,
    /// Its choices have no number: the cursor goes to one, and Enter takes it.
    pub by_cursor: bool,
}

impl Menu {
    /// Whether it takes several answers: a choice ticks, and another line goes on.
    pub fn several(&self) -> bool {
        self.options.iter().any(|option| option.ticked.is_some())
    }

    /// Whether it asks to trust the session's folder. Escape there closes the program.
    pub fn trust(&self) -> bool {
        self.by_cursor && self.question.to_lowercase().contains("trust")
    }
}

/// A menu whose choices have no number, as Claude Code 2.1.358 asks to trust a new folder:
/// under a rule, its question, what it is about, the choices together with the cursor on one,
/// and last of all how to confirm.
fn menu_by_cursor(screen: &str) -> Option<Menu> {
    let lines: Vec<&str> = screen.lines().map(str::trim).collect();
    let last = lines.iter().rposition(|line| !line.is_empty())?;
    if !lines[last].to_lowercase().starts_with("enter to confirm") {
        return None;
    }
    let bottom = lines[..last].iter().rposition(|line| !line.is_empty())?;
    let top = lines[..bottom].iter().rposition(|line| line.is_empty())? + 1;
    let chosen: Vec<usize> = (top..=bottom).filter(|&i| lines[i].starts_with('❯')).collect();
    let words: Vec<&str> = lines[top..=bottom].iter().map(|line| line.trim_start_matches('❯').trim()).collect();
    let numbered = |words: &&str| words.split_once(". ").is_some_and(|(number, _)| number.parse::<usize>().is_ok());
    if chosen.len() != 1 || words.len() < 2 || words.iter().any(numbered) {
        return None;
    }
    let rule = lines[..top].iter().rposition(|line| line.contains("───"))?;
    // Each paragraph in one line; a rule at its left means a path cut anywhere.
    let mut said: Vec<String> = Vec::new();
    let mut goes_on = false;
    for line in &lines[rule + 1..top] {
        let cut = line.strip_prefix('│').map(str::trim);
        match said.last_mut().filter(|_| goes_on) {
            _ if line.is_empty() => {}
            Some(paragraph) => {
                if cut.is_none() {
                    paragraph.push(' ');
                }
                paragraph.push_str(cut.unwrap_or(line));
            }
            None => said.push(cut.unwrap_or(line).to_owned()),
        }
        goes_on = !line.is_empty();
    }
    if said.is_empty() {
        return None;
    }
    let question = said.remove(0);
    let options = words.iter().map(|words| Choice { words: (*words).to_owned(), ..Choice::default() }).collect();
    Some(Menu { question, about: said, options, at: chosen[0] - top, by_cursor: true, ..Menu::default() })
}

/// The menu at the bottom of a session's screen, if one waits for an answer:
/// numbered lines from 1, the cursor (❯) on one of them, or choices without numbers.
pub fn menu(screen: &str) -> Option<Menu> {
    if let Some(menu) = menu_by_cursor(screen) {
        return Some(menu);
    }
    let raw: Vec<&str> = screen.lines().collect();
    let lines: Vec<String> = screen.lines().map(|l| l.trim_matches(|c: char| c.is_whitespace() || "│┃║|╭╮╰╯─━".contains(c)).to_owned()).collect();
    let option = |line: &str| -> Option<(usize, String, bool)> {
        let chosen = line.starts_with('❯') || line.starts_with('>');
        let rest = line.trim_start_matches(['❯', '>']).trim_start();
        let dot = rest.find(". ")?;
        let number: usize = rest[..dot].parse().ok()?;
        Some((number, rest[dot + 2..].trim().to_owned(), chosen))
    };
    // The line that goes on, after the choices of a question that takes several.
    let goes_on = |line: &str| matches!(line.trim_start_matches(['❯', '>']).trim(), "Next" | "Submit");
    // From the bottom: options counted down to 1, each a few lines at most
    // above the next (the lines between explain an option).
    let mut last = lines.len();
    while let Some(bottom) = (0..last).rev().find(|&i| option(&lines[i]).is_some()) {
        let (number, text, chosen) = option(&lines[bottom]).expect("found above");
        let mut found = vec![(bottom, text, chosen)];
        let (mut at, mut wanted) = (bottom, number);
        while wanted > 1 {
            let above = (at.saturating_sub(10)..at).rev().find(|&i| option(&lines[i]).is_some_and(|(n, _, _)| n == wanted - 1));
            let Some(above) = above else { break };
            let (_, text, chosen) = option(&lines[above]).expect("found above");
            found.insert(0, (above, text, chosen));
            at = above;
            wanted -= 1;
        }
        let past = lines[bottom + 1..].iter().any(|line| line.starts_with('❯') && goes_on(line));
        if wanted == 1 && found.len() >= 2 && (past || found.iter().any(|(_, _, chosen)| *chosen)) {
            // Its own questions (AskUserQuestion) say how to answer under them; a permission does not.
            let asks = lines[bottom + 1..].iter().any(|line| {
                let line = line.to_lowercase();
                line.contains("to navigate") || line.contains("enter to select")
            });
            let cursor = found.iter().position(|(_, _, chosen)| *chosen).unwrap_or(found.len());
            let ends: Vec<usize> = found.iter().skip(1).map(|(line, ..)| *line).chain([lines.len()]).collect();
            let options: Vec<Choice> = found.iter().zip(ends).map(|((line, words, _), end)| {
                if !asks {
                    return Choice { words: words.clone(), ..Choice::default() };
                }
                let ticked = words.strip_prefix('[').and_then(|rest| rest.split_once(']'));
                let (ticked, words) = match ticked {
                    Some((mark, rest)) if mark.chars().count() == 1 => (Some(mark != " "), rest.trim()),
                    _ => (None, words.as_str()),
                };
                // Far to the right, a preview of the choice is something else.
                let near = |line: &str| line.split("   ").next().unwrap_or("").trim().to_owned();
                let about = lines[line + 1..end].iter().take_while(|line| !line.is_empty() && !goes_on(line) && !line.contains("to navigate")).map(|line| near(line));
                Choice { words: near(words), about: about.collect::<Vec<_>>().join(" "), ticked }
            }).collect();
            let free = options.iter().position(|option| option.words.starts_with("Type something"))
                // Something is already written in it: it is the last one, with nothing said of it.
                .or_else(|| (asks && cursor < options.len() && lines[bottom + 1..].iter().any(|line| line.contains("ctrl+g to edit"))).then_some(cursor));
            let Some(asked_at) = (0..at).rev().find(|&i| !lines[i].is_empty()) else {
                return Some(Menu { options, free, at: cursor, ..Menu::default() });
            };
            let headers = |line: &str| line.starts_with("Ask  ");
            let mut top = asked_at;
            if asks {
                // A long question goes on several lines, with a rule at their left.
                let ruled = |i: usize| raw[i].trim_start().starts_with('│');
                while top > 0 && ruled(top - 1) == ruled(asked_at) && !raw[top - 1].contains("───") && (ruled(asked_at) || !lines[top - 1].is_empty()) && !headers(&lines[top - 1]) {
                    top -= 1;
                }
                let question = lines[top..=asked_at].iter().filter(|line| !line.is_empty()).cloned().collect::<Vec<_>>().join(" ");
                let headers = (0..top).rev().find(|&i| !lines[i].is_empty()).filter(|&i| headers(&lines[i]))
                    .map(|i| lines[i].split("  ").map(str::trim).filter(|name| !name.is_empty() && !["Ask", "Submit"].contains(name)).map(str::to_owned).collect());
                let headers = headers.unwrap_or_default();
                if options[0].words == "Submit answers" {
                    // All answered: what was, before it goes.
                    let answers = lines[top..=asked_at].iter().filter(|line| !line.is_empty()).map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
                    return Some(Menu { question: "Submit answers?".to_owned(), about: answers, headers, options, free, at: cursor, by_cursor: false });
                }
                return Some(Menu { question, about: Vec::new(), headers, options, free, at: cursor, by_cursor: false });
            }
            // Up the box it is drawn in, to its top edge; never far. Outside a box, nothing.
            let mut about = Vec::new();
            let mut boxed = false;
            for i in (0..asked_at).rev().take(8) {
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
            return Some(Menu { question: lines[asked_at].clone(), about, headers: Vec::new(), options, free, at: cursor, by_cursor: false });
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

    fn shot(shade: u8) -> Vec<u8> {
        crate::view::png_from_rgba(4, 2, &[shade; 4 * 4 * 2])
    }

    #[test]
    fn pictures_sent_show_before_their_words_without_their_marks() {
        use base64::Engine;
        let image = |raw: &[u8]| json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": base64::engine::general_purpose::STANDARD.encode(raw)}});
        let mut conversation = Conversation::default();
        let mut user = |content: Value| conversation.feed(&format!("{}\n", json!({"type": "user", "message": {"role": "user", "content": content}})));
        user(json!([{"type": "text", "text": "[Image #1] [Image #2] Pourquoi c'est vide ?"}, image(&shot(10)), image(&shot(20))]));
        user(json!([{"type": "text", "text": "[Image #3]"}, image(&shot(30))]));
        user(json!([{"type": "text", "text": "[Image #4] reste"}, image(b"not a picture")]));
        user(json!("<pasted_content id=\"a\">\nlong\n</pasted_content>"));
        let of = |shades: &[u8]| Item::Pictures(shades.iter().map(|s| Picture::new(shot(*s)).unwrap()).collect());
        assert_eq!(conversation.items[..5], [of(&[10, 20]), Item::Asked("Pourquoi c'est vide ?".to_owned()), of(&[30]),
                                             Item::Asked("[Image #4] reste".to_owned()), Item::Asked("<pasted_content id=\"a\">\nlong\n</pasted_content>".to_owned())]);
        let Item::Pictures(pictures) = &conversation.items[0] else { panic!() };
        assert_eq!(pictures[0].size, [4, 2]);
        assert_eq!(pictures[0].pixels().unwrap(), (4, 2, vec![10; 32]));
        assert_ne!(pictures[0], pictures[1]);
    }

    #[test]
    fn the_tokens_are_counted_once_an_answer() {
        let answer = |id: &str, read: u64, written: u64, text: &str| format!("{}\n", serde_json::json!({"type": "assistant", "message": {
            "id": id, "model": "claude-sonnet-5-5", "content": [{"type": "text", "text": text}],
            "usage": {"input_tokens": read, "cache_creation_input_tokens": 100, "cache_read_input_tokens": 9000, "output_tokens": written}}}));
        let mut talk = Conversation::default();
        assert_eq!(talk.tokens(), Tokens::default());
        // One answer over three lines, then another.
        talk.feed(&(answer("m1", 5, 1, "a") + &answer("m1", 5, 40, "b") + &answer("m1", 5, 40, "c")));
        assert_eq!(talk.tokens(), Tokens { read: 105, written: 40, again: 9000 });
        talk.feed(&answer("m2", 1, 10, "d"));
        assert_eq!(talk.tokens(), Tokens { read: 206, written: 50, again: 18000 });
        assert_eq!(talk.model, "claude-sonnet-5-5");
        // Antigravity says them step by step; a step without any changes nothing.
        let mut talk = Conversation::default();
        for (read, written, again) in [(15000, 500, 0), (2000, 300, 15000)] {
            talk.feed(&format!("{}\n", serde_json::json!({"step_index": 1, "type": "PLANNER_RESPONSE", "content": "x", "model": "gemini-4-neon-high",
                "input_tokens": read, "output_tokens": written, "cache_read_tokens": again})));
            talk.feed("{\"step_index\": 2, \"type\": \"GENERIC\", \"content\": \"ok\"}\n");
        }
        assert_eq!(talk.tokens(), Tokens { read: 17000, written: 800, again: 15000 });
        assert_eq!(talk.model, "gemini-4-neon-high");
    }

    #[test]
    fn a_picture_named_to_antigravity_shows_and_only_the_ateliers_own() {
        let folder = std::env::temp_dir().join(format!("atelier shots {}", crate::system::random_id()));
        let screens = folder.join(".agents").join("screens");
        fs::create_dir_all(&screens).unwrap();
        fs::write(screens.join("screen-1.png"), shot(1)).unwrap();
        fs::write(folder.join("secret.png"), shot(2)).unwrap();
        let asked = |text: String| {
            let mut conversation = Conversation::default();
            conversation.feed(&format!("{}\n", json!({"step_index": 0, "type": "USER_INPUT", "content": format!("<USER_REQUEST>\n{text}\n</USER_REQUEST>")})));
            conversation.items
        };
        let own = format!("{LOOK}\"{}\"", screens.join("screen-1.png").display());
        assert_eq!(asked(format!("{own} Corrige ça.")), [Item::Pictures(vec![Picture::new(shot(1)).unwrap()]), Item::Asked("Corrige ça.".to_owned())]);
        assert_eq!(asked(own), [Item::Pictures(vec![Picture::new(shot(1)).unwrap()])], "no words");
        for other in [folder.join("secret.png"), screens.join("gone.png")] {
            let text = format!("{LOOK}\"{}\" Corrige ça.", other.display());
            assert_eq!(asked(text.clone()), [Item::Asked(text)]);
        }
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn only_real_marks_go() {
        assert_eq!(without_marks("[Image #12] a [Image #x] b [Image #3"), "a [Image #x] b [Image #3");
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
    fn an_antigravity_conversation_reads_like_a_claude_one() {
        let step = |value: Value| format!("{value}\n");
        let mut conversation = Conversation::default();
        let mut text = step(json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
                                   "content": "<USER_SETTINGS_CHANGE>model</USER_SETTINGS_CHANGE>\n<USER_REQUEST>\nAjoute un bouton.\n</USER_REQUEST>\n<ADDITIONAL_METADATA>time</ADDITIONAL_METADATA>"}));
        text += &step(json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE", "tool_calls": [
            {"name": "read_file", "args": {"Path": "\"C:\\\\p\\\\Shop.luau\""}},
            {"name": "read_file", "args": {"Path": "\"C:\\\\p\\\\Sell.luau\""}}]}));
        text += &step(json!({"step_index": 2, "type": "GENERIC", "status": "DONE", "content": "Created At: x\nCompleted At: y\nShowing lines 1-2 of 2\n1: local Shop = {}"}));
        text += &step(json!({"step_index": 3, "type": "GENERIC", "status": "ERROR", "error": "file does not exist", "content": "Created At: x\nCompleted At: y\nEncountered error"}));
        text += &step(json!({"step_index": 4, "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Je modifie la boutique.", "tool_calls": [
            {"name": "edit_file", "args": {"Path": "\"C:\\\\p\\\\Shop.luau\"", "Old": "\"a\"", "New": "\"b\\nc\""}},
            {"name": "run_command", "args": {"CommandLine": "\"bash tools/test.sh\"", "WaitMsBeforeAsync": "5000"}},
            {"name": "call_mcp_tool", "args": {"ServerName": "\"atelier\"", "ToolName": "\"ask_chief\"", "Arguments": "{\"command\":\"make\"}"}}]}));
        text += &step(json!({"step_index": 5, "type": "GENERIC", "status": "DONE", "content": "Created At: x\nCompleted At: y\nok"}));
        text += &step(json!({"step_index": 6, "type": "SYSTEM_MESSAGE", "source": "SYSTEM", "content": "hidden"}));
        conversation.feed(&text);
        let items = &conversation.items;
        assert_eq!(items[0], Item::Asked("Ajoute un bouton.".to_owned()), "the request alone, without its tags");
        let Item::Tools(reads) = &items[1] else { panic!("{items:?}") };
        assert_eq!(reads.summary(), "A lu 2 fichiers");
        assert_eq!(reads.calls[0].detail, "C:\\p\\Shop.luau");
        assert_eq!(reads.calls[0].result, "Showing lines 1-2 of 2\n1: local Shop = {}", "without when it ran");
        assert!(reads.calls[1].failed && reads.calls[1].result == "file does not exist");
        assert_eq!(items[2], Item::Said("Je modifie la boutique.".to_owned()));
        let Item::Tools(edit) = &items[3] else { panic!("{items:?}") };
        assert_eq!((edit.family, edit.added(), edit.removed()), (Family::Edit, 2, 1));
        assert_eq!(edit.calls[0].result, "ok");
        let Item::Tools(run) = &items[4] else { panic!("{items:?}") };
        assert_eq!((run.family, run.calls[0].detail.as_str()), (Family::Run, "bash tools/test.sh"));
        assert!(run.running(), "no answer yet");
        let Item::Tools(asked) = &items[5] else { panic!("{items:?}") };
        assert_eq!(asked.family, Family::Atelier);
        assert_eq!(items.len(), 6, "nothing of the system's");
    }

    #[test]
    fn an_antigravity_session_finds_its_conversation_in_the_history() {
        let home = std::env::temp_dir().join(format!("atelier-agy-{}", crate::system::random_id()));
        let folder = PathBuf::from(r"C:\Users\Someone\.atelier\work\tache-6");
        assert_eq!(antigravity_conversation(&home, &folder, 0.0), None, "no history yet");
        fs::create_dir_all(home.join("antigravity-cli")).unwrap();
        let entry = |workspace: &str, id: Option<&str>, at: f64| format!("{}\n", json!({"display": "x", "timestamp": at * 1000.0, "workspace": workspace, "conversationId": id}));
        let history = entry(r"C:\Users\Someone\.atelier\work\tache-6", Some("old"), 100.0)
            + &entry(r"C:\Users\Someone\.atelier\work\tache-6", None, 200.0)
            + &entry(r"C:\Users\Someone\.atelier\work\tache-6", Some("mine"), 201.0)
            + &entry(r"C:\Users\Someone\.atelier\work\tache-7", Some("other"), 202.0);
        fs::write(home.join("antigravity-cli").join("history.jsonl"), history).unwrap();
        assert_eq!(antigravity_conversation(&home, &folder, 150.0).as_deref(), Some("mine"), "its folder's, the last");
        assert_eq!(antigravity_conversation(&home, Path::new("c:/users/someone/.atelier/work/tache-6/"), 150.0).as_deref(), Some("mine"), "however written");
        assert_eq!(antigravity_conversation(&home, &folder, 300.0), None, "none since it started");
        assert!(antigravity_transcript(&home, "mine").ends_with("antigravity-cli/brain/mine/.system_generated/logs/transcript.jsonl"));
        let _ = fs::remove_dir_all(&home);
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
    fn the_end_of_a_message_is_kept_whole() {
        assert_eq!(closing("Fini."), "Fini.");
        let long = format!("{}\n\nFait : la porte.\nVérifié : 12 tests.\n\nJe continue ?", "Un long récit. ".repeat(60));
        assert_eq!(closing(&long), "Fait : la porte.\nVérifié : 12 tests.\n\nJe continue ?");
        let list = format!("Avant.\n\nDeux choix :\n\n{}", "- un choix assez long pour remplir la place\n".repeat(14));
        assert!(closing(&list).starts_with("Deux choix :"), "a list keeps what announces it");
        let code = format!("{}\n\n```lua\nlocal a = 1\n\nreturn a\n```", "Avant. ".repeat(90));
        assert_eq!(closing(&code), "```lua\nlocal a = 1\n\nreturn a\n```", "a block of code is not cut");
        assert_eq!(closing(""), "");
    }

    #[test]
    fn a_question_is_told_from_a_report() {
        for asks in ["Je la monte ?", "Fait.\n\n**Je la monte ?**", "Je la monte ? Sinon je la laisse.", "Tu préfères :\n- la monter ?\n- la laisser ?"] {
            assert!(ends_on_a_question(asks), "{asks}");
        }
        for tells in ["Fini.", "Pourquoi ce bug ? La porte manquait.\n\nCorrigé.", "Voir https://site.test/page?id=3", "```\na ? b : c\n```", ""] {
            assert!(!ends_on_a_question(tells), "{tells}");
        }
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
        let choice = |words: &str| Choice { words: words.to_owned(), ..Choice::default() };
        assert_eq!(menu(permission), Some(Menu {
            question: "Do you want to proceed?".to_owned(),
            about: vec!["Bash command".to_owned(), "./tools/test.sh".to_owned(), "Run the tests".to_owned()],
            options: vec![choice("Yes"), choice("Yes, and don't ask again for ./tools/test.sh commands in C:\\Dev"), choice("No, and tell Claude what to do differently (esc)")],
            ..Menu::default()
        }));

        let question = "Quelle couleur pour le bouton ?\n\n  1. Rouge\n     Le plus visible\n❯ 2. Vert\n     Calme\n  3. Autre chose\n\nEnter to select · Esc to cancel";
        let found = menu(question).unwrap();
        assert_eq!(found.question, "Quelle couleur pour le bouton ?");
        let read: Vec<(&str, &str)> = found.options.iter().map(|o| (o.words.as_str(), o.about.as_str())).collect();
        assert_eq!(read, [("Rouge", "Le plus visible"), ("Vert", "Calme"), ("Autre chose", "")], "lines under an option are its explanation");
        assert!(found.about.is_empty(), "no box: nothing more: {:?}", found.about);
        assert_eq!((found.at, found.free, found.several()), (1, None, false));

        let answer = "Voici le plan :\n1. Lire le code\n2. Écrire le bouton\n3. Tester\n\n────────\n❯ \n────────";
        assert_eq!(menu(answer), None, "a numbered list in Claude's answer is no menu: no option under the cursor");
        assert_eq!(menu("❯ 2. Vert\n  3. Bleu"), None, "not from 1");
        assert_eq!(menu(""), None);
        assert_eq!(menu("❯ 1. Seul"), None, "one option is no choice");
    }

    /// As Claude Code 2.1.358 asks it, wide and narrow.
    #[test]
    fn the_trust_question_of_a_new_folder_is_a_menu() {
        let wide = "\n────────────────────\n Trust this folder?\n\n C:\\Dev\\Jeu\n\n Files here can run code without asking. Learn more: https://code.claude.com/docs/en/permissions\n\n ❯ No, exit\n   Yes, I trust this folder\n\n enter to confirm · esc to cancel\n\n\n";
        let found = menu(wide).unwrap();
        assert_eq!(found.question, "Trust this folder?");
        assert_eq!(found.about, ["C:\\Dev\\Jeu", "Files here can run code without asking. Learn more: https://code.claude.com/docs/en/permissions"]);
        assert_eq!(found.options.iter().map(|o| o.words.as_str()).collect::<Vec<_>>(), ["No, exit", "Yes, I trust this folder"]);
        assert!(found.trust() && found.by_cursor && found.at == 0 && found.free.is_none() && !found.several());

        let narrow = "────────\n Trust this folder?\n\n │ C:\\Dev\\Un tr\n │ ès long\n\n Files here can run\n code without asking.\n\n   No, exit\n ❯ Yes, I trust this folder\n\n enter to confirm · esc to cancel";
        let found = menu(narrow).unwrap();
        assert_eq!(found.about, ["C:\\Dev\\Un très long", "Files here can run code without asking."]);
        assert_eq!(found.at, 1);

        assert_eq!(menu(&format!("{wide}────────\n❯ \n────────")), None, "only quoted in the talk");
    }

    /// As Claude Code 2.1.358 draws its questions.
    #[test]
    fn a_question_of_claude_is_read_whole() {
        let screen = "\
❯ Demande-moi.

──────────────────────────────────────────────────────────
  Ask  Équipes ✔   Chef   Submit

  │ Ouvre la maquette et clique sur les petites
  │ équipes pour voir l'échange. Quelle présentation veux-tu ?

  ❯ 1. Vignettes en bas (Recommended)
       Une petite carte par équipe, avec son nom
       et son dernier message
    2. Colonne à droite
       Toujours visible
    3. Type something else

  ↑/↓ to navigate · ←/→ to switch · enter to select · esc to cancel";
        let found = menu(screen).unwrap();
        assert_eq!(found.question, "Ouvre la maquette et clique sur les petites équipes pour voir l'échange. Quelle présentation veux-tu ?");
        assert_eq!(found.headers, ["Équipes ✔", "Chef"]);
        assert!(found.about.is_empty());
        assert_eq!(found.options[0].about, "Une petite carte par équipe, avec son nom et son dernier message");
        assert_eq!((found.options.len(), found.free, found.at), (3, Some(2), 0));

        // Words already in the line of the free answer.
        let written = screen.replace("❯ 1.", "  1.").replace("  3. Type something else", "❯ 3. 4444").replace("←/→ to switch · enter to select", "enter to submit · ctrl+g to edit in Notepad");
        let found = menu(&written).unwrap();
        assert_eq!((found.free, found.at, found.options[2].words.as_str()), (Some(2), 2, "4444"));
    }

    #[test]
    fn the_answers_are_read_before_they_go() {
        let screen = "──────────\n  Ask  Équipes ✔   Sons ✔   Submit\n\n  Équipes:  Colonne à droite\n  Sons:     Cloche, Une flûte\n\n  ❯ 1. Submit answers\n    2. Cancel\n\n  ↑/↓ to navigate · enter to select · esc to cancel";
        let found = menu(screen).unwrap();
        assert_eq!(found.question, "Submit answers?");
        assert_eq!(found.about, ["Équipes: Colonne à droite", "Sons: Cloche, Une flûte"]);
        assert_eq!(found.free, None);
    }

    #[test]
    fn a_question_with_several_answers_is_read_with_its_ticks() {
        let screen = "──────────\n  Ask  Sons ✔   Submit\n\n  Quels sons ?\n\n  ❯ 1. [✔] Cloche\n           Aigu\n    2. [ ] Tambour\n           Grave\n    3. [ ] Type something else\n       Next\n\n  ↑/↓ to navigate · space to toggle · esc to cancel";
        let found = menu(screen).unwrap();
        assert!(found.several());
        assert_eq!(found.question, "Quels sons ?");
        let read: Vec<(&str, &str, Option<bool>)> = found.options.iter().map(|o| (o.words.as_str(), o.about.as_str(), o.ticked)).collect();
        assert_eq!(read, [("Cloche", "Aigu", Some(true)), ("Tambour", "Grave", Some(false)), ("Type something else", "", Some(false))]);
        let on = menu(&screen.replace("❯ 1.", "  1.").replace("     Next", "❯    Next")).unwrap();
        assert_eq!((on.at, on.free), (3, Some(2)), "on the line that goes on");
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
            Item::Pictures(p) => println!("PICTURES {p:?}"),
            Item::Said(t) => println!("SAID  {}", first_line(t, 80)),
            Item::Tools(t) => println!("TOOLS {} ({} calls, running {})", t.summary(), t.calls.len(), t.running()),
            Item::Note(t) => println!("NOTE  {t}"),
        }
    }
    assert!(!items.is_empty());
}
