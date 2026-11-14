//! Stands in for Blender in the tests.
//!
//! - `-b --python-expr`: "installs" the add-on, checking the file it is handed, as
//!   the real install script does.
//! - `-b [scene] --python <script>`: Blender without a window, for the panel. It
//!   answers like `atelier_view.py`: pictures of one colour that changes with
//!   each change, a count of changes, and the scene "saved" to `ATELIER_SCENE`
//!   as that count.
//! - Otherwise: Blender's window, which opens after a moment and answers like the
//!   add-on. Its scene is named after the file it was opened with, if any.
//!
//! Each listens on `BLENDER_PORT` until asked to `quit`, or after 20 s without a word.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let background = args.iter().any(|a| a == "-b");
    if background && args.iter().any(|a| a == "--python-expr") {
        let addon = std::env::var("ATELIER_ADDON").map(std::fs::read_to_string).ok().and_then(Result::ok).unwrap_or_default();
        if addon.contains("\"name\": \"MCP for Blender\"") && std::env::var("BLENDERMCP_NO_UPDATE_CHECK").is_ok() {
            println!("BlenderMCP addon registered\nATELIER-ADDON-OK");
        } else {
            println!("ATELIER-ADDON-OFF");
        }
        return;
    }
    let port: u16 = std::env::var("BLENDER_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(9876);
    let opened = args.iter().find(|a| a.ends_with(".blend")).cloned();
    if background {
        hidden(port, opened);
    } else {
        window(port, opened);
    }
}

/// Serves until told to stop or left alone for 20 s: `answer` says what to send
/// back, or None to stop after sending `{}`.
fn serve(port: u16, mut answer: impl FnMut(&Value) -> Option<Value>) {
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut last = Instant::now();
    while last.elapsed() < Duration::from_secs(20) {
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        last = Instant::now();
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut said = Vec::new();
        let mut chunk = [0u8; 4096];
        let command: Value = loop {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break Value::Null,
                Ok(read) => said.extend_from_slice(&chunk[..read]),
            }
            if let Ok(command) = serde_json::from_slice(&said) {
                break command;
            }
        };
        if command.is_null() {
            continue; // a knock, to see if it listens
        }
        match answer(&command) {
            Some(answer) => { let _ = stream.write_all(answer.to_string().as_bytes()); }
            None => {
                let _ = stream.write_all(json!({"status": "success", "result": {}}).to_string().as_bytes());
                return;
            }
        }
    }
}

fn window(port: u16, opened: Option<String>) {
    println!("Blender window on {}", opened.as_deref().unwrap_or("its first scene"));
    std::thread::sleep(Duration::from_millis(800)); // its window takes a moment
    if std::env::var_os("FAKE_BLENDER_CLOSE").is_some() {
        return; // closed by the player before its add-on linked
    }
    let name = opened.as_deref().and_then(|f| std::path::Path::new(f).file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Scene".to_owned());
    serve(port, |command| match command["type"].as_str().unwrap_or("") {
        "quit" => None,
        "get_scene_info" => Some(json!({"status": "success", "result": {"name": name, "object_count": 1, "objects": [{"name": "Cube"}]}})),
        "execute_code" => Some(json!({"status": "success", "result": {"executed": true, "result": "ran\n"}})),
        _ => Some(json!({"status": "error", "message": "Unknown command type"})),
    });
}

fn hidden(port: u16, opened: Option<String>) {
    std::thread::sleep(Duration::from_millis(300)); // Blender takes a moment to start
    let scene = std::env::var("ATELIER_SCENE").unwrap_or_default();
    let mut changes: u64 = opened.and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    let save = |changes: u64| {
        if let Some(folder) = std::path::Path::new(&scene).parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = std::fs::write(&scene, changes.to_string());
    };
    serve(port, |command| {
        let params = &command["params"];
        let result = match command["type"].as_str().unwrap_or("") {
            "quit" => return None,
            "atelier_hand_over" => {
                save(changes);
                return None;
            }
            "atelier_changes" => json!({"changes": changes}),
            "get_scene_info" => json!({"name": "Scene", "object_count": changes + 1, "objects": [{"name": "Cube"}]}),
            "execute_code" | "atelier_new" => {
                changes += 1;
                save(changes);
                // The Ai-telier's model saving: its files, as Blender would write them.
                let code = params["code"].as_str().unwrap_or("");
                let start = "folder, name, title, project = ";
                if let Some(line) = code.lines().find(|l| l.starts_with(start))
                    && let Ok(Value::Array(said)) = serde_json::from_str::<Value>(&format!("[{}]", &line[start.len()..])) {
                    let text = |at: usize| said[at].as_str().unwrap_or("").to_owned();
                    let folder = std::path::PathBuf::from(text(0));
                    let _ = std::fs::create_dir_all(&folder);
                    let _ = std::fs::write(folder.join(format!("{}.blend", text(1))), changes.to_string());
                    let _ = std::fs::write(folder.join(format!("{}.fbx", text(1))), "fbx");
                    let meta = json!({"title": text(2), "project": text(3), "updated": changes as f64, "created": 1.0, "triangles": 12, "materials": 1});
                    let _ = std::fs::write(folder.join("meta.json"), meta.to_string());
                }
                json!({"executed": true, "result": "ran\n", "changes": changes})
            }
            "atelier_open" => {
                changes = std::fs::read_to_string(params["filepath"].as_str().unwrap_or("")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
                save(changes);
                json!({"changes": changes})
            }
            "atelier_view" | "get_viewport_screenshot" => {
                let width = params["width"].as_u64().or(params["max_size"].as_u64()).unwrap_or(64) as u32;
                let height = params["height"].as_u64().unwrap_or(width as u64 * 2 / 3) as u32;
                // The colour says which change it shows, and the side it is seen from.
                let yaw = params["yaw"].as_f64().unwrap_or(-45.0).rem_euclid(360.0) as u8;
                let pixel = [(changes * 40 % 256) as u8, yaw, 200, 255];
                let pixels: Vec<u8> = pixel.iter().copied().cycle().take((width * height * 4) as usize).collect();
                let file = std::fs::File::create(params["filepath"].as_str().unwrap()).unwrap();
                let mut encoder = png::Encoder::new(file, width, height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
                json!({"width": width, "height": height, "changes": changes})
            }
            _ => return Some(json!({"status": "error", "message": "Unknown command type"})),
        };
        Some(json!({"status": "success", "result": result}))
    });
}
