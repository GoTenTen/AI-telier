//! Where the Atelier keeps things, and its settings (config.json).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::system::{home, now, random_id};

/// Its own port: the Python Atelier (7878) may still run next to it.
pub const DEFAULT_PORT: u16 = 7879;
const OLD_OLLAMA_MODEL: &str = "hf.co/ornith-ai/Ornith-1.5-9B-GGUF:Q5_K_M";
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
    /// Claude Code's own folder, where the player's skills are (~/.claude).
    pub claude_home: PathBuf,
    /// Antigravity's own folder, where its skills are (~/.gemini).
    pub gemini_home: PathBuf,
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
            claude_home: top.join("claude-home"),
            gemini_home: top.join("gemini-home"),
        }
    }

    pub fn standard() -> Self {
        Self { claude_home: home().join(".claude"), gemini_home: home().join(".gemini"), ..Self::under(&home().join(".atelier")) }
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
    // A folder that exists: the desktop app hides new folders of AppData\Local from other programs.
    let antigravity = [("LOCALAPPDATA", r"Programs\agy\bin\agy.exe"), ("LOCALAPPDATA", r"agy\bin\agy.exe")]
        .into_iter()
        .filter_map(|(folder, file)| std::env::var_os(folder).map(|folder| PathBuf::from(folder).join(file)))
        .find(|path| path.is_file())
        .or_else(|| crate::system::on_path("agy"))
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let whisper = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join(r"Programs\whisper");
    json!({
        "port": DEFAULT_PORT,
        "projects": {},
        "ollama": {"url": "http://127.0.0.1:11434", "model": ""},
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
        "antigravity": antigravity,
        "whisper": whisper.join("whisper-cli.exe").to_string_lossy(),
        "whisper_model": whisper.join("ggml-large-v3-turbo-q5_0.bin").to_string_lossy(),
        // Extra signed-in accounts, each with a login folder of its own.
        "accounts": [],
        "settings": {"claude_model": "", "claude_effort": "", "agent_effort": "medium", "project": "", "account": "claude",
                     "super_limit": "2", "super_account": "antigravity", "agy_model": "", "sound_volume": "100", "side": "open"},
    })
}

/// Reads config.json, adding what a file from an older version lacks.
pub fn load(paths: &Paths) -> Value {
    let _ = fs::create_dir_all(&paths.data);
    let path = paths.data.join("config.json");
    if !path.exists() {
        import_old(paths);
    }
    let mut config = read_kept(&path, Value::is_object).unwrap_or_else(|| json!({}));
    forget_gemini(&mut config);
    // Ornith in Ollama was the model by default before the player could choose one:
    // never a choice, so it goes.
    if config["ollama"]["model"] == OLD_OLLAMA_MODEL {
        config["ollama"]["model"] = json!("");
    }
    merge(&mut config, &defaults());
    // Saved before Antigravity CLI was installed: look for it again.
    if config["antigravity"] == "" {
        config["antigravity"] = defaults()["antigravity"].clone();
    }
    if !path.exists() {
        let _ = write(&path, &config);
    }
    config
}

/// Gemini CLI stopped serving personal accounts: what a saved file says of it goes.
fn forget_gemini(config: &mut Value) {
    let Some(fields) = config.as_object_mut() else { return };
    fields.remove("gemini");
    if let Some(accounts) = fields.get_mut("accounts").and_then(Value::as_array_mut) {
        accounts.retain(|account| account["provider"] != "gemini");
    }
    if let Some(settings) = fields.get_mut("settings").and_then(Value::as_object_mut) {
        // What runs the super agents now: only Gemini's old value goes.
        if settings.get("super_account").and_then(Value::as_str).is_some_and(|account| account.starts_with("gemini")) {
            settings.remove("super_account");
        }
        if settings.get("account").and_then(Value::as_str).is_some_and(|account| account.starts_with("gemini")) {
            settings.insert("account".to_owned(), json!("antigravity"));
        }
    }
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

/// Replaces the file as a whole: a cut in the middle leaves the old one.
pub fn write(path: &Path, value: &Value) -> io::Result<()> {
    replace(path, value, true)
}

/// The same without waiting for the disk, for what is saved while the player types.
pub fn write_unflushed(path: &Path, value: &Value) -> io::Result<()> {
    replace(path, value, false)
}

fn replace(path: &Path, value: &Value, flush: bool) -> io::Result<()> {
    let text = serde_json::to_string_pretty(value)?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // A name of its own: two threads may write the same file at once.
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.new", random_id()));
    let fresh = path.with_file_name(name);
    let mut file = fs::File::create_new(&fresh)?;
    let written = file.write_all(text.as_bytes()).and_then(|()| if flush { file.sync_all() } else { Ok(()) });
    drop(file);
    let done = written.and_then(|()| retried(|| fs::rename(&fresh, path)));
    if done.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    done
}

/// Tries again for about 200 ms: an antivirus or a reader may hold a file for a moment.
/// A missing file is said at once.
fn retried<T>(mut action: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for wait in [10, 20, 40, 60, 70] {
        match action() {
            Err(error) if error.kind() != io::ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(wait)),
            done => return done,
        }
    }
    action()
}

/// What a kept file holds, or nothing when there is none. One that cannot be
/// read, or is not what `expected` wants, is put aside: the next save would
/// otherwise overwrite it.
pub fn read_kept(path: &Path, expected: fn(&Value) -> bool) -> Option<Value> {
    match retried(|| fs::read(path)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Ok(bytes) => {
            if let Some(value) = serde_json::from_slice(&bytes).ok().filter(expected) {
                return Some(value);
            }
        }
        Err(_) => {}
    }
    put_aside(path);
    None
}

/// Renames a file beside itself, never over one put aside before.
fn put_aside(path: &Path) {
    let mut seconds = now() as u64;
    let mut aside = path.with_extension(format!("illisible-{seconds}.json"));
    while aside.exists() {
        seconds += 1;
        aside = path.with_extension(format!("illisible-{seconds}.json"));
    }
    let _ = retried(|| fs::rename(path, &aside));
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_old_default_model_goes_and_a_chosen_one_stays() {
        let top = temp("ornith");
        let paths = Paths::under(&top);
        fs::create_dir_all(&paths.data).unwrap();
        fs::write(paths.data.join("config.json"), json!({"ollama": {"model": OLD_OLLAMA_MODEL}}).to_string()).unwrap();
        assert_eq!(load(&paths)["ollama"]["model"], "");
        fs::write(paths.data.join("config.json"), json!({"ollama": {"model": "qwen3:14b"}}).to_string()).unwrap();
        assert_eq!(load(&paths)["ollama"]["model"], "qwen3:14b");
        let _ = fs::remove_dir_all(top);
    }

    #[test]
    fn what_a_saved_file_says_of_gemini_goes() {
        let mut config = json!({"gemini": "C:/old/gemini.cmd",
                                "accounts": [{"id": "gemini-1", "provider": "gemini"}, {"id": "claude-1", "provider": "claude"}],
                                "settings": {"account": "gemini-1", "super_account": "gemini", "agent_effort": "low"}});
        forget_gemini(&mut config);
        assert!(config.get("gemini").is_none());
        assert_eq!(config["accounts"], json!([{"id": "claude-1", "provider": "claude"}]));
        assert_eq!(config["settings"], json!({"account": "antigravity", "agent_effort": "low"}));
        let mut other = json!({"settings": {"account": "claude"}});
        forget_gemini(&mut other);
        assert_eq!(other["settings"]["account"], "claude", "another choice stays");
    }

    use super::*;

    /// The names in a folder, sorted.
    fn files(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_write_replaces_the_file_and_leaves_nothing_else() {
        let top = temp("replace");
        let file = top.join("kept.json");
        write(&file, &json!({"long": "x".repeat(500)})).unwrap();
        write(&file, &json!([1])).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&fs::read_to_string(&file).unwrap()).unwrap(), json!([1]));
        assert_eq!(files(&top), ["kept.json"]);
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_replaced_keeps_its_content() {
        use std::os::windows::fs::OpenOptionsExt;
        let top = temp("held");
        let file = top.join("kept.json");
        fs::write(&file, "[\"old\"]").unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        assert!(write(&file, &json!(["new"])).is_err());
        drop(held);
        assert_eq!(fs::read_to_string(&file).unwrap(), "[\"old\"]");
        assert_eq!(files(&top), ["kept.json"], "no temporary file left");
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn many_writers_of_one_file_leave_a_whole_one() {
        let top = temp("threads");
        let file = top.join("kept.json");
        write(&file, &json!([])).unwrap();
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            let writers: Vec<_> = (0..8).map(|n| {
                let file = &file;
                scope.spawn(move || for _ in 0..30 {
                    // Refused now and then when all push at once: the file stays whole.
                    let _ = write(file, &json!(vec![n; 2000 + n * 500]));
                })
            }).collect();
            scope.spawn(|| while !done.load(std::sync::atomic::Ordering::SeqCst) {
                if let Ok(text) = fs::read_to_string(&file) {
                    assert!(serde_json::from_str::<Value>(&text).is_ok(), "read half written: {} bytes", text.len());
                }
            });
            let results: Vec<_> = writers.into_iter().map(|w| w.join()).collect();
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            results.into_iter().for_each(|r| r.unwrap());
        });
        assert!(serde_json::from_str::<Value>(&fs::read_to_string(&file).unwrap()).is_ok());
        assert_eq!(files(&top), ["kept.json"]);
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn a_broken_config_is_put_aside_and_the_defaults_loaded() {
        let top = temp("broken");
        let paths = Paths::under(&top);
        fs::create_dir_all(&paths.data).unwrap();
        for broken in ["{\"projects\": {\"Game\"", "[1]"] {
            fs::write(paths.data.join("config.json"), broken).unwrap();
            assert_eq!(load(&paths)["port"], DEFAULT_PORT);
            let aside: Vec<String> = files(&paths.data).into_iter().filter(|n| n.starts_with("config.illisible-")).collect();
            assert!(aside.iter().any(|name| fs::read_to_string(paths.data.join(name)).unwrap() == broken), "{aside:?}");
        }
        assert_eq!(files(&paths.data).len(), 3, "both kept, even within one second");
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn a_missing_config_puts_nothing_aside() {
        let top = temp("missing");
        let paths = Paths::under(&top);
        fs::create_dir_all(&paths.data).unwrap();
        fs::write(paths.data.join("tasks.json"), "[]").unwrap(); // as after an import
        load(&paths);
        assert!(files(&paths.data).iter().all(|name| !name.contains("illisible")));
        fs::remove_dir_all(top).unwrap();
    }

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
