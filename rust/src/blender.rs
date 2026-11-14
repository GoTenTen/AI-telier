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
/// Blender without a window, for the Ai-telier's Blender panel: it speaks as the add-on does.
pub const VIEW: &str = include_str!("../assets/blender/atelier_view.py");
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

/// A Python string, as JSON writes it: Python reads it the same.
fn python_text(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned())
}

/// The script that saves the open scene as a model in `folder`: a copy of the
/// .blend (the scene stays where it is), an FBX for Roblox Studio, and meta.json
/// with its title, its project and what it is made of. It prints meta.json.
pub fn save_code(folder: &std::path::Path, name: &str, title: &str, project: &str) -> String {
    format!(r#"import bpy, json, os, time
folder, name, title, project = {folder}, {name}, {title}, {project}
os.makedirs(folder, exist_ok=True)
bpy.ops.wm.save_as_mainfile(filepath=os.path.join(folder, name + ".blend"), copy=True, check_existing=False)
fbx = os.path.join(folder, name + ".fbx")
try:
    bpy.ops.export_scene.fbx(filepath=fbx, use_selection=False, object_types={{"MESH", "ARMATURE", "EMPTY"}},
                             apply_scale_options="FBX_SCALE_UNITS", bake_space_transform=True)
except Exception as error:
    print("no FBX:", error)
depsgraph = bpy.context.evaluated_depsgraph_get()
triangles, shapes = 0, 0
for obj in bpy.context.scene.objects:
    if obj.type == "MESH" and obj.visible_get():
        shapes += 1
        mesh = obj.evaluated_get(depsgraph).to_mesh()
        mesh.calc_loop_triangles()
        triangles += len(mesh.loop_triangles)
        obj.evaluated_get(depsgraph).to_mesh_clear()
materials = len({{slot.material.name for obj in bpy.context.scene.objects for slot in obj.material_slots if slot.material}})
place = os.path.join(folder, "meta.json")
meta = {{}}
if os.path.exists(place):
    with open(place, encoding="utf-8") as kept:
        meta = json.load(kept)
now = time.time()
meta.setdefault("created", now)
meta.update({{"title": title, "project": project, "updated": now, "triangles": triangles, "materials": materials, "objects": shapes}})
with open(place, "w", encoding="utf-8") as out:
    json.dump(meta, out, ensure_ascii=False, indent=1)
print(json.dumps(meta, ensure_ascii=False))
"#, folder = python_text(&folder.to_string_lossy()), name = python_text(name), title = python_text(title), project = python_text(project))
}

/// Where the panel looks at the scene from: around its middle, in degrees, and how near.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

impl Default for Eye {
    /// Blender's own side: in front, on the right, a little above.
    fn default() -> Self {
        Self { yaw: -45.0, pitch: 22.0, zoom: 1.0 }
    }
}

impl Eye {
    /// Turned by a drag of the pointer, in points.
    pub fn turned(self, right: f32, down: f32) -> Self {
        Self { yaw: (self.yaw - right * 0.5).rem_euclid(360.0), pitch: (self.pitch + down * 0.5).clamp(-85.0, 85.0), ..self }
    }

    /// Nearer for a positive wheel, farther for a negative one.
    pub fn zoomed(self, wheel: f32) -> Self {
        Self { zoom: (self.zoom * 1.0015f32.powf(wheel)).clamp(0.2, 8.0), ..self }
    }
}

/// Starts Blender without a window, its scene read from `scene` when there is one
/// and saved there after each change. `script` is where the panel's script is
/// written first. It stops by itself once the process `parent` is gone.
pub fn start_hidden(exe: &Path, script: &Path, scene: &Path, port: u16, parent: u32) -> Result<std::process::Child, String> {
    if let Some(folder) = script.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    std::fs::write(script, VIEW).map_err(|e| e.to_string())?;
    let mut command = quiet(exe);
    command.arg("-b");
    if scene.is_file() {
        command.arg(scene);
    }
    command.arg("--python").arg(script)
        .env("BLENDER_PORT", port.to_string())
        .env("ATELIER_SCENE", scene)
        .env("ATELIER_PARENT", parent.to_string())
        .env("BLENDERMCP_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn()
        .map_err(|_| format!("Blender ne démarre pas : vérifie qu'il est bien installé ({})", exe.display()))
}

/// How many changes the hidden Blender has seen: the panel's picture is taken again when it grows.
pub fn changes(port: u16) -> Result<u64, String> {
    Ok(command(port, "atelier_changes", json!({}), Duration::from_secs(10))?["changes"].as_u64().unwrap_or(0))
}

/// A picture of the hidden Blender's scene, seen from `eye`: its width, height and RGBA pixels.
pub fn picture(port: u16, eye: Eye, width: u32, height: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let file = std::env::temp_dir().join(format!("atelier-blender-view-{}.png", crate::system::random_id()));
    let said = command(port, "atelier_view", json!({"filepath": file.to_string_lossy(), "width": width, "height": height,
                                                   "yaw": eye.yaw, "pitch": eye.pitch, "zoom": eye.zoom}), Duration::from_secs(60));
    let read = std::fs::read(&file);
    let _ = std::fs::remove_file(&file);
    said?;
    rgba(&read.map_err(|_| "Blender gave no picture".to_owned())?)
}

/// A png's pixels, four bytes each, whatever its kind.
pub fn rgba(png_bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buffer = vec![0; reader.output_buffer_size().ok_or("too big")?];
    let info = reader.next_frame(&mut buffer).map_err(|e| e.to_string())?;
    buffer.truncate(info.buffer_size());
    let pixels = match info.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => buffer.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buffer.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buffer.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("an indexed png".to_owned()),
    };
    Ok((info.width, info.height, pixels))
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
    fn the_eye_turns_and_zooms_within_bounds() {
        let eye = Eye::default();
        let turned = eye.turned(20.0, -10.0);
        assert_eq!((turned.yaw, turned.pitch, turned.zoom), (305.0, 17.0, 1.0));
        assert_eq!(eye.turned(0.0, 1000.0).pitch, 85.0, "never over the top");
        assert_eq!(eye.turned(0.0, -1000.0).pitch, -85.0);
        assert!((0.0..360.0).contains(&eye.turned(-5000.0, 0.0).yaw));
        assert!(eye.zoomed(100.0).zoom > 1.0 && eye.zoomed(-100.0).zoom < 1.0, "the wheel up brings it nearer");
        assert_eq!(eye.zoomed(1e6).zoom, 8.0);
        assert_eq!(eye.zoomed(-1e6).zoom, 0.2);
    }

    #[test]
    fn a_png_of_any_kind_comes_out_as_rgba() {
        let encode = |colour: png::ColorType, pixels: &[u8]| {
            let mut out = Vec::new();
            let mut encoder = png::Encoder::new(&mut out, 2, 1);
            encoder.set_color(colour);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(pixels).unwrap();
            out
        };
        assert_eq!(rgba(&encode(png::ColorType::Rgba, &[1, 2, 3, 4, 5, 6, 7, 8])).unwrap(), (2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]));
        assert_eq!(rgba(&encode(png::ColorType::Rgb, &[1, 2, 3, 4, 5, 6])).unwrap().2, vec![1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(rgba(&encode(png::ColorType::Grayscale, &[9, 7])).unwrap().2, vec![9, 9, 9, 255, 7, 7, 7, 255]);
        assert!(rgba(b"not a png").is_err());
    }

    #[test]
    fn the_hidden_blenders_script_speaks_like_the_addon() {
        for command in ["get_scene_info", "get_object_info", "execute_code", "get_viewport_screenshot", "atelier_view", "atelier_changes", "atelier_new", "atelier_hand_over"] {
            assert!(VIEW.contains(&format!("\"{command}\"")), "{command}");
        }
        assert!(VIEW.contains("BLENDER_PORT") && VIEW.contains("ATELIER_SCENE") && VIEW.contains("ATELIER_PARENT"));
        assert!(VIEW.contains("\"127.0.0.1\""), "only this PC");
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
