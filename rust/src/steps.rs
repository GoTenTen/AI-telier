//! How far an agent is in its task, from the list of steps it ticks itself:
//! Antigravity's own, or the one a Claude session gives with show_steps. Nothing
//! is guessed: without a list there is nothing to show.

use serde_json::{Value, json};

/// The steps of a task: how many are done, and the one it is on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Steps {
    pub done: usize,
    pub total: usize,
    pub title: String,
}

impl Steps {
    /// The list a tool call gives, when it gives one. The calls of both programs
    /// come here under Claude Code's names (see `chat::antigravity_tool`).
    pub fn given(tool: &str, input: &Value) -> Option<Steps> {
        let list = match tool {
            "TodoWrite" => input["steps"].as_array().or_else(|| input["todos"].as_array()),
            "mcp__atelier__show_steps" => input["steps"].as_array(),
            _ => None,
        }?;
        let over = |step: &Value| step["status"] == "done" || step["status"] == "completed";
        let done = list.iter().filter(|step| over(step)).count();
        let on = list.iter().find(|step| step["status"] == "in_progress").or_else(|| list.iter().find(|step| !over(step)));
        let title = on.and_then(|step| step["title"].as_str().or_else(|| step["content"].as_str())).unwrap_or("").trim().to_owned();
        (!list.is_empty()).then_some(Steps { done, total: list.len(), title })
    }

    /// As a session's view carries them.
    pub fn read(value: &Value) -> Option<Steps> {
        let number = |key: &str| value[key].as_u64().map(|n| n as usize);
        Some(Steps { done: number("done")?, total: number("total").filter(|total| *total > 0)?, title: value["title"].as_str().unwrap_or("").to_owned() })
    }

    pub fn value(&self) -> Value {
        json!({"done": self.done, "total": self.total, "title": self.title})
    }

    pub fn finished(&self) -> bool {
        self.done >= self.total
    }

    pub fn part(&self) -> f32 {
        (self.done as f32 / self.total.max(1) as f32).clamp(0.0, 1.0)
    }

    /// "3 sur 5".
    pub fn count(&self) -> String {
        format!("{} sur {}", self.done, self.total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_are_read_whoever_gives_them() {
        let step = |status: &str, title: &str| json!({"status": status, "title": title});
        let given = Steps::given("mcp__atelier__show_steps", &json!({"steps": [step("done", "Lire"), step("in_progress", "Coder"), step("pending", "Tester")]})).unwrap();
        assert_eq!(given, Steps { done: 1, total: 3, title: "Coder".to_owned() });
        assert_eq!(Steps::read(&given.value()), Some(given.clone()));
        assert!(!given.finished() && given.count() == "1 sur 3");
        let claude = json!({"todos": [{"status": "completed", "content": "Lire"}, {"status": "pending", "content": "Coder"}]});
        assert_eq!(Steps::given("TodoWrite", &claude), Some(Steps { done: 1, total: 2, title: "Coder".to_owned() }), "none begun: the next one");
        assert!(Steps::given("TodoWrite", &json!({"steps": [step("done", "Lire")]})).unwrap().finished());
        // No list: an empty one, another tool, Antigravity looking at a command it runs.
        assert_eq!(Steps::given("TodoWrite", &json!({"steps": []})), None);
        assert_eq!(Steps::given("TodoWrite", &json!({"Action": "status", "TaskId": "x"})), None);
        assert_eq!(Steps::given("Bash", &json!({"steps": [step("done", "Lire")]})), None);
        assert_eq!(Steps::read(&Value::Null), None);
    }
}
