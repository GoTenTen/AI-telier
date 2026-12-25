//! The Ai-telier as a native window: no browser, a single program.
//!
//!     Ai-telier.exe                     the app
//!     Ai-telier.exe --mcp ...           the conductors' tools (mcp.rs), started by their sessions
//!     Ai-telier.exe --probe out.png 20  off-screen, draws for 20 s, saves a picture, quits
//!     Ai-telier.exe --after 1234         after an update: starts once process 1234 is gone

#![cfg_attr(not(test), windows_subsystem = "windows")]
#![allow(non_snake_case)] // the program is named Ai-telier

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use atelier::atelier::{Atelier, Options};
use atelier::config::{self, Paths};
use atelier::http::{Route, request, serve};
use atelier::system;
use atelier::ui::{App, Probe};
use eframe::egui;
use winit::platform::windows::EventLoopBuilderExtWindows;

fn main() -> eframe::Result {
    system::forget_parent_session();
    system::keep_updaters_quiet();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mission-hook") {
        atelier::antigravity::hook_main(&args);
        return Ok(());
    }
    if args.iter().any(|a| a == "--mcp") {
        atelier::mcp::main(&args);
        return Ok(());
    }
    // Restarted after an update: the old program still holds the port a moment.
    if let Some(pid) = args.iter().position(|a| a == "--after").and_then(|at| args.get(at + 1)).and_then(|p| p.parse().ok()) {
        system::wait_for_exit(pid, Duration::from_secs(60));
    }
    let probe = args.iter().position(|a| a == "--probe").map(|at| Probe {
        out: PathBuf::from(args.get(at + 1).cloned().unwrap_or_else(|| "probe.png".into())),
        until: Instant::now() + Duration::from_secs(args.get(at + 2).and_then(|s| s.parse().ok()).unwrap_or(20)),
        asked: false,
        tab: std::env::var("ATELIER_PROBE_TAB").ok(),
    });
    let paths = std::env::var_os("ATELIER_HOME").map(|top| Paths::under(&PathBuf::from(top))).unwrap_or_else(Paths::standard);
    let atelier = Atelier::new(paths, Options::default());
    if probe.is_some() {
        // To see the layout of several sessions in the picture.
        for _ in 0..std::env::var("ATELIER_PROBE_SHELLS").ok().and_then(|n| n.parse().ok()).unwrap_or(0) {
            let _ = atelier.open_shell();
        }
        // Or sessions of several kinds: ATELIER_PROBE_SESSIONS="claude,mission,subagent".
        for kind in std::env::var("ATELIER_PROBE_SESSIONS").unwrap_or_default().split(',').filter(|kind| !kind.is_empty()) {
            let (kind, title) = kind.split_once(':').unwrap_or((kind, kind));
            let _ = match kind {
                "mission" => atelier.start_mission(title, None, None).map(|_| ()),
                // Led by the super agent started last.
                "under" => {
                    let leader = atelier.state()["tasks"].as_array().and_then(|all| all.iter().rev().find(|t| t["super"] == true)?["id"].as_str().map(str::to_owned));
                    atelier.start_subagent_of(&leader.unwrap_or_default(), title).map(|_| ())
                }
                // Asked for by the session opened last.
                "own" => {
                    let asker = atelier.terminals().iter().rev().find(|t| t.spec.task.is_none()).and_then(|t| atelier.lasting_id(t));
                    let body = serde_json::json!({"task": title, "asked_by": asker});
                    atelier.route("POST", &["api".to_owned(), "subagents".to_owned()], body);
                    Ok(())
                }
                "subagent" => atelier.start_subagent(title, None, None).map(|_| ()),
                _ => atelier.open_free_session(kind).map(|_| ()),
            };
            // One after the other: stand-ins started together write over each other's log.
            std::thread::sleep(Duration::from_millis(400));
        }
    }
    let wanted = atelier.config()["port"].as_u64().unwrap_or(config::DEFAULT_PORT as u64) as u16;
    let route: Arc<Route> = {
        let atelier = atelier.clone();
        Arc::new(move |method, parts, body| atelier.route(method, parts, body))
    };
    // A probe takes any free port; the app wants its own, and when it is taken
    // the Atelier is already open: that one comes to the front.
    let server = match serve(if probe.is_some() { 0 } else { wanted }, route) {
        Ok(server) => server,
        Err(_) => {
            let _ = request(&format!("http://127.0.0.1:{wanted}/api/show"), Some("{}"), Duration::from_secs(2));
            return Ok(());
        }
    };
    atelier.port.store(server.port, std::sync::atomic::Ordering::SeqCst);
    atelier.start_monitor();
    let mut viewport = egui::ViewportBuilder::default().with_title("Ai-telier").with_inner_size([1400.0, 860.0]).with_min_inner_size(atelier::ui::SMALLEST);
    let mut maximized = false;
    // Where the player left it last time. Maximized, it becomes so under a veil: see `system::veil`.
    if probe.is_none() && let Some(place) = atelier.config()["settings"]["window"].as_str().and_then(atelier::ui::saved_window) {
        viewport = viewport.with_position(place.position).with_inner_size(place.size);
        maximized = place.maximized;
    }
    if probe.is_some() {
        // Tested while the player works on this PC: nothing on the screen or the taskbar.
        viewport = viewport.with_position([-6000.0, 100.0]).with_taskbar(false).with_active(false);
        // Only on a desktop apart (tools/window_check.py): it would cover the player's screen.
        if std::env::var_os("ATELIER_PROBE_MAXIMIZED").is_some() {
            viewport = viewport.with_position([60.0, 60.0]);
            maximized = true;
        }
    }
    let options = eframe::NativeOptions {
        viewport,
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_msg_hook(atelier::view::watch_paste_key);
        })),
        ..Default::default()
    };
    alacritty_terminal::tty::setup_env();
    eframe::run_native(
        "Ai-telier",
        options,
        Box::new(move |creation| {
            system::keep_taskbar_reachable();
            if maximized {
                system::veil(true);
            }
            atelier::theme::apply(&creation.egui_ctx);
            let (ctx, me) = (creation.egui_ctx.clone(), Arc::downgrade(&atelier));
            // News from the sessions comes in bursts: one frame for the lot, a little later.
            atelier.set_wake(Arc::new(move || {
                if let Some(me) = me.upgrade() {
                    ctx.request_repaint_after(me.wake_delay());
                }
            }));
            Ok(Box::new(App::new(atelier, probe).opens_maximized(maximized).with_opening()))
        }),
    )
}
