//! The local model: llama.cpp when it is there, Ollama otherwise. One model
//! loaded, ever, and only when the player asks: it takes the graphics card.

use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};

use crate::http::{get_ok, request};
use crate::system::quiet;

struct State {
    kind: String, // off, starting, llama.cpp, ollama, none
    url: String,
    note: String,
    process: Option<Child>,
}

/// Which model, from where: what the player chose in the Model tab.
#[derive(Clone)]
struct Setup {
    config: Value,
    model: String,
    file: Option<String>,
}

impl Setup {
    fn from(config: &Value) -> Self {
        let model_file = config["llama"]["model"].as_str().unwrap_or("");
        let file = (!model_file.is_empty() && Path::new(model_file).is_file()).then(|| model_file.to_owned());
        let model = match &file {
            Some(file) => Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            None => config["ollama"]["model"].as_str().unwrap_or("").to_owned(),
        };
        Self { config: config.clone(), model, file }
    }
}

pub struct Backend {
    setup: Mutex<Setup>,
    state: Mutex<State>,
}

impl Backend {
    pub fn new(config: &Value) -> Self {
        let state = State { kind: "off".to_owned(), url: String::new(), note: "modèle arrêté".to_owned(), process: None };
        Self { setup: Mutex::new(Setup::from(config)), state: Mutex::new(state) }
    }

    /// Takes another model, for the next start: the one loaded, if any, stays until stopped.
    pub fn reconfigure(&self, config: &Value) {
        *self.setup.lock().unwrap() = Setup::from(config);
    }

    /// The model's name: its file's, or Ollama's.
    pub fn model(&self) -> String {
        self.setup.lock().unwrap().model.clone()
    }

    pub fn kind(&self) -> String {
        self.state.lock().unwrap().kind.clone()
    }

    pub fn url(&self) -> String {
        self.state.lock().unwrap().url.clone()
    }

    pub fn ready(&self) -> bool {
        matches!(self.kind().as_str(), "llama.cpp" | "ollama")
    }

    pub fn starting(&self) -> bool {
        self.kind() == "starting"
    }

    pub fn view(&self) -> Value {
        let state = self.state.lock().unwrap();
        json!({"kind": state.kind, "note": state.note, "model": self.model()})
    }

    fn set(&self, kind: &str, url: &str, note: &str) {
        let mut state = self.state.lock().unwrap();
        state.kind = kind.to_owned();
        state.url = url.to_owned();
        state.note = note.to_owned();
    }

    pub fn mark_starting(&self) {
        self.set("starting", "", "démarrage du modèle…");
    }

    /// For the tests: as if a model were loaded.
    pub fn pretend(&self, kind: &str, url: &str) {
        self.set(kind, url, "");
    }

    fn ollama_url(&self) -> String {
        self.setup.lock().unwrap().config["ollama"]["url"].as_str().unwrap_or("").to_owned()
    }

    /// The model file Ollama already downloaded, so llama.cpp needs no copy.
    fn ollama_blob(&self) -> Option<String> {
        let done = quiet("ollama").args(["show", "--modelfile", &self.model()]).stdin(Stdio::null()).output().ok()?;
        String::from_utf8_lossy(&done.stdout).lines().find_map(|line| {
            let path = line.strip_prefix("FROM ")?.trim();
            Path::new(path).is_file().then(|| path.to_owned())
        })
    }

    /// Frees the card if Ollama holds the model. Only then: asked to unload a
    /// model it does not hold, Ollama would first load it.
    fn unload_ollama(&self) {
        let wait = Duration::from_secs(3);
        let Ok((200, text)) = request(&format!("{}/api/ps", self.ollama_url()), None, wait) else { return };
        let Ok(loaded) = serde_json::from_str::<Value>(&text) else { return };
        let model = self.model();
        let holds = loaded["models"].as_array().is_some_and(|models| {
            models.iter().any(|m| m["name"] == model.as_str() || m["model"] == model.as_str())
        });
        if holds {
            let body = json!({"model": model, "keep_alive": 0}).to_string();
            let _ = request(&format!("{}/api/generate", self.ollama_url()), Some(&body), Duration::from_secs(30));
        }
    }

    pub fn start(&self) {
        self.mark_starting();
        let setup = self.setup.lock().unwrap().clone();
        let llama = &setup.config["llama"];
        let port = llama["port"].as_u64().unwrap_or(8080);
        let url = format!("http://127.0.0.1:{port}");
        let wait = Duration::from_secs(3);
        // A llama.cpp already on the port (an Atelier that did not stop): use it.
        // Starting another would load the model a second time.
        if get_ok(&format!("{url}/health"), wait) {
            self.set("llama.cpp", &url, "llama.cpp, déjà lancé");
            return;
        }
        let server = llama["server"].as_str().unwrap_or("");
        let blob = if Path::new(server).is_file() { setup.file.clone().or_else(|| self.ollama_blob()) } else { None };
        if let Some(blob) = blob {
            self.unload_ollama();
            let parallel = llama["parallel"].as_u64().unwrap_or(1);
            let args: Vec<String> = llama["args"].as_array().map(|items| {
                items.iter().filter_map(Value::as_str).map(str::to_owned).collect()
            }).unwrap_or_default();
            let started = quiet(server)
                .args(["-m", &blob, "--port", &port.to_string(), "--host", "127.0.0.1", "-ngl", "99"])
                .args(["--parallel", &parallel.to_string(), "-c", &llama["context"].as_u64().unwrap_or(81920).to_string()])
                .args(["--kv-unified", "--jinja"])
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            if let Ok(child) = started {
                {
                    let mut state = self.state.lock().unwrap();
                    state.process = Some(child);
                    state.url = url.clone();
                }
                for _ in 0..120 {
                    if get_ok(&format!("{url}/health"), wait) {
                        let note = if parallel > 1 { format!("llama.cpp, {parallel} agents en même temps") } else { "llama.cpp, un agent à la fois".to_owned() };
                        self.set("llama.cpp", &url, &note);
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
                self.stop();
            }
        }
        if setup.model.is_empty() {
            self.set("none", "", "pas de modèle local : choisis-en un dans l'onglet Modèle");
        } else if get_ok(&format!("{}/api/tags", self.ollama_url()), wait) {
            self.set("ollama", &self.ollama_url(), "Ollama, les agents passent un par un");
        } else {
            self.set("none", "", "pas de modèle local : choisis un fichier .gguf dans l'onglet Modèle, ou lance Ollama");
        }
    }

    pub fn stop(&self) {
        let mut state = self.state.lock().unwrap();
        if let Some(mut child) = state.process.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        state.kind = "off".to_owned();
        state.url.clear();
        state.note = "modèle arrêté".to_owned();
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{Route, serve};
    use std::sync::Arc;

    fn config(port: u16, ollama: u16) -> Value {
        json!({"llama": {"server": "no-such-server.exe", "model": "no-such-model.gguf", "port": port, "parallel": 1, "context": 1000, "args": []},
               "ollama": {"url": format!("http://127.0.0.1:{ollama}"), "model": "m"}})
    }

    #[test]
    fn nothing_starts_by_itself() {
        let backend = Backend::new(&config(1, 1));
        assert_eq!(backend.kind(), "off");
        assert!(!backend.ready());
        assert_eq!(backend.model(), "m", "no model file: Ollama's");
    }

    #[test]
    fn a_running_model_is_reused_not_loaded_twice() {
        let route: Arc<Route> = Arc::new(|_, _, _| (200, json!({})));
        let server = serve(0, route).unwrap();
        let backend = Backend::new(&config(server.port, 1));
        backend.start();
        assert_eq!(backend.kind(), "llama.cpp");
        assert_eq!(backend.url(), format!("http://127.0.0.1:{}", server.port));
        assert!(backend.state.lock().unwrap().process.is_none(), "nothing started, so nothing to stop");
        backend.stop();
        assert_eq!(backend.kind(), "off");
    }

    #[test]
    fn another_model_is_taken_for_the_next_start() {
        let backend = Backend::new(&config(1, 1));
        let file = std::env::temp_dir().join(format!("atelier-{}-Mon-Modele-Q4.gguf", std::process::id()));
        std::fs::write(&file, b"gguf").unwrap();
        let mut other = config(1, 1);
        other["llama"]["model"] = json!(file.to_string_lossy());
        backend.reconfigure(&other);
        assert!(backend.model().ends_with("Mon-Modele-Q4"), "{}", backend.model());
        let _ = std::fs::remove_file(file);

        // Neither a file nor an Ollama model: it says where to choose one.
        let mut none = config(1, 1);
        none["ollama"]["model"] = json!("");
        backend.reconfigure(&none);
        backend.start();
        assert!(backend.view()["note"].as_str().unwrap().contains("onglet Modèle"));
    }

    #[test]
    fn no_model_anywhere_says_so() {
        let backend = Backend::new(&config(1, 1));
        backend.start();
        assert_eq!(backend.kind(), "none");
        assert!(backend.view()["note"].as_str().unwrap().contains("pas de modèle"));
    }
}
