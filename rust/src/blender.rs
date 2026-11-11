//! Blender, for the models of the games: where it is, its add-on (MCP for Blender,
//! bundled), and the add-on's own little protocol, spoken directly: one JSON
//! command `{"type", "params"}` on 127.0.0.1, one JSON answer
//! `{"status": "success", "result"}` or `{"status": "error", "message"}`.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::system::quiet;

/// Where the add-on listens, unless told otherwise.
pub const PORT: u16 = 9876;
/// The add-on, as Blender loads it: a single file.
pub const ADDON: &str = include_str!("../assets/blender/blender_mcp.py");
/// Its module name once installed.
pub const ADDON_NAME: &str = "blender_mcp";
/// What the installing script prints once the add-on is in and on.
const INSTALLED: &str = "ATELIER-ADDON-OK";
/// How long installing may take: Blender starts without a window, then stops.
const INSTALL_WAIT: Duration = Duration::from_secs(120);

/// Installs the add-on file given in `ATELIER_ADDON` into Blender's own add-ons
/// folder, turns it on for good, and saves the preferences. Run with `-b`.
const INSTALL_SCRIPT: &str = "import bpy, addon_utils, shutil, os\n\
folder = bpy.utils.user_resource('SCRIPTS', path='addons', create=True)\n\
shutil.copyfile(os.environ['ATELIER_ADDON'], os.path.join(folder, 'blender_mcp.py'))\n\
addon_utils.modules_refresh()\n\
addon_utils.enable('blender_mcp', default_set=True, persistent=True)\n\
bpy.ops.wm.save_userpref()\n\
print('ATELIER-ADDON-OK' if addon_utils.check('blender_mcp')[1] else 'ATELIER-ADDON-OFF')\n";

/// A short mark of the bundled add-on: installed again when it changes.
pub fn addon_mark() -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in ADDON.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Blender's program, the newest found under these folders: each holds one
/// folder per version, with `blender.exe` inside (the zip's layout and the installer's).
pub fn find_in(roots: &[PathBuf]) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = roots.iter()
        .filter_map(|root| std::fs::read_dir(root).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("blender.exe"))
        .filter(|exe| exe.is_file())
        .collect();
    found.sort_by_key(|exe| version_of(exe));
    found.pop()
}

/// The numbers in a version folder's name, to compare them: 5.10 after 5.9.
fn version_of(exe: &Path) -> Vec<u32> {
    let name = exe.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.split(|c: char| !c.is_ascii_digit()).filter_map(|part| part.parse().ok()).collect()
}

/// Where Blender is put on this PC: the Ai-telier's own place first, then the installer's.
pub fn find() -> Option<PathBuf> {
    let mut roots = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Programs").join("Blender"));
    }
    for key in ["ProgramFiles", "ProgramW6432"] {
        if let Some(programs) = std::env::var_os(key) {
            roots.push(PathBuf::from(programs).join("Blender Foundation"));
        }
    }
    find_in(&roots)
}

/// Puts the add-on into Blender and turns it on, with Blender started without a window.
/// `copy` is where the add-on's file is written first, for Blender to take it from.
pub fn install_addon(exe: &Path, copy: &Path) -> Result<(), String> {
    if let Some(folder) = copy.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    std::fs::write(copy, ADDON).map_err(|e| e.to_string())?;
    let mut child = quiet(exe)
        .args(["-b", "--python-exit-code", "1", "--python-expr", INSTALL_SCRIPT])
        .env("ATELIER_ADDON", copy)
        .env("BLENDERMCP_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| format!("Blender ne démarre pas : vérifie qu'il est bien installé ({})", exe.display()))?;
    let mut out = child.stdout.take().expect("piped above");
    let reader = std::thread::spawn(move || {
        let mut said = String::new();
        let _ = out.read_to_string(&mut said);
        said
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() > INSTALL_WAIT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Blender a mis trop longtemps à installer le module".to_owned());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => return Err(error.to_string()),
        }
    }
    let said = reader.join().unwrap_or_default();
    if said.contains(INSTALLED) {
        Ok(())
    } else {
        Err("Blender n'a pas pu activer le module de l'Ai-telier".to_owned())
    }
}

fn address(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// Whether something listens where the add-on would.
pub fn answers(port: u16) -> bool {
    TcpStream::connect_timeout(&address(port), Duration::from_millis(300)).is_ok()
}

/// One command to the add-on, and its result. Blender runs commands one at a
/// time, between two frames of its window, so a long script takes its time.
pub fn command(port: u16, kind: &str, params: Value, wait: Duration) -> Result<Value, String> {
    let closed = || "Blender is not open, or its Ai-telier add-on is not connected: ask the user to open it from the Ai-telier (Connexions tab, « Ouvrir Blender »)".to_owned();
    let mut stream = TcpStream::connect_timeout(&address(port), Duration::from_secs(2)).map_err(|_| closed())?;
    stream.set_read_timeout(Some(Duration::from_millis(200))).map_err(|e| e.to_string())?;
    stream.write_all(json!({"type": kind, "params": params}).to_string().as_bytes()).map_err(|_| closed())?;
    let started = Instant::now();
    let mut said = Vec::new();
    let mut chunk = [0u8; 65536];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Err("Blender closed the connection before answering".to_owned()),
            Ok(read) => {
                said.extend_from_slice(&chunk[..read]);
                if let Ok(answer) = serde_json::from_slice::<Value>(&said) {
                    return match answer["status"].as_str() {
                        Some("success") => Ok(answer["result"].clone()),
                        _ => Err(answer["message"].as_str().map(str::to_owned).unwrap_or_else(|| answer.to_string())),
                    };
                }
            }
            Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(error) => return Err(error.to_string()),
        }
        if started.elapsed() > wait {
            return Err(format!("Blender did not answer within {} s: it may still be busy", wait.as_secs()));
        }
    }
}

/// The steps of opening Blender for the Ai-telier. All three are seen by the Ai-telier.
pub fn steps(installed: bool, addon: bool, answers: bool) -> Vec<Value> {
    let state = |yes: bool| if yes { "done" } else { "waiting" };
    vec![
        json!({"label": "Blender installé", "state": state(installed),
               "hint": "Introuvable : il s'installe dans AppData\\Local\\Programs\\Blender."}),
        json!({"label": "Module de l'Ai-telier ajouté", "state": state(addon),
               "hint": "L'Ai-telier l'ajoute à Blender, sans fenêtre : quelques secondes."}),
        json!({"label": "Blender ouvert et relié", "state": state(answers),
               "hint": "Blender s'ouvre : le module se relie tout seul une fois la fenêtre là."}),
    ]
}

/// Base64, for a picture handed to Claude.
pub fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let n = (group[0] as u32) << 16 | (*group.get(1).unwrap_or(&0) as u32) << 8 | *group.get(2).unwrap_or(&0) as u32;
        for at in 0..4 {
            if at <= group.len() {
                out.push(TABLE[(n >> (18 - 6 * at) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn base64_as_everyone_writes_it() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe, 0x00]), "//4A");
    }

    #[test]
    fn the_newest_blender_is_found() {
        let top = std::env::temp_dir().join(format!("atelier-blender-{}", crate::system::random_id()));
        let (mine, installer) = (top.join("Programs"), top.join("Blender Foundation"));
        for folder in [mine.join("blender-5.2.3-windows-x64"), mine.join("blender-5.10.0-windows-x64"), installer.join("Blender 4.5"), mine.join("empty-6.0")] {
            std::fs::create_dir_all(&folder).unwrap();
            if !folder.ends_with("empty-6.0") {
                std::fs::write(folder.join("blender.exe"), "").unwrap();
            }
        }
        assert_eq!(find_in(&[mine.clone(), installer.clone()]), Some(mine.join("blender-5.10.0-windows-x64").join("blender.exe")), "5.10 after 5.2, a folder without blender.exe left out");
        assert_eq!(find_in(&[installer.clone()]), Some(installer.join("Blender 4.5").join("blender.exe")));
        assert_eq!(find_in(&[top.join("nowhere")]), None);
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn the_addon_is_bundled_and_marked() {
        assert!(ADDON.contains("\"name\": \"MCP for Blender\""));
        assert!(ADDON.contains("BLENDERMCP_NO_UPDATE_CHECK"), "the switch the Ai-telier starts Blender with");
        assert_eq!(addon_mark().len(), 16);
        assert_eq!(addon_mark(), addon_mark());
        assert!(INSTALL_SCRIPT.contains(INSTALLED) && INSTALL_SCRIPT.contains(ADDON_NAME));
    }

    #[test]
    fn the_steps_follow_what_is_seen() {
        let states = |a, b, c| steps(a, b, c).iter().map(|s| s["state"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(states(false, false, false), ["waiting", "waiting", "waiting"]);
        assert_eq!(states(true, true, false), ["done", "done", "waiting"]);
        assert_eq!(states(true, true, true), ["done", "done", "done"]);
    }

    /// Answers like the add-on: the command may come in pieces, the answer too.
    fn fake_addon(answer: impl Fn(&Value) -> Value + Send + 'static) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(4) {
                let mut stream = stream.unwrap();
                let mut said = Vec::new();
                let mut chunk = [0u8; 1024];
                let command = loop {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    if read == 0 {
                        break None; // only a knock, to see if it listens
                    }
                    said.extend_from_slice(&chunk[..read]);
                    if let Ok(command) = serde_json::from_slice::<Value>(&said) {
                        break Some(command);
                    }
                };
                let Some(command) = command else { continue };
                let text = answer(&command).to_string();
                let (first, rest) = text.split_at(text.len() / 2);
                let _ = stream.write_all(first.as_bytes());
                let _ = stream.flush();
                std::thread::sleep(Duration::from_millis(250));
                let _ = stream.write_all(rest.as_bytes());
            }
        });
        port
    }

    #[test]
    fn a_command_gets_its_result_or_its_error() {
        let port = fake_addon(|command| match command["type"].as_str() {
            Some("execute_code") => json!({"status": "success", "result": {"executed": true, "result": format!("ran {}", command["params"]["code"].as_str().unwrap())}}),
            _ => json!({"status": "error", "message": "Unknown command type"}),
        });
        assert!(answers(port));
        let ran = command(port, "execute_code", json!({"code": "print(1)"}), Duration::from_secs(5)).unwrap();
        assert_eq!(ran["result"], "ran print(1)", "an answer in two pieces is read whole");
        assert_eq!(command(port, "nothing", json!({}), Duration::from_secs(5)).unwrap_err(), "Unknown command type");
    }

    #[test]
    fn a_closed_blender_says_how_to_open_it() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // free again at once
        assert!(!answers(port));
        assert!(command(port, "get_scene_info", json!({}), Duration::from_secs(1)).unwrap_err().contains("Ouvrir Blender"));
    }

    #[test]
    fn a_busy_blender_is_given_up_on() {
        let port = fake_addon(|_| {
            std::thread::sleep(Duration::from_secs(3));
            json!({"status": "success", "result": {}})
        });
        let problem = command(port, "execute_code", json!({"code": ""}), Duration::from_secs(1)).unwrap_err();
        assert!(problem.contains("did not answer"), "{problem}");
    }
}
