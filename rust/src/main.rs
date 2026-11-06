//! The Atelier as a native window: no browser, a single program. This first
//! slice has the side panel and the terminals, to measure what they weigh.
//!
//!     atelier.exe                     the app
//!     atelier.exe --probe out.png 20  off-screen, draws for 20 s, saves a picture, quits

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod terminal;
mod view;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui;
use terminal::{Size, Terminal};

const GIT_BASH: &str = r"C:\Program Files\Git\bin\bash.exe";

struct Probe {
    out: PathBuf,
    until: Instant,
    asked: bool,
}

struct Atelier {
    terminals: Vec<Terminal>,
    focused: usize,
    problem: String,
    probe: Option<Probe>,
}

fn claude_program() -> Option<String> {
    let home = std::env::var("USERPROFILE").ok()?;
    let path = Path::new(&home).join(".local").join("bin").join("claude.exe");
    path.is_file().then(|| path.to_string_lossy().into_owned())
}

fn gemini_program() -> Option<String> {
    let npm = std::env::var("APPDATA").ok()?;
    let path = Path::new(&npm).join("npm").join("gemini.cmd");
    path.is_file().then(|| path.to_string_lossy().into_owned())
}

impl Atelier {
    fn open(&mut self, ctx: &egui::Context, title: &str, program: &str, args: &[&str]) {
        let start = Size { columns: 80, lines: 24 };
        let folder = std::env::var("USERPROFILE").ok().map(PathBuf::from);
        match Terminal::start(title, program, args, folder, HashMap::new(), start, (8, 16), ctx.clone()) {
            Ok(terminal) => {
                self.terminals.push(terminal);
                self.focused = self.terminals.len() - 1;
                self.problem.clear();
            }
            Err(error) => self.problem = format!("{title} n'a pas démarré : {error}"),
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Atelier");
        ui.add_space(8.0);
        if ui.add_sized([ui.available_width(), 28.0], egui::Button::new("Claude Code")).clicked() {
            match claude_program() {
                Some(program) => self.open(ui.ctx(), "Claude Code", &program, &[]),
                None => self.problem = "Claude Code n'est pas installé".to_owned(),
            }
        }
        if ui.add_sized([ui.available_width(), 28.0], egui::Button::new("Gemini CLI")).clicked() {
            match gemini_program() {
                Some(program) => self.open(ui.ctx(), "Gemini CLI", "cmd.exe", &["/c", &program]),
                None => self.problem = "Gemini CLI n'est pas installé".to_owned(),
            }
        }
        if ui.add_sized([ui.available_width(), 28.0], egui::Button::new("Terminal")).clicked() {
            self.open(ui.ctx(), "Terminal", GIT_BASH, &["--login", "-i"]);
        }
        if !self.problem.is_empty() {
            ui.add_space(8.0);
            ui.colored_label(egui::Color32::from_rgb(230, 120, 110), &self.problem);
        }
    }
}

impl eframe::App for Atelier {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let Some(probe) = &mut self.probe else { return };
        // The picture arrives as an input event, a frame or two after the request.
        let shot = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = shot {
            let _ = view::save_png(&probe.out, &image);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if !probe.asked && Instant::now() >= probe.until {
            probe.asked = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::left("side").exact_size(220.0).show(ui, |ui| self.side_panel(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            self.terminals.retain(|terminal| !terminal.ended());
            if self.terminals.is_empty() {
                ui.centered_and_justified(|ui| ui.weak("Rien d'ouvert pour l'instant."));
                return;
            }
            self.focused = self.focused.min(self.terminals.len() - 1);
            let area = ui.available_rect_before_wrap();
            let width = area.width() / self.terminals.len() as f32;
            let mut close = None;
            for (index, terminal) in self.terminals.iter_mut().enumerate() {
                let left = area.left() + width * index as f32;
                let rect = egui::Rect::from_min_size(egui::pos2(left, area.top()), egui::vec2(width, area.height()));
                match view::panel(ui, terminal, rect.shrink(3.0), index == self.focused) {
                    view::Action::Focus => self.focused = index,
                    view::Action::Close => close = Some(index),
                    view::Action::None => {}
                }
            }
            if let Some(index) = close {
                self.terminals.remove(index);
            }
        });
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let probe = args.iter().position(|a| a == "--probe").map(|at| {
        let seconds = args.get(at + 2).and_then(|s| s.parse().ok()).unwrap_or(20);
        Probe {
            out: PathBuf::from(args.get(at + 1).cloned().unwrap_or_else(|| "probe.png".into())),
            until: Instant::now() + std::time::Duration::from_secs(seconds),
            asked: false,
        }
    });
    let mut viewport = egui::ViewportBuilder::default().with_title("Atelier").with_inner_size([1280.0, 800.0]);
    if probe.is_some() {
        // Tested while the player works on this PC: nothing on the screen or the taskbar.
        viewport = viewport.with_position([-6000.0, 100.0]).with_taskbar(false).with_active(false);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    alacritty_terminal::tty::setup_env();
    eframe::run_native(
        "Atelier",
        options,
        Box::new(move |creation| {
            let probing = probe.is_some();
            let mut app = Atelier { terminals: Vec::new(), focused: 0, problem: String::new(), probe };
            if probing && std::env::var("ATELIER_PROBE_CLAUDE").is_ok() {
                if let Some(program) = claude_program() {
                    app.open(&creation.egui_ctx, "Claude Code", &program, &[]);
                }
            } else if probing && std::env::var("ATELIER_EMPTY").is_err() {
                let script = r#"printf '\e[1;32mAtelier\e[0m probe \e[33mcolours\e[0m é ✓\n'; ls --color=always /c/Windows | head -60; exec bash --login -i"#;
                app.open(&creation.egui_ctx, "Terminal", GIT_BASH, &["-c", script]);
                app.open(&creation.egui_ctx, "Terminal 2", GIT_BASH, &["--login", "-i"]);
            }
            Ok(Box::new(app))
        }),
    )
}
