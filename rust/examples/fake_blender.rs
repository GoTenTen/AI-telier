//! Stands in for Blender in the tests. With `-b` it "installs" the add-on: it
//! checks the file it is handed and says so, as the real install script does.
//! Without, it opens after a moment and answers like the add-on on `BLENDER_PORT`,
//! until asked to `quit` or after 20 s without a word.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-b") {
        let addon = std::env::var("ATELIER_ADDON").map(std::fs::read_to_string).ok().and_then(Result::ok).unwrap_or_default();
        if addon.contains("\"name\": \"MCP for Blender\"") && std::env::var("BLENDERMCP_NO_UPDATE_CHECK").is_ok() {
            println!("BlenderMCP addon registered\nATELIER-ADDON-OK");
        } else {
            println!("ATELIER-ADDON-OFF");
        }
        return;
    }
    let port: u16 = std::env::var("BLENDER_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(9876);
    std::thread::sleep(Duration::from_millis(800)); // its window takes a moment
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut last = Instant::now();
    while last.elapsed() < Duration::from_secs(20) {
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(20));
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
        let answer = match command["type"].as_str().unwrap_or("") {
            "" => continue, // a knock, to see if it listens
            "quit" => return,
            "get_scene_info" => json!({"status": "success", "result": {"name": "Scene", "object_count": 1, "objects": [{"name": "Cube"}]}}),
            "execute_code" => json!({"status": "success", "result": {"executed": true, "result": "ran\n"}}),
            _ => json!({"status": "error", "message": "Unknown command type"}),
        };
        let _ = stream.write_all(answer.to_string().as_bytes());
    }
}
