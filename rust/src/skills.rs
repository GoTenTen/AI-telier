//! Claude Code's skills on this PC: the player's own, each project's, and the
//! ones the Claude account brings. A skill of one's own is turned off by moving
//! its folder beside the others, into `skills-off`, where Claude Code never
//! looks; turned on again by moving it back. Nothing else is changed, and the
//! account's skills, kept in step by the Claude app, are only shown.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Where a skill comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// `~/.claude/skills`: for every project.
    Mine,
    /// `<project>/.claude/skills`: for this project only.
    Project(String),
    /// Brought by the Claude account: shown, never moved.
    Account,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub folder: PathBuf,
    pub place: Place,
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
               "place": place, "project": project, "on": self.on})
    }
}

const ON: &str = "skills";
const OFF: &str = "skills-off";

/// Every skill: the player's, then each project's, then the account's; by name in each.
pub fn list(claude_home: &Path, projects: &[(String, PathBuf)]) -> Vec<Skill> {
    let mut found = Vec::new();
    read_pair(claude_home, &Place::Mine, &mut found);
    for (name, path) in projects {
        read_pair(&path.join(".claude"), &Place::Project(name.clone()), &mut found);
    }
    // The account's: skills/synced/<bucket>/<skill>.
    let mut account = Vec::new();
    for bucket in folders(&claude_home.join(ON).join("synced")) {
        for folder in folders(&bucket) {
            if let Some(skill) = read(&folder, Place::Account, true) {
                account.push(skill);
            }
        }
    }
    account.sort_by_key(|s| s.name.to_lowercase());
    account.dedup_by(|a, b| a.name == b.name);
    found.extend(account);
    found
}

fn read_pair(top: &Path, place: &Place, found: &mut Vec<Skill>) {
    let mut here = Vec::new();
    for (sub, on) in [(ON, true), (OFF, false)] {
        for folder in folders(&top.join(sub)) {
            if let Some(skill) = read(&folder, place.clone(), on) {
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

/// A skill is a folder with a SKILL.md: its name and what it is for, from the
/// lines at its top between `---`; the folder's name when it has none.
fn read(folder: &Path, place: Place, on: bool) -> Option<Skill> {
    let text = fs::read_to_string(folder.join("SKILL.md")).ok()?;
    let mut name = String::new();
    let mut description = String::new();
    let mut lines = text.lines();
    if lines.next().map(str::trim) == Some("---") {
        for line in lines {
            if line.trim() == "---" {
                break;
            }
            if let Some(value) = line.strip_prefix("name:") {
                name = unquote(value);
            } else if let Some(value) = line.strip_prefix("description:") {
                description = unquote(value);
            }
        }
    }
    if name.is_empty() {
        name = folder.file_name()?.to_string_lossy().into_owned();
    }
    Some(Skill { name, description, folder: folder.to_path_buf(), place, on })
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

    #[test]
    fn every_skill_is_found_with_its_name_and_purpose() {
        let top = top();
        let home = top.join("claude");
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

        let found = list(&home, &[("Game".to_owned(), game.clone())]);
        let names: Vec<(&str, &Place, bool)> = found.iter().map(|s| (s.name.as_str(), &s.place, s.on)).collect();
        assert_eq!(names, vec![
            ("graphify", &Place::Mine, true),
            ("plain", &Place::Mine, true),
            ("resting", &Place::Mine, false),
            ("luau-style", &Place::Project("Game".to_owned()), true),
            ("docx", &Place::Account, true),
        ], "the player's, the project's, then the account's once");
        assert_eq!(found[0].description, "A map of the code", "unquoted");
        assert_eq!(found[1].description, "");
        assert_eq!(unquote(r#""say \"hi\" to C:\\x""#), r#"say "hi" to C:\x"#);
        assert_eq!(unquote("'it''s here'"), "it's here");
        assert_eq!(unquote("  plain words "), "plain words");
        assert_eq!(found[0].to_json()["place"], "mine");
        assert_eq!(found[3].to_json()["project"], "Game");
        assert!(list(&top.join("nowhere"), &[]).is_empty());
        let _ = fs::remove_dir_all(&top);
    }

    #[test]
    fn a_skill_is_turned_off_and_on_by_moving_its_folder() {
        let top = top();
        let home = top.join("claude");
        skill_at(&home.join("skills/graph"), "---\nname: graphify\n---\nbody");
        let skill = list(&home, &[]).remove(0);

        let moved = set(&skill, false).unwrap();
        assert_eq!(moved, home.join("skills-off/graph"));
        assert!(!home.join("skills/graph").exists() && moved.join("SKILL.md").exists(), "moved whole");
        let off = list(&home, &[]).remove(0);
        assert!(!off.on);
        assert_eq!(set(&off, false).unwrap(), moved, "already off: nothing moves");

        let back = set(&off, true).unwrap();
        assert_eq!(back, home.join("skills/graph"));
        assert_eq!(fs::read_to_string(back.join("SKILL.md")).unwrap(), "---\nname: graphify\n---\nbody", "kept as it was");

        // Never over another of the same folder name.
        skill_at(&home.join("skills-off/graph"), "---\nname: other\n---\n");
        let on = list(&home, &[]).into_iter().find(|s| s.on).unwrap();
        assert!(set(&on, false).is_err());
        assert!(home.join("skills/graph/SKILL.md").exists(), "left where it was");

        // The account's are only shown.
        skill_at(&home.join("skills/synced/b/docx"), "---\nname: docx\n---\n");
        let account = list(&home, &[]).into_iter().find(|s| s.place == Place::Account).unwrap();
        assert!(set(&account, false).is_err());
        assert!(account.folder.exists());
        let _ = fs::remove_dir_all(&top);
    }
}
