//! The skills of Claude Code and of Antigravity on this PC: the player's own,
//! each project's, and the ones the Claude account brings. A skill of one's own
//! is turned off by moving its folder beside the others, into `skills-off`,
//! where neither program looks; turned on again by moving it back. Nothing
//! else is changed, and the account's skills, kept in step by the Claude app,
//! are only shown.
//!
//! Both read the same format: a folder with a SKILL.md, its name and purpose at
//! the top. A skill of Claude's is copied for Antigravity whole, with the few
//! changes Antigravity's own guide asks for (copy_to_antigravity).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The program that reads a skill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Claude,
    Antigravity,
}

/// Where a skill comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// For every project: `~/.claude/skills`, `~/.gemini/config/skills`.
    Mine,
    /// For one project: `<project>/.claude/skills`, `<project>/.agents/skills`.
    Project(String),
    /// Brought by the Claude account: shown, never moved nor copied.
    Account,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub folder: PathBuf,
    pub place: Place,
    pub tool: Tool,
    pub on: bool,
}

impl Skill {
    pub fn to_json(&self) -> Value {
        let (place, project) = match &self.place {
            Place::Mine => ("mine", ""),
            Place::Project(name) => ("project", name.as_str()),
            Place::Account => ("account", ""),
        };
        json!({"name": self.name, "description": self.description, "folder": self.folder.to_string_lossy(),
               "place": place, "project": project, "on": self.on,
               "tool": if self.tool == Tool::Claude { "claude" } else { "antigravity" }})
    }

    /// The folder name, which Antigravity wants as the name too.
    pub fn folder_name(&self) -> String {
        self.folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// Where each program keeps its skills.
#[derive(Clone, Debug)]
pub struct Homes {
    /// `~/.claude`.
    pub claude: PathBuf,
    /// `~/.gemini`: Antigravity's own skills are in its `config`.
    pub gemini: PathBuf,
}

const ON: &str = "skills";
const OFF: &str = "skills-off";

/// The folder holding a program's `skills` for every project, or for one.
fn root(homes: &Homes, tool: Tool, project: Option<&Path>) -> PathBuf {
    match (tool, project) {
        (Tool::Claude, None) => homes.claude.clone(),
        (Tool::Claude, Some(path)) => path.join(".claude"),
        (Tool::Antigravity, None) => homes.gemini.join("config"),
        (Tool::Antigravity, Some(path)) => path.join(".agents"),
    }
}

/// Every skill: Claude's (the player's, each project's, the account's), then
/// Antigravity's (the player's, each project's); by name in each group.
pub fn list(homes: &Homes, projects: &[(String, PathBuf)]) -> Vec<Skill> {
    let mut found = Vec::new();
    for tool in [Tool::Claude, Tool::Antigravity] {
        read_pair(&root(homes, tool, None), &Place::Mine, tool, &mut found);
        for (name, path) in projects {
            read_pair(&root(homes, tool, Some(path)), &Place::Project(name.clone()), tool, &mut found);
        }
        if tool == Tool::Claude {
            // The account's: skills/synced/<bucket>/<skill>.
            let mut account = Vec::new();
            for bucket in folders(&homes.claude.join(ON).join("synced")) {
                for folder in folders(&bucket) {
                    if let Some(skill) = read(&folder, Place::Account, Tool::Claude, true) {
                        account.push(skill);
                    }
                }
            }
            account.sort_by_key(|s| s.name.to_lowercase());
            account.dedup_by(|a, b| a.name == b.name);
            found.extend(account);
        }
    }
    found
}

fn read_pair(top: &Path, place: &Place, tool: Tool, found: &mut Vec<Skill>) {
    let mut here = Vec::new();
    for (sub, on) in [(ON, true), (OFF, false)] {
        for folder in folders(&top.join(sub)) {
            if let Some(skill) = read(&folder, place.clone(), tool, on) {
                here.push(skill);
            }
        }
    }
    here.sort_by_key(|s| s.name.to_lowercase());
    found.extend(here);
}

/// The folders inside one, hidden ones and the account's `synced` left out.
fn folders(top: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(top) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries.flatten().map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter(|p| p.file_name().map(|n| n.to_string_lossy()).is_some_and(|n| !n.starts_with('.') && n != "synced"))
        .collect();
    found.sort();
    found
}

/// The lines at the top of a SKILL.md between `---`, and what follows.
fn split_head(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("---")?;
    let rest = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n'))?;
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim() == "---" {
            return Some((&rest[..at], &rest[at + line.len()..]));
        }
        at += line.len();
    }
    None
}

/// One field of the head: on its line, quoted or not, or folded over the
/// indented lines below it (`>-`, `|`).
fn field(head: &str, key: &str) -> Option<String> {
    let lines: Vec<&str> = head.lines().collect();
    let at = lines.iter().position(|line| line.strip_prefix(key).is_some_and(|rest| rest.starts_with(':')))?;
    let value = lines[at][key.len() + 1..].trim();
    if matches!(value, ">" | ">-" | "|" | "|-" | ">+" | "|+") {
        let below: Vec<&str> = lines[at + 1..].iter().take_while(|l| l.starts_with(' ') || l.starts_with('\t') || l.trim().is_empty())
            .map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
        return Some(below.join(" "));
    }
    Some(unquote(value))
}

/// A skill is a folder with a SKILL.md: its name and what it is for, from its
/// head; the folder's name when it has none.
fn read(folder: &Path, place: Place, tool: Tool, on: bool) -> Option<Skill> {
    let text = fs::read_to_string(folder.join("SKILL.md")).ok()?;
    let head = split_head(&text).map(|(head, _)| head).unwrap_or("");
    let name = field(head, "name").filter(|n| !n.is_empty())
        .unwrap_or_else(|| folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let description = field(head, "description").unwrap_or_default();
    Some(Skill { name, description, folder: folder.to_path_buf(), place, tool, on })
}

/// A YAML value as written: between double quotes (with \" inside), single
/// quotes ('' inside) or none.
fn unquote(value: &str) -> String {
    let value = value.trim();
    if let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        return inner.replace("\\\"", "\"").replace("\\\\", "\\");
    }
    if let Some(inner) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        return inner.replace("''", "'");
    }
    value.to_owned()
}

/// Turns a skill on or off by moving its folder between `skills` and
/// `skills-off`, side by side. Gives where it is now.
pub fn set(skill: &Skill, on: bool) -> Result<PathBuf, String> {
    if skill.place == Place::Account {
        return Err("les skills du compte Claude se règlent dans l'app Claude".to_owned());
    }
    if skill.on == on {
        return Ok(skill.folder.clone());
    }
    let (from, to) = if on { (OFF, ON) } else { (ON, OFF) };
    let parent = skill.folder.parent().ok_or("a skill outside any folder")?;
    if parent.file_name().map(|n| n.to_string_lossy() != from).unwrap_or(true) {
        return Err(format!("not in a {from} folder: {}", skill.folder.display()));
    }
    let top = parent.parent().ok_or("a skill outside any folder")?;
    let place = top.join(to);
    let target = place.join(skill.folder.file_name().ok_or("a skill without a name")?);
    if target.exists() {
        return Err(format!("« {} » existe déjà dans {}", skill.name, place.display()));
    }
    fs::create_dir_all(&place).map_err(|e| e.to_string())?;
    fs::rename(&skill.folder, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

/// Where a skill of Claude's goes for Antigravity: beside the player's, or in
/// the same project. Taken or not.
pub fn antigravity_place(homes: &Homes, skill: &Skill, projects: &[(String, PathBuf)]) -> Option<PathBuf> {
    let project = match &skill.place {
        Place::Mine => None,
        Place::Project(name) => Some(projects.iter().find(|(known, _)| known == name)?.1.as_path()),
        Place::Account => return None,
    };
    let top = root(homes, Tool::Antigravity, project);
    let name = skill.folder_name();
    // Already there, on or off, under that folder name.
    Some(if top.join(OFF).join(&name).exists() { top.join(OFF).join(name) } else { top.join(ON).join(name) })
}

/// Words of a skill's text that only Claude Code understands: the copy says
/// them, for the player to read it again.
const CLAUDE_ONLY: [&str; 9] = ["mcp__", "$ARGUMENTS", "Bash tool", "Read tool", "Edit tool", "Write tool", "Task tool", "Grep tool", "Glob tool"];

/// The head's fields that mean something only to Claude Code.
const CLAUDE_FIELDS: [&str; 6] = ["allowed-tools", "disable-model-invocation", "user-invocable", "model", "argument-hint", "context"];

/// What the copy found to read again: the words only Claude understands.
#[derive(Debug, PartialEq)]
pub struct Copied {
    pub folder: PathBuf,
    pub to_check: Vec<String>,
}

/// Copies a skill of Claude's for Antigravity, whole (scripts and references
/// with it), as Antigravity's guide asks: a head with `name` set to the
/// folder's name and a `description` (from the first paragraph when there was
/// none); Claude's own fields left out. Never over a skill already there, and
/// the original is never changed.
pub fn copy_to_antigravity(homes: &Homes, skill: &Skill, projects: &[(String, PathBuf)]) -> Result<Copied, String> {
    if skill.tool != Tool::Claude {
        return Err("only Claude's skills are copied for Antigravity".to_owned());
    }
    if skill.place == Place::Account {
        return Err("les skills du compte Claude restent à Claude".to_owned());
    }
    let target = antigravity_place(homes, skill, projects).ok_or("no project for this skill")?;
    if target.exists() {
        return Err(format!("« {} » est déjà dans Antigravity", skill.name));
    }
    copy_folder(&skill.folder, &target)?;
    let text = fs::read_to_string(skill.folder.join("SKILL.md")).map_err(|e| e.to_string())?;
    let (head, body) = split_head(&text).unwrap_or(("", &text));
    let description = field(head, "description").filter(|d| !d.is_empty()).unwrap_or_else(|| first_paragraph(body));
    // The head again: its name and purpose first, then what Antigravity can use of the rest.
    let mut kept = String::new();
    let mut skipping = false;
    for line in head.lines() {
        let key = line.split(':').next().unwrap_or("").trim();
        let starts = !line.starts_with(' ') && !line.starts_with('\t') && line.contains(':');
        if starts {
            skipping = key == "name" || key == "description" || CLAUDE_FIELDS.contains(&key);
        }
        if !skipping {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    let quoted = description.replace('\\', "\\\\").replace('"', "\\\"");
    let written = format!("---\nname: {}\ndescription: \"{quoted}\"\n{kept}---\n{body}", skill.folder_name());
    fs::write(target.join("SKILL.md"), written).map_err(|e| e.to_string())?;
    let to_check = CLAUDE_ONLY.iter().filter(|word| body.contains(*word)).map(|w| w.to_string()).collect();
    Ok(Copied { folder: target, to_check })
}

/// The first lines of text of a skill, past its titles, as one sentence.
fn first_paragraph(body: &str) -> String {
    body.split("\n\n").map(str::trim).find(|p| !p.is_empty() && !p.starts_with('#'))
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|p| crate::system::head(&p, 300).to_owned())
        .unwrap_or_default()
}

fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_folder(&path, &target)?;
        } else {
            fs::copy(&path, &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill_at(folder: &Path, head: &str) {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("SKILL.md"), head).unwrap();
    }

    fn top() -> PathBuf {
        let top = std::env::temp_dir().join(format!("atelier-skills-{}", crate::system::random_id()));
        fs::create_dir_all(&top).unwrap();
        top
    }

    fn homes_under(top: &Path) -> Homes {
        Homes { claude: top.join("claude"), gemini: top.join("gemini") }
    }

    #[test]
    fn every_skill_is_found_with_its_name_and_purpose() {
        let top = top();
        let homes = homes_under(&top);
        let home = &homes.claude;
        skill_at(&home.join("skills/graph"), "---\nname: graphify\ndescription: \"A map of the code\"\n---\nbody");
        skill_at(&home.join("skills/plain"), "No head at all");
        skill_at(&home.join("skills-off/resting"), "---\nname: resting\ndescription: Off for now\n---\n");
        fs::create_dir_all(home.join("skills/empty")).unwrap(); // no SKILL.md: not a skill
        skill_at(&home.join("skills/.hidden"), "---\nname: hidden\n---\n");
        skill_at(&home.join("skills/synced/bucket/docx"), "---\nname: docx\ndescription: Word files\n---\n");
        skill_at(&home.join("skills/synced/other/docx"), "---\nname: docx\ndescription: Word files\n---\n");
        skill_at(&home.join("skills/synced/bucket/.staging"), "---\nname: staging\n---\n");
        let game = top.join("game");
        skill_at(&game.join(".claude/skills/luau"), "---\nname: luau-style\ndescription: How we write Luau\n---\n");
        skill_at(&homes.gemini.join("config/skills/notes"), "---\r\nname: notes\r\ndescription: >-\r\n  Keeps notes\r\n  for later.\r\n---\r\nbody");
        skill_at(&game.join(".agents/skills-off/old"), "---\nname: old\n---\n");

        let found = list(&homes, &[("Game".to_owned(), game.clone())]);
        let names: Vec<(&str, &Place, Tool, bool)> = found.iter().map(|s| (s.name.as_str(), &s.place, s.tool, s.on)).collect();
        assert_eq!(names, vec![
            ("graphify", &Place::Mine, Tool::Claude, true),
            ("plain", &Place::Mine, Tool::Claude, true),
            ("resting", &Place::Mine, Tool::Claude, false),
            ("luau-style", &Place::Project("Game".to_owned()), Tool::Claude, true),
            ("docx", &Place::Account, Tool::Claude, true),
            ("notes", &Place::Mine, Tool::Antigravity, true),
            ("old", &Place::Project("Game".to_owned()), Tool::Antigravity, false),
        ], "Claude's (the player's, the project's, the account's once), then Antigravity's");
        assert_eq!(found[0].description, "A map of the code", "unquoted");
        assert_eq!(found[1].description, "");
        assert_eq!(found[5].description, "Keeps notes for later.", "folded over its lines");
        assert_eq!(found[0].to_json()["place"], "mine");
        assert_eq!(found[3].to_json()["project"], "Game");
        assert_eq!(found[5].to_json()["tool"], "antigravity");
        assert_eq!(unquote(r#""say \"hi\" to C:\\x""#), r#"say "hi" to C:\x"#);
        assert_eq!(unquote("'it''s here'"), "it's here");
        assert_eq!(unquote("  plain words "), "plain words");
        assert!(list(&homes_under(&top.join("nowhere")), &[]).is_empty());
        let _ = fs::remove_dir_all(&top);
    }

    #[test]
    fn a_skill_is_turned_off_and_on_by_moving_its_folder() {
        let top = top();
        let homes = homes_under(&top);
        let home = &homes.claude;
        skill_at(&home.join("skills/graph"), "---\nname: graphify\n---\nbody");
        let skill = list(&homes, &[]).remove(0);

        let moved = set(&skill, false).unwrap();
        assert_eq!(moved, home.join("skills-off/graph"));
        assert!(!home.join("skills/graph").exists() && moved.join("SKILL.md").exists(), "moved whole");
        let off = list(&homes, &[]).remove(0);
        assert!(!off.on);
        assert_eq!(set(&off, false).unwrap(), moved, "already off: nothing moves");

        let back = set(&off, true).unwrap();
        assert_eq!(back, home.join("skills/graph"));
        assert_eq!(fs::read_to_string(back.join("SKILL.md")).unwrap(), "---\nname: graphify\n---\nbody", "kept as it was");

        // Never over another of the same folder name.
        skill_at(&home.join("skills-off/graph"), "---\nname: other\n---\n");
        let on = list(&homes, &[]).into_iter().find(|s| s.on).unwrap();
        assert!(set(&on, false).is_err());
        assert!(home.join("skills/graph/SKILL.md").exists(), "left where it was");

        // The account's are only shown.
        skill_at(&home.join("skills/synced/b/docx"), "---\nname: docx\n---\n");
        let account = list(&homes, &[]).into_iter().find(|s| s.place == Place::Account).unwrap();
        assert!(set(&account, false).is_err());
        assert!(account.folder.exists());

        // Antigravity's the same way, in its own folders.
        skill_at(&homes.gemini.join("config/skills/notes"), "---\nname: notes\n---\n");
        let notes = list(&homes, &[]).into_iter().find(|s| s.tool == Tool::Antigravity).unwrap();
        assert_eq!(set(&notes, false).unwrap(), homes.gemini.join("config/skills-off/notes"));
        let _ = fs::remove_dir_all(&top);
    }

    #[test]
    fn a_skill_of_claude_s_is_copied_for_antigravity_as_its_guide_asks() {
        let top = top();
        let homes = homes_under(&top);
        let original = "---\nname: Graph Maker\nallowed-tools: Bash, Read\ndisable-model-invocation: true\nlicense: MIT\nmetadata:\n  version: 2\n---\n# Graph\n\nRun the Bash tool on scripts/map.py, then read the map.\n";
        skill_at(&homes.claude.join("skills/graph"), original);
        fs::create_dir_all(homes.claude.join("skills/graph/scripts")).unwrap();
        fs::write(homes.claude.join("skills/graph/scripts/map.py"), "print('map')").unwrap();
        let skill = list(&homes, &[]).remove(0);
        assert_eq!(antigravity_place(&homes, &skill, &[]), Some(homes.gemini.join("config/skills/graph")));

        let copied = copy_to_antigravity(&homes, &skill, &[]).unwrap();
        assert_eq!(copied.folder, homes.gemini.join("config/skills/graph"));
        assert_eq!(fs::read_to_string(copied.folder.join("scripts/map.py")).unwrap(), "print('map')", "copied whole");
        let written = fs::read_to_string(copied.folder.join("SKILL.md")).unwrap();
        assert_eq!(written, "---\nname: graph\ndescription: \"Run the Bash tool on scripts/map.py, then read the map.\"\nlicense: MIT\nmetadata:\n  version: 2\n---\n# Graph\n\nRun the Bash tool on scripts/map.py, then read the map.\n",
                   "named for its folder, a purpose from its first lines, Claude's own fields out, the rest kept");
        assert_eq!(copied.to_check, vec!["Bash tool"], "what to read again");
        assert_eq!(fs::read_to_string(skill.folder.join("SKILL.md")).unwrap(), original, "the original untouched");
        let read_back = list(&homes, &[]).into_iter().find(|s| s.tool == Tool::Antigravity).unwrap();
        assert_eq!((read_back.name.as_str(), read_back.description.as_str()), ("graph", "Run the Bash tool on scripts/map.py, then read the map."));

        // Never twice, nor over one put aside.
        assert!(copy_to_antigravity(&homes, &skill, &[]).is_err());
        set(&read_back, false).unwrap();
        assert_eq!(antigravity_place(&homes, &skill, &[]), Some(homes.gemini.join("config/skills-off/graph")));
        assert!(copy_to_antigravity(&homes, &skill, &[]).is_err());

        // A project's goes into the same project, with its own purpose kept.
        let game = top.join("game");
        skill_at(&game.join(".claude/skills/luau"), "---\nname: luau-style\ndescription: How we write \"Luau\"\n---\nUse tabs.\n");
        let projects = [("Game".to_owned(), game.clone())];
        let luau = list(&homes, &projects).into_iter().find(|s| s.name == "luau-style").unwrap();
        let copied = copy_to_antigravity(&homes, &luau, &projects).unwrap();
        assert_eq!(copied.folder, game.join(".agents/skills/luau"));
        assert!(copied.to_check.is_empty());
        assert_eq!(fs::read_to_string(copied.folder.join("SKILL.md")).unwrap(), "---\nname: luau\ndescription: \"How we write \\\"Luau\\\"\"\n---\nUse tabs.\n");

        // The account's and Antigravity's own are not copied.
        skill_at(&homes.claude.join("skills/synced/b/docx"), "---\nname: docx\n---\n");
        let found = list(&homes, &projects);
        assert!(copy_to_antigravity(&homes, found.iter().find(|s| s.place == Place::Account).unwrap(), &projects).is_err());
        assert!(copy_to_antigravity(&homes, found.iter().find(|s| s.tool == Tool::Antigravity).unwrap(), &projects).is_err());
        let _ = fs::remove_dir_all(&top);
    }
}
