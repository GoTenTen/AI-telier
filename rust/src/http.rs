//! The bare minimum of HTTP, on this PC only: a client for the local model and
//! Rojo, a server for the conductors' tools (mcp.rs). No library for so little.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

const BODY_LIMIT: usize = 200 * 1024 * 1024;

/// (status, body). HTTP/1.0 so that nobody answers in chunks.
pub fn request(url: &str, body: Option<&str>, timeout: Duration) -> Result<(u16, String), String> {
    let rest = url.strip_prefix("http://").ok_or_else(|| format!("not a local address: {url}"))?;
    let (host, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".to_owned()));
    let address: SocketAddr = host.replace("localhost", "127.0.0.1").parse().map_err(|_| format!("bad address: {host}"))?;
    let mut stream = TcpStream::connect_timeout(&address, timeout).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
    stream.set_write_timeout(Some(timeout)).map_err(|e| e.to_string())?;
    let verb = if body.is_some() { "POST" } else { "GET" };
    let payload = body.unwrap_or("");
    let head = format!(
        "{verb} {path} HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        payload.len()
    );
    stream.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
    stream.write_all(payload.as_bytes()).map_err(|e| e.to_string())?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&answer);
    let (head, body) = text.split_once("\r\n\r\n").ok_or("no answer")?;
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or("no status")?;
    Ok((status, body.to_owned()))
}

pub fn get_ok(url: &str, timeout: Duration) -> bool {
    matches!(request(url, None, timeout), Ok((200, _)))
}

pub type Route = dyn Fn(&str, &[String], Value) -> (u16, Value) + Send + Sync;

pub struct Server {
    pub port: u16,
}

/// Fails when the port is taken: Windows does not let two programs share it
/// here, so a second Atelier learns that the first one is running.
pub fn serve(port: u16, route: Arc<Route>) -> std::io::Result<Server> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let route = route.clone();
            std::thread::spawn(move || {
                let _ = answer(stream, &route);
            });
        }
    });
    Ok(Server { port })
}

fn answer(mut stream: TcpStream, route: &Arc<Route>) -> std::io::Result<()> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        let read = stream.read(&mut chunk)?;
        if read == 0 || bytes.len() > 64 * 1024 {
            return Ok(());
        }
        bytes.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&bytes[..head_end]).into_owned();
    let mut lines = head.lines();
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let (method, target) = (first.next().unwrap_or("").to_owned(), first.next().unwrap_or("/").to_owned());
    let mut length = 0usize;
    let mut from_a_page = false;
    for line in lines {
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
        from_a_page |= lower.starts_with("origin:");
    }
    if length > BODY_LIMIT {
        return respond(&mut stream, 400, &json!({"error": "too big"}));
    }
    // Read what was sent even when the route needs none of it: on Windows,
    // closing with it unread resets the connection.
    let mut body = bytes[head_end + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    // Only programs on this PC talk to it. A web page in a browser would send
    // an Origin: without this, any site could start tasks here.
    if from_a_page {
        return respond(&mut stream, 403, &json!({"error": "not from a web page"}));
    }
    let parts: Vec<String> =
        target.split('?').next().unwrap_or("").split('/').filter(|p| !p.is_empty()).map(unquote).collect();
    let payload = if body.is_empty() { Ok(json!({})) } else { serde_json::from_slice(&body) };
    let (status, value) = match payload {
        Ok(value) => route(&method, &parts, value),
        Err(_) => (400, json!({"error": "bad JSON"})),
    };
    respond(&mut stream, status, &value)
}

fn respond(stream: &mut TcpStream, status: u16, value: &Value) -> std::io::Result<()> {
    let body = value.to_string();
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())
}

pub fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let pair = (bytes[at] == b'%' && at + 2 < bytes.len() + 0)
            .then(|| text.get(at + 1..at + 3).and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        if let Some(byte) = pair {
            out.push(byte);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> u16 {
        let route: Arc<Route> = Arc::new(|method, parts, body| {
            if parts == ["boom"] {
                return (400, json!({"error": "nope"}));
            }
            (200, json!({"method": method, "parts": parts, "body": body}))
        });
        serve(0, route).unwrap().port
    }

    #[test]
    fn get_and_post_round_trip() {
        let port = server();
        let wait = Duration::from_secs(5);
        let (status, text) = request(&format!("http://127.0.0.1:{port}/api/project/La%20Menace?x=1"), None, wait).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(status, 200);
        assert_eq!(value["method"], "GET");
        assert_eq!(value["parts"], json!(["api", "project", "La Menace"]));
        let (_, text) = request(&format!("http://127.0.0.1:{port}/x"), Some(r#"{"é": 1}"#), wait).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!((value["method"].as_str(), value["body"]["é"].as_i64()), (Some("POST"), Some(1)));
        let (status, _) = request(&format!("http://127.0.0.1:{port}/boom"), None, wait).unwrap();
        assert_eq!(status, 400);
    }

    #[test]
    fn bad_json_and_web_pages_are_refused() {
        let port = server();
        let wait = Duration::from_secs(5);
        let (status, _) = request(&format!("http://127.0.0.1:{port}/x"), Some("{oops"), wait).unwrap();
        assert_eq!(status, 400);
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(b"POST /x HTTP/1.0\r\nOrigin: https://example.com\r\nContent-Length: 2\r\n\r\n{}").unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        assert!(text.starts_with("HTTP/1.1 403"), "{text}");
    }

    #[test]
    fn one_atelier_per_port() {
        let port = server();
        let route: Arc<Route> = Arc::new(|_, _, _| (200, json!({})));
        assert!(serve(port, route).is_err(), "the second one must learn the first is there");
    }

    #[test]
    fn nothing_listening_is_an_error_not_a_hang() {
        assert!(request("http://127.0.0.1:1/x", None, Duration::from_secs(2)).is_err());
        assert!(!get_ok("http://127.0.0.1:1/x", Duration::from_secs(2)));
    }

    #[test]
    fn names_with_accents_decode() {
        assert_eq!(unquote("caf%C3%A9%20noir"), "café noir");
        assert_eq!(unquote("100%"), "100%");
        assert_eq!(unquote("%zz"), "%zz");
    }
}
