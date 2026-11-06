//! Where the Atelier keeps things, and its settings (config.json).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::system::home;

/// Its own port: the Python Atelier (7878) may still run next to it.
pub const DEFAULT_PORT: u16 = 7879;
const OLD_DATA: &str = r"C:\Dev\Atelier\data";

/// Everything sits under ~/.atelier, away from any project: Claude Code and
/// OpenCode read the instructions of every folder above the one they start in.
#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    pub agents_work: PathBuf,
    pub tasks_work: PathBuf,
    pub help: PathBuf,
    pub usage: PathBuf,
    pub images: PathBuf,
}

impl Paths {
    pub fn under(top: &Path) -> Self {
        Self {
            data: top.join("app"),
            agents_work: top.join("agents"),
            tasks_work: top.join("work"),
            help: top.join("help"),
            usage: top.join("usage"),
            images: top.join("images"),
        }
    }

    pub fn standard() -> Self {
        Self::under(&home().join(".atelier"))
    }
}

pub fn defaults() -> Value {
    let opencode = [
        std::env::current_exe().ok().and_then(|exe| exe.parent().map(|f| f.join("vendor/opencode/opencode.exe"))),
        Some(PathBuf::from(r"C:\Dev\Atelier\vendor\opencode\opencode.exe")),
    ]
    .into_iter()
    .flatten()
    .find(|path| path.is_file())
    .or_else(|| crate::system::on_path("opencode"))
    .map(|path| path.to_string_lossy().into_owned())
    .unwrap_or_default();
    // Where npm puts it with Node's installer, then with Node unpacked for one user.
    let gemini = [("APPDATA", r"npm\gemini.cmd"), ("LOCALAPPDATA", r"Programs\nodejs\gemini.cmd")]
        .into_iter()
        .filter_map(|(folder, file)| std::env::var_os(folder).map(|folder| PathBuf::from(folder).join(file)))
        .find(|path| path.is_file())
        .or_else(|| crate::system::on_path("gemini"))
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    json!({
        "port": DEFAULT_PORT,
        "projects": {},
        "ollama": {"url": "http://127.0.0.1:11434", "model": "hf.co/ornith-ai/Ornith-1.5-9B-GGUF:Q5_K_M"},
        // Bonsai's fast file needs PrismML's own llama.cpp; it thinks in circles at its
        // default effort, hence "medium". One agent at a time keeps llama.cpp under 10 GB of
        // the card. Its working memory is stored in 8 bits: 80k tokens in 8.7 GB measured,
        // where 40k in 16 bits took 8.5 GB and was too small (OpenCode summed up the
        // conversation every few files and the agent read them again, never writing).
        "llama": {"server": "C:/Dev/tools-ext/llama-prism/llama-server.exe",
                  "model": "C:/Dev/tools-ext/models/Ternary-Bonsai-2-27B-PTQ1_0.gguf",
                  "args": ["--reasoning-effort", "medium", "-fa", "on", "-ctk", "q8_0", "-ctv", "q8_0"],
                  "port": 8080, "parallel": 1, "context": 81920},
        "opencode": opencode,
        "helper_model": "opus",
        "claude": home().join(".local").join("bin").join("claude.exe").to_string_lossy(),
        "gemini": gemini,
        // Extra signed-in accounts, each with a login folder of its own.
        "accounts": [],
        "settings": {"claude_model": "", "claude_effort": "", "agent_effort": "medium", "project": "", "account": "claude",
                     "super_account": "gemini", "super_limit": "2"},
    })
}

/// Reads config.json, adding what a file from an older version lacks.
pub fn load(paths: &Paths) -> Value {
    let _ = fs::create_dir_all(&paths.data);
    let path = paths.data.join("config.json");
    if !path.exists() {
        import_old(paths);
    }
    let mut config: Value = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    merge(&mut config, &defaults());
    // Saved before Gemini CLI was installed: look for it again.
    if config["gemini"] == "" {
        config["gemini"] = defaults()["gemini"].clone();
    }
    if !path.exists() {
        let _ = write(&path, &config);
    }
    config
}

fn merge(config: &mut Value, defaults: &Value) {
    let (Some(config), Some(defaults)) = (config.as_object_mut(), defaults.as_object()) else { return };
    for (key, value) in defaults {
        match config.get_mut(key) {
            None => {
                config.insert(key.clone(), value.clone());
            }
            Some(own) if key == "settings" => merge(own, value),
            Some(_) => {}
        }
    }
}

/// The first start takes over the Python Atelier's projects and tasks.
fn import_old(paths: &Paths) {
    import_from(Path::new(OLD_DATA), paths);
}

pub fn import_from(old: &Path, paths: &Paths) {
    if let Some(mut config) = fs::read_to_string(old.join("config.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
    {
        let map = config.as_object_mut().expect("checked just above");
        map.remove("port");
        map.remove("opencode"); // its path is worked out again, here and on another PC
        let _ = write(&paths.data.join("config.json"), &config);
    }
    let _ = fs::copy(old.join("tasks.json"), paths.data.join("tasks.json"));
}

pub fn write(path: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(path, serde_json::to_string_pretty(value).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("atelier-config-{name}-{}", crate::system::random_id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn an_older_file_gets_the_new_keys_and_keeps_its_own() {
        let top = temp("merge");
        let paths = Paths::under(&top);
        write(&paths.data.join("config.json"),
              &json!({"projects": {"Game": {"path": "C:/Game"}}, "settings": {"claude_model": "opus"}})).unwrap();
        let config = load(&paths);
        assert_eq!(config["projects"]["Game"]["path"], "C:/Game");
        assert_eq!(config["settings"]["claude_model"], "opus");
        assert_eq!(config["settings"]["agent_effort"], "medium", "a key added since");
        assert_eq!(config["port"], DEFAULT_PORT);
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn the_python_ateliers_data_is_taken_over_once() {
        let top = temp("import");
        let old = top.join("old");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("config.json"), r#"{"port": 7878, "opencode": "X", "projects": {"Old": {"path": "C:/Old"}}}"#).unwrap();
        fs::write(old.join("tasks.json"), "[]").unwrap();
        let paths = Paths::under(&top.join("new"));
        fs::create_dir_all(&paths.data).unwrap();
        import_from(&old, &paths);
        let config = load(&paths);
        assert_eq!(config["projects"]["Old"]["path"], "C:/Old");
        assert_eq!(config["port"], DEFAULT_PORT, "not the Python Atelier's port");
        assert_ne!(config["opencode"], "X");
        assert!(paths.data.join("tasks.json").is_file());
        fs::remove_dir_all(top).unwrap();
    }
}
