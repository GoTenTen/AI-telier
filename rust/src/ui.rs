//! The window: the side panel, the panels of terminals and agents, the dialogs.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui;
use egui::{Align, Color32, Layout, RichText, Sense, vec2};
use serde_json::Value;

use crate::glass::{self, Glazed};
use crate::theme::Finish;
use crate::atelier::{AGENT_EFFORTS, Account, Atelier, CLAUDE_EFFORTS, Changes, FileChange, CLAUDE_MODELS, IMAGE_COUNT, Problem, SUPER_LIMITS, image_kind};
use crate::opencode::Agent;
use crate::sounds::{self, Sound};
use crate::terminal::Terminal;
use crate::theme::{self, icon};
use crate::view;

mod chat;
mod forward;
mod insight;
mod opening;
mod pages;
mod pictures;
mod progress;
mod roulette;
mod settings;
mod team;
use pages::Library;
use settings::tick;

const PANE_MIN: f32 = 160.0;
/// How long a page takes to show when it changes, in seconds.
/// How many discussions to take up again the empty work page shows.
const LATELY: usize = 3;
const PAGE_FADE: f32 = 0.24;
/// How far below its place a page starts, in points.
const PAGE_RISE: f32 = 14.0;
const SIDE: f32 = 300.0;
/// The side panel folded away.
const RAIL: f32 = 44.0;
/// How long the side panel takes to fold or unfold, in seconds.
const SLIDE: f32 = 0.2;
/// The same with glass, where it shrinks into its bubble.
const SHRINK: f32 = 0.34;
/// How long a part that folds takes to slide, in seconds.
const UNFOLD: f32 = 0.28;
const OK: Color32 = Color32::from_rgb(106, 190, 120);
const RUN: Color32 = Color32::from_rgb(110, 140, 255);
const WAIT: Color32 = Color32::from_rgb(229, 180, 84);
const BAD: Color32 = Color32::from_rgb(230, 110, 100);
const OFF: Color32 = Color32::from_gray(90);
const REQUEST: Color32 = Color32::from_rgb(86, 190, 205);
/// The + and the microphone, side by side at the right of a session's top bar.
const TOOLS: egui::Vec2 = vec2(56.0, 26.0);
/// The bubble with the voice, at the bottom of a session while the player speaks.
const BUBBLE_HEIGHT: f32 = 30.0;
/// What a window's text is dictated under: one window at a time is open.
const DIALOG_DICTATION: &str = "dialog";

/// The colour of each kind of news, the same everywhere it shows.
fn sound_colour(sound: Sound) -> Color32 {
    match sound {
        Sound::Request => REQUEST,
        Sound::Blocked => WAIT,
        Sound::Error => BAD,
        Sound::Done => OK,
    }
}

/// A session's dot: yellow when it needs the player, green when it has finished.
fn session_colour(view: &Value) -> Color32 {
    if view["asking"] == true {
        sound_colour(Sound::Blocked)
    } else if view["waiting"] == true {
        sound_colour(Sound::Done)
    } else if view["working"] == true {
        RUN
    } else if view["alive"] == true {
        OK
    } else {
        BAD
    }
}

/// A microphone, in lines.
/// A microphone 15 points high, from the top of its head to its foot, centred on `centre`:
/// the head, the cradle around its lower half with room between them, the stem and the foot.
fn paint_microphone(painter: &egui::Painter, centre: egui::Pos2, colour: Color32) {
    let stroke = egui::Stroke::new(1.5, colour);
    let head = egui::Rect::from_min_max(centre + vec2(-3.0, -7.5), centre + vec2(3.0, 1.0));
    painter.rect_filled(head, 3.0, colour);
    let middle = centre + vec2(0.0, -2.0);
    let arc: Vec<egui::Pos2> = (0..=16).map(|step| {
        let angle = std::f32::consts::PI * step as f32 / 16.0;
        middle + vec2(5.5 * angle.cos(), 5.5 * angle.sin())
    }).collect();
    painter.add(egui::Shape::line(arc, stroke));
    painter.line_segment([centre + vec2(0.0, 3.5), centre + vec2(0.0, 7.5)], stroke);
    painter.line_segment([centre + vec2(-3.5, 7.5), centre + vec2(3.5, 7.5)], stroke);
}

/// What one tile of the work area shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Pane {
    Terminal(String),
    Agent(String),
    /// The scene of Blender, run without a window.
    Blender,
}

/// What the Blender panel shows, filled by its worker meanwhile.
#[derive(Default)]
struct BlenderShared {
    eye: crate::blender::Eye,
    /// The picture's size wanted, in pixels: the panel's.
    size: [u32; 2],
    /// A new picture, and its number, until the window takes it.
    picture: Option<(u64, egui::ColorImage)>,
    serial: u64,
    /// "starting", "ready", "opening" (Blender's window), "window", "closed" or "missing".
    status: String,
    problem: String,
}

/// The Blender panel's side of the window: the worker that asks Blender for
/// pictures, and the last one, ready to draw.
#[derive(Default)]
struct BlenderView {
    shared: Arc<Mutex<BlenderShared>>,
    running: Arc<AtomicBool>,
    texture: Option<(u64, egui::TextureHandle)>,
}

impl BlenderView {
    /// Starts the worker if it is not running: it stops once the panel is closed.
    fn run(&self, atelier: &Arc<Atelier>, ctx: &egui::Context) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let (atelier, shared, running, ctx) = (atelier.clone(), self.shared.clone(), self.running.clone(), ctx.clone());
        std::thread::spawn(move || {
            let port = atelier.blender_port;
            let mut drawn = None;
            while atelier.blender_pane() {
                let mut busy = false;
                let status = if atelier.hidden_blender_alive() {
                    match crate::blender::changes(port) {
                        Ok(changes) => {
                            let (eye, size) = { let s = shared.lock().unwrap(); (s.eye, s.size) };
                            let wanted = Some((changes, eye, size));
                            if size[0] > 0 && drawn != wanted {
                                busy = true;
                                let made = crate::blender::picture(port, eye, size[0], size[1]);
                                let mut s = shared.lock().unwrap();
                                match made {
                                    Ok((width, height, pixels)) => {
                                        s.serial += 1;
                                        s.picture = Some((s.serial, egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &pixels)));
                                        s.problem.clear();
                                        drawn = wanted;
                                    }
                                    Err(problem) => s.problem = problem,
                                }
                            }
                            "ready"
                        }
                        Err(_) => "starting",
                    }
                } else {
                    drawn = None;
                    if crate::blender::answers(port) {
                        "window"
                    } else if atelier.window_blender_alive() == Some(true) {
                        "opening"
                    } else if atelier.blender_path().is_none() {
                        "missing"
                    } else {
                        "closed"
                    }
                };
                let changed = {
                    let mut s = shared.lock().unwrap();
                    let changed = s.status != status;
                    s.status = status.to_owned();
                    changed
                };
                if changed || busy {
                    ctx.request_repaint();
                }
                std::thread::sleep(std::time::Duration::from_millis(if busy { 15 } else if status == "ready" { 120 } else { 400 }));
            }
            running.store(false, Ordering::SeqCst);
        });
    }
}

/// Lets the tiles draw what the window knows how to draw.
struct Panes<'a> {
    app: &'a mut App,
    terminals: Vec<Arc<Terminal>>,
    agents: Vec<Arc<Agent>>,
}

impl Panes<'_> {
    fn title(&self, pane: &Pane) -> String {
        self.app.pane_name(pane, &self.terminals, &self.agents)
    }
}

impl egui_tiles::Behavior<Pane> for Panes<'_> {
    fn tab_bar_color(&self, visuals: &egui::Visuals) -> Color32 {
        if theme::is_glass() { Color32::TRANSPARENT } else if visuals.dark_mode { visuals.extreme_bg_color } else { (egui::Rgba::from(visuals.panel_fill) * egui::Rgba::from_gray(0.8)).into() }
    }

    fn pane_ui(&mut self, ui: &mut egui::Ui, _tile: egui_tiles::TileId, pane: &mut Pane) -> egui_tiles::UiResponse {
        // The tab paints its title without naming it for screen readers.
        let title = self.title(pane);
        ui.allocate_response(egui::Vec2::ZERO, Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &title));
        if theme::is_glass() {
            ui.painter().rect_filled(ui.max_rect(), 8.0, theme::PANEL());
        }
        egui::Frame::new().inner_margin(4.0).show(ui, |ui| {
            match pane {
                Pane::Terminal(id) => {
                    if let Some(terminal) = self.terminals.iter().find(|t| t.id == *id).cloned() {
                        let place = ui.max_rect();
                        self.app.terminal_panel(ui, &terminal);
                        let life = self.app.life_of(ui.ctx(), &terminal.id, &terminal.view());
                        let time = self.app.drift(ui.ctx());
                        roulette::living_state(ui.painter(), place.expand(3.5), 8.0, life, time);
                    }
                }
                Pane::Agent(id) => {
                    if let Some(agent) = self.agents.iter().find(|a| a.setup.ident == *id).cloned() {
                        self.app.agent_panel(ui, &agent);
                    }
                }
                Pane::Blender => self.app.blender_panel(ui),
            }
        });
        egui_tiles::UiResponse::None
    }

    /// As egui_tiles draws a tab, but the open one is edged with the background's
    /// lights, faint and drifting, from one end of the tab to the other.
    fn tab_ui(&mut self, tiles: &mut egui_tiles::Tiles<Pane>, ui: &mut egui::Ui, id: egui::Id, tile_id: egui_tiles::TileId,
              state: &egui_tiles::TabState) -> egui::Response {
        let text = self.tab_title_for_tile(tiles, tile_id);
        let close_size = vec2(self.close_button_outer_size(), self.close_button_outer_size());
        let close_padding = 4.0;
        let font = egui::TextStyle::Button.resolve(ui.style());
        let galley = text.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, font);
        let margin = self.tab_title_spacing(ui.visuals());
        let width = galley.size().x + 2.0 * margin + f32::from(state.closable) * (close_padding + close_size.x);
        let (_, rect) = ui.allocate_space(vec2(width, ui.available_height()));
        let draggable = self.is_tile_draggable(tiles, tile_id);
        let response = ui.interact(rect, id, if draggable { Sense::click_and_drag() } else { Sense::click() });
        let response = if draggable { response.on_hover_cursor(self.tab_hover_cursor_icon()) } else { response };
        if ui.is_rect_visible(rect) && !state.is_being_dragged {
            let fill = self.tab_bg_color(ui.visuals(), tiles, tile_id, state);
            let painter = ui.painter();
            if state.active {
                let moving = self.app.moving();
                let clock = Clock::of(ui.ctx());
                let time = if moving { clock.time } else { 0.0 };
                let strength = if theme::is_light() { 0.75 } else { 0.6 };
                let (left, right) = (theme::drifting(time, 0.0).gamma_multiply(strength), theme::drifting(time, 9.0).gamma_multiply(strength));
                // The edge: the lights, then the tab's own fill one point inside, open at the bottom onto its session.
                theme::gradient_box(painter, rect, 0.0, left, right);
                painter.rect_filled(egui::Rect::from_min_max(rect.min + vec2(1.0, 1.0), egui::pos2(rect.right() - 1.0, rect.bottom() + 1.0)), 0.0, fill);
                if moving {
                    // A colour that turns in forty seconds: ten pictures a second are plenty.
                    clock.again(ui.ctx(), std::time::Duration::from_millis(100));
                }
            } else {
                painter.rect_filled(rect.shrink(0.5), 0.0, fill);
            }
            let ink = self.tab_text_color(ui.visuals(), tiles, tile_id, state);
            let at = egui::Align2::LEFT_CENTER.align_size_within_rect(galley.size(), rect.shrink(margin)).min;
            ui.painter().galley(at, galley, ink);
            if state.closable {
                let close_rect = egui::Align2::RIGHT_CENTER.align_size_within_rect(close_size, rect.shrink(margin));
                let close = ui.interact(close_rect, ui.auto_id_with("tab_close_btn"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Default);
                let visuals = ui.style().interact(&close);
                let cross = close_rect.shrink(self.close_button_inner_margin()).expand(visuals.expansion);
                let stroke = visuals.fg_stroke;
                ui.painter().line_segment([cross.left_top(), cross.right_bottom()], stroke);
                ui.painter().line_segment([cross.right_top(), cross.left_bottom()], stroke);
                if (close.clicked() || response.clicked_by(egui::PointerButton::Middle)) && self.on_tab_close(tiles, tile_id) {
                    tiles.remove(tile_id);
                }
            }
        }
        self.on_tab_button(tiles, tile_id, response)
    }

    fn tab_title_for_pane(&mut self, pane: &Pane) -> egui::WidgetText {
        let title = self.title(pane);
        let project = match pane {
            Pane::Terminal(id) => self.terminals.iter().find(|t| t.id == *id).and_then(|t| t.spec.task.clone())
                .and_then(|task| self.app.state["tasks"].as_array()?.iter().find(|x| x["id"] == task.as_str())?["project"].as_str().map(str::to_owned)),
            Pane::Agent(id) => self.agents.iter().find(|a| a.setup.ident == *id).map(|a| a.setup.project.clone()),
            Pane::Blender => None,
        };
        let mut job = egui::text::LayoutJob::default();
        if let Some(project) = project.filter(|p| !p.is_empty()) {
            job.append("■ ", 0.0, egui::TextFormat { font_id: egui::FontId::proportional(11.0), color: pages::badge_colour(&project).gamma_multiply(1.6), valign: Align::Center, ..Default::default() });
        }
        let (shown, _) = elide_plain(&title, 34);
        job.append(&shown, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(13.0), color: theme::TEXT(), valign: Align::Center, ..Default::default() });
        job.into()
    }

    /// A session's tab closes its session (a task's waits, paused); Blender's closes its panel.
    fn is_tab_closable(&self, tiles: &egui_tiles::Tiles<Pane>, tile_id: egui_tiles::TileId) -> bool {
        matches!(tiles.get(tile_id), Some(egui_tiles::Tile::Pane(Pane::Terminal(_) | Pane::Blender)))
    }

    fn on_tab_close(&mut self, tiles: &mut egui_tiles::Tiles<Pane>, tile_id: egui_tiles::TileId) -> bool {
        match tiles.get(tile_id) {
            Some(egui_tiles::Tile::Pane(Pane::Terminal(id))) => self.app.atelier.close_terminal(id),
            Some(egui_tiles::Tile::Pane(Pane::Blender)) => {
                self.app.blender_view.texture = None;
                let atelier = self.app.atelier.clone();
                std::thread::spawn(move || atelier.hide_blender());
            }
            _ => {}
        }
        // Taken away with what it showed, at the next frame.
        false
    }

    /// As square as can be: 4 sessions make 2 by 2.
    fn grid_auto_column_count(&self, visible: usize, _rect: egui::Rect, _gap: f32) -> usize {
        (visible as f32).sqrt().ceil() as usize
    }

    fn min_size(&self) -> f32 {
        PANE_MIN
    }

    /// Wide enough to take hold of.
    fn gap_width(&self, _style: &egui::Style) -> f32 {
        4.0
    }

    fn simplification_options(&self) -> egui_tiles::SimplificationOptions {
        // Every session keeps a tab: it is what the player takes hold of to move it.
        egui_tiles::SimplificationOptions { all_panes_must_have_tabs: true, prune_single_child_tabs: false, ..Default::default() }
    }
}

pub struct Probe {
    pub out: PathBuf,
    pub until: Instant,
    pub asked: bool,
    pub tab: Option<String>,
}

/// How long a moving picture waits for its next frame: what drifts does so slowly
/// that twenty a second are enough (egui takes a frame off the wait).
pub const DRIFT_FRAME: std::time::Duration = std::time::Duration::from_millis(50);

/// Seconds for the logo of the empty page to turn once.
const LOGO_TURN: f64 = 24.0;

/// Its next frame: each one of a 60 Hz screen, about a hundred a second on a
/// faster one, where following the screen would keep the processor busy for nothing.
const LOGO_FRAME: std::time::Duration = std::time::Duration::from_millis(23);

/// The time that everything moving by itself goes by. It stops while the window
/// is behind another, then goes on from there: news drawn meanwhile moves nothing.
#[derive(Clone, Copy, Default)]
struct Clock {
    time: f64,
    read_at: f64,
    front: bool,
}

impl Clock {
    /// The longest step between two frames: after a rest it does not jump.
    const STEP: f64 = 0.25;

    fn of(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp(egui::Id::new("clock"))).unwrap_or_default()
    }

    /// Once a frame, with whether the window is in front.
    fn tick(ctx: &egui::Context, front: bool) {
        let (before, now) = (Self::of(ctx), ctx.input(|i| i.time));
        let step = if front && before.front { (now - before.read_at).clamp(0.0, Self::STEP) } else { 0.0 };
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("clock"), Self { time: before.time + step, read_at: now, front }));
    }

    /// Asks for a next frame, only in front.
    fn again(self, ctx: &egui::Context, after: std::time::Duration) {
        if self.front {
            ctx.request_repaint_after(after);
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Home,
    Work,
    Projects,
    Models,
    Links,
    Model,
    Settings,
}

/// The four ways to start, on the home page.
const STARTS: [(char, &str, &str); 4] = [
    (icon::TASK, "Nouvelle tâche", "Une IA sur une tâche, dans sa propre copie du projet et sa branche."),
    (icon::CHAT, "Session libre", "Une IA chef d'orchestre, qui lance et relit le travail des autres."),
    (icon::FLAG, "Nouveau super agent", "Antigravity ou Claude, seul sur une grosse tâche."),
    (icon::ROBOT, "Nouvel agent local", "Un petit modèle gratuit, sur ta carte graphique, pour une petite tâche."),
];

/// A session open now, as the home page lists it.
struct Opened {
    pane: Pane,
    name: String,
    words: String,
    colour: Color32,
}

/// A line of the home page: what a click does is written at its right.
struct HomeRow<'a> {
    label: String,
    name: &'a str,
    words: &'a str,
    does: &'a str,
    when: String,
}

fn home_row(ui: &mut egui::Ui, rect: egui::Rect, id: (&str, usize), row: &HomeRow, mark: impl FnOnce(&egui::Painter, egui::Pos2)) -> egui::Response {
    let response = ui.interact(rect, egui::Id::new(("home row", id)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &row.label));
    let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
    let painter = ui.painter();
    theme::button_box(painter, rect, theme::round(10.0), lit, response.is_pointer_button_down_on());
    let (above, below) = (rect.top() + 20.0, rect.top() + 40.0);
    mark(painter, egui::pos2(rect.left() + 22.0, above));
    let (text, font) = (rect.left() + 42.0, egui::FontId::proportional(12.0));
    // On glass, a colour of the background can be near the quiet grey: brighter there.
    let quiet = if theme::is_glass() { theme::mix(theme::WEAK(), theme::TEXT(), 0.6) } else { theme::WEAK() };
    let ink = if theme::is_glass() { theme::mix(theme::TEXT(), theme::STRONG(), lit) } else { theme::mix(quiet, theme::ACCENT(), 0.35 + 0.65 * lit) };
    let end = painter.text(egui::pos2(rect.right() - 16.0, if row.when.is_empty() { rect.center().y } else { above }), egui::Align2::RIGHT_CENTER, row.does, egui::FontId::proportional(13.0), ink);
    let then = painter.text(egui::pos2(rect.right() - 16.0, below), egui::Align2::RIGHT_CENTER, &row.when, font.clone(), quiet);
    let (shown, _) = elide(ui, row.name, &theme::bold(14.0), end.left() - text - 12.0);
    painter.text(egui::pos2(text, above), egui::Align2::LEFT_CENTER, shown, theme::bold(14.0), theme::TEXT());
    if let Some(font) = theme::icon_font(12.0) {
        painter.text(egui::pos2(text, below), egui::Align2::LEFT_CENTER, icon::FOLDER, font, quiet);
    }
    let (shown, _) = elide(ui, row.words, &font, then.left().min(end.left()) - text - 32.0);
    painter.text(egui::pos2(text + 20.0, below), egui::Align2::LEFT_CENTER, shown, font, quiet);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The big card shown while a game is being linked to Roblox Studio.
struct Linking {
    project: String,
    started: Instant,
}

/// The big card shown while an account signs in, in its panel. Hidden, it leaves the
/// panel free and waits in a small bubble; it comes back once the account is in.
#[derive(Clone)]
struct Signing {
    id: String,
    name: String,
    provider: String,
    terminal: String,
    hidden: bool,
    read_at: Instant,
    /// When its panel was first seen ended: Claude's closes by itself once signed in.
    ended: Option<Instant>,
    /// The page it was started from, to go back to once done.
    back: (Tab, Option<String>),
}

/// A project's open branch and all its branches, once git has listed them.
type Branches = Arc<Mutex<Option<(String, Vec<(String, String)>)>>>;

/// Whose work a changes window shows.
#[derive(Clone, Copy, PartialEq)]
enum Whose {
    Task,
    Agent,
}

enum Dialog {
    None,
    NewAgent { project: String, title: String, task: String },
    /// A category made for a project.
    NewCategory { project: String, name: String },
    /// A few letters to go anywhere: a page, a project, a discussion, a model.
    Search { text: String, chosen: usize },
    RenameSession { ident: String, name: String },
    /// A discussion's name, changed from its project's page.
    RenameTask { ident: String, name: String },
    /// A discussion to delete; its branch goes too only if `branch` is ticked.
    DeleteTask { ident: String, title: String, commits: i64, unsaved: usize, branch: bool },
    /// What the super agents asked their chief, this session.
    Requests,
    /// The commands the super agents ask again and again, to allow for good in one click.
    OftenAsked,
    /// Claude Code's skills, read when opened and after each change.
    Skills { list: Vec<crate::skills::Skill>, said: String },
    /// A project's commands its missions run without asking; `request` is the one it came from, still waiting.
    Allowed { project: String, rule: String, request: Option<String> },
    NewTask { project: String, account: String, task: String, images: Vec<(String, Vec<u8>)> },
    /// Its branches are read in the background: `reading` until they come.
    NewMission { project: String, from: String, branches: Vec<(String, String)>, mission: String, reading: Option<Branches> },
    AddProject { path: String, name: String, named: bool, test: String, roblox: bool },
    OfferGit { path: String, name: String, test: String, roblox: bool },
    AddAccount { name: String, provider: String },
    Text { title: String, text: String },
    /// A task's work, read in the background: the files on the left, the chosen one's lines on the right.
    Changes { ident: String, whose: Whose, title: String, branch: String, loaded: Arc<Mutex<Option<Result<Changes, String>>>>, chosen: usize },
    LocalModel { file: String, server: String, ollama: String },
    Confirm { text: String, yes: Box<dyn FnOnce(&Arc<Atelier>) -> Result<(), String> + Send> },
}

pub struct App {
    atelier: Arc<Atelier>,
    state: Value,
    /// How long the logo has been coming in front of the window, while it does.
    opening: Option<f32>,
    read_at: Instant,
    window_read: Instant,
    tab: Tab,
    dialog: Dialog,
    notice: String,
    focused: Option<String>,
    reveal: Option<String>,
    tree: egui_tiles::Tree<Pane>,
    /// The project as last read in the background: git and Rojo take a moment.
    project_view: Arc<Mutex<Value>>,
    project_reading: Arc<AtomicBool>,
    /// Every project's branch and changes, for their cards, read in the background.
    project_views: Arc<Mutex<std::collections::HashMap<String, Value>>>,
    project_views_reading: Arc<AtomicBool>,
    project_views_read: Option<Instant>,
    /// The category the projects page shows, or all.
    project_filter: String,
    /// The project whose page is open, in the projects page.
    /// What is open in its page: a project, or a subject of the settings.
    project_open: Option<String>,
    /// Rojo started out of the Ai-telier answers, and when that was asked.
    rojo_answers: Arc<AtomicBool>,
    rojo_reading: Arc<AtomicBool>,
    rojo_read: Option<Instant>,
    /// The pages seen before, to go back to; and when the page last changed.
    history: Vec<(Tab, Option<String>)>,
    page_since: Instant,
    library: Library,
    /// The tab shown in a project's page and what its tabs read.
    insights: insight::Insights,
    logins_read_at: Option<Instant>,
    watch: sounds::Watch,
    playing: Arc<std::sync::Mutex<Option<Sound>>>,
    dialog_notice: String,
    project_read: Instant,
    /// The links of the project, as last read in the background (`connections`).
    links: Arc<Mutex<Value>>,
    links_reading: Arc<AtomicBool>,
    links_read_at: Option<Instant>,
    linking: Option<Linking>,
    signing: Option<Signing>,
    /// Since when the big card of Blender being opened shows.
    blending: Option<Instant>,
    blender_view: BlenderView,
    waiting: Vec<String>,
    probe: Option<Probe>,
    /// Frames drawn since the start: a probe writes how many beside its picture.
    frames: u64,
    /// What asked for those frames, and how often: a probe writes it too.
    causes: std::collections::BTreeMap<String, u64>,
    done_tx: Sender<Result<(), String>>,
    done_rx: Receiver<Result<(), String>>,
    /// The aesthetic mode's chats, by session.
    chats: chat::Chats,
    /// When each session that finished was first seen so, for its flash.
    finished_at: std::collections::HashMap<String, f64>,
    /// What each session's edge last showed.
    lives: std::collections::HashMap<String, roulette::Life>,
    textures: pictures::Textures,
    roulette: roulette::Roulette,
    /// The team is shown, instead of its sessions.
    team: bool,
    /// The one of the team whose card is in front, to read and answer it.
    forward: Option<forward::Forward>,
    /// An answer written while a menu was open, waiting for it to close, and since when.
    after_menu: Option<(String, Instant)>,
    /// The session the roulette's bar writes to, when it shows one.
    bar_to: Option<String>,
}

/// Where the window was and how big, as the settings keep it: "x,y,width,height,maximized".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowPlace {
    pub position: [f32; 2],
    pub size: [f32; 2],
    pub maximized: bool,
}

pub fn saved_window(value: &str) -> Option<WindowPlace> {
    let parts: Vec<&str> = value.split(',').collect();
    let [x, y, width, height, maximized] = parts.as_slice() else { return None };
    let number = |text: &str| text.trim().parse::<f32>().ok().filter(|n| n.is_finite() && n.abs() < 20000.0);
    let place = WindowPlace {
        position: [number(x)?, number(y)?],
        size: [number(width)?, number(height)?],
        maximized: match *maximized { "1" => true, "0" => false, _ => return None },
    };
    (place.size[0] >= 400.0 && place.size[1] >= 300.0).then_some(place)
}

fn window_setting(place: WindowPlace) -> String {
    format!("{:.0},{:.0},{:.0},{:.0},{}", place.position[0], place.position[1], place.size[0], place.size[1], u8::from(place.maximized))
}

/// 45 s, 3 min 20, 12 min, 1 h 05
pub fn duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    if seconds < 60 {
        return format!("{seconds} s");
    }
    let minutes = seconds / 60;
    if minutes < 10 {
        return format!("{minutes} min {:02}", seconds % 60);
    }
    if minutes < 60 {
        return format!("{minutes} min");
    }
    format!("{} h {:02}", minutes / 60, minutes % 60)
}

/// hf.co/ornith-ai/Ornith-1.5-9B-GGUF:Q5_K_M -> Ornith-1.5-9B · Q5_K_M
pub fn short_model(name: &str) -> String {
    let (path, tag) = name.split_once(':').unwrap_or((name, ""));
    let base = path.rsplit('/').next().unwrap_or(path);
    let base = base.strip_suffix("-GGUF").or_else(|| base.strip_suffix("-gguf")).unwrap_or(base);
    if tag.is_empty() { base.to_owned() } else { format!("{base} · {tag}") }
}

/// The folder's own name, to offer as the project's.
pub fn folder_name(path: &str) -> String {
    path.trim().trim_matches('"').trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").to_owned()
}

/// What a task is doing, in a colour and a few words, from its session's state.
fn task_state(task: &Value, terminal: Option<&Value>) -> (Color32, String) {
    match terminal {
        Some(t) if t["asking"] == true => (sound_colour(Sound::Blocked), "t'attend".to_owned()),
        Some(t) if t["waiting"] == true => (sound_colour(Sound::Done), "a fini".to_owned()),
        Some(t) if t["working"] == true => (RUN, "travaille".to_owned()),
        Some(_) => (OK, match task["commits"].as_i64().unwrap_or(0) {
            0 => "ouverte".to_owned(),
            1 => "1 commit".to_owned(),
            n => format!("{n} commits"),
        }),
        None if !task["finished"].is_null() => (OFF, "terminée".to_owned()),
        None => (OFF, "en pause".to_owned()),
    }
}

/// Whether a task is put away with the finished ones: marked so, and not open again.
fn put_away(task: &Value) -> bool {
    !task["finished"].is_null() && task["running"] != true
}

fn status_label(status: &str) -> &str {
    match status {
        "queued" => "en attente",
        "running" => "en cours",
        "done" => "fini",
        "failed" => "échec",
        "stopped" => "arrêté",
        other => other,
    }
}

fn status_colour(status: &str) -> Color32 {
    match status {
        "running" => RUN,
        "done" => OK,
        "failed" | "stopped" => BAD,
        _ => OFF,
    }
}

/// Who leads a session, at a glance: a chief, a mission (super agent), or
/// anything else as a plain dot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Mark {
    Dot,
    Chief,
    Mission,
}

impl Mark {
    pub(crate) fn of(task: &Value) -> Self {
        if task["super"] == true {
            Mark::Mission
        } else if task["subagent"] == true {
            Mark::Dot
        } else {
            Mark::Chief
        }
    }

    fn said(self) -> &'static str {
        match self {
            Mark::Dot => "",
            Mark::Chief => "Chef d'orchestre",
            Mark::Mission => "Super agent",
        }
    }

    /// Its shapes, `radius` from the centre: a chief's ring round a dot, a
    /// mission's diamond round a smaller one, filled.
    pub(crate) fn shapes(self, centre: egui::Pos2, radius: f32, colour: Color32) -> Vec<egui::Shape> {
        let line = egui::Stroke::new((radius * 0.24).max(1.2), colour);
        let diamond = |reach: f32| vec![centre - vec2(0.0, reach), centre + vec2(reach, 0.0), centre + vec2(0.0, reach), centre - vec2(reach, 0.0)];
        match self {
            Mark::Dot => vec![egui::Shape::circle_filled(centre, radius * 0.8, colour)],
            Mark::Chief => vec![egui::Shape::circle_stroke(centre, radius - line.width / 2.0, line),
                                egui::Shape::circle_filled(centre, radius * 0.45, colour)],
            Mark::Mission => vec![egui::Shape::closed_line(diamond(radius * 1.12 - line.width / 2.0), line),
                                  egui::Shape::convex_polygon(diamond(radius * 0.52), colour, egui::Stroke::NONE)],
        }
    }
}

/// A mark in a row, named for a screen reader when it says something.
fn mark(ui: &mut egui::Ui, mark: Mark, colour: Color32) {
    let (rect, response) = ui.allocate_exact_size(vec2(12.0, 14.0), Sense::hover());
    if mark != Mark::Dot {
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, mark.said()));
    }
    ui.painter().extend(mark.shapes(rect.center(), 5.0, colour));
}

fn dot(ui: &mut egui::Ui, colour: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, colour);
}

fn bar(ui: &mut egui::Ui, share: f32, colour: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
    ui.painter().rect_filled(rect, 2.0, theme::IDLE());
    let mut filled = rect;
    filled.set_width(rect.width() * share.clamp(0.0, 1.0));
    ui.painter().rect_filled(filled, 2.0, colour);
}

/// The head of one group of figures (a plan, Antigravity, this PC): bold and in
/// the theme's colour, to find each group at a glance.
/// Who a group of figures belongs to: its logo and its name, and a few quiet words.
fn meter_title(ui: &mut egui::Ui, kind: &str, title: &str, words: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
        roulette::logo(ui.painter(), rect.center(), 13.0, kind);
        ui.label(RichText::new(title).font(theme::bold(13.0)).color(theme::TEXT()));
        if !words.is_empty() {
            ui.label(RichText::new(words).size(11.0).color(theme::WEAK()));
        }
    });
}

/// One block of the side bar: what goes together, in a dark box of its own.
fn block(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let framed = theme::finish() == Finish::Usual;
    boxed(ui, framed, add);
}

/// The group at the foot of the side bar, in a box of its own whatever the window wears.
fn hub(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    if theme::is_glass() {
        let fill = theme::STRONG().gamma_multiply(0.06);
        egui::Frame::new().fill(fill).corner_radius(16).inner_margin(6).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            add(ui);
        });
        ui.add_space(2.0);
    } else {
        boxed(ui, true, add);
    }
}

fn boxed(ui: &mut egui::Ui, framed: bool, add: impl FnOnce(&mut egui::Ui)) {
    let (fill, edge) = if framed { (theme::mix(theme::SIDE(), theme::CARD(), 0.75), theme::EDGE()) } else { (Color32::TRANSPARENT, Color32::TRANSPARENT) };
    egui::Frame::new().fill(fill).stroke(egui::Stroke::new(1.0, edge)).corner_radius(theme::round(11.0)).inner_margin(5).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        add(ui);
    });
    ui.add_space(2.0);
}

/// How far what folds under `id` is unfolded, from 0 to 1, and how tall that makes it.
fn slid(ctx: &egui::Context, id: egui::Id, open: bool) -> (f32, f32) {
    let shown = ctx.animate_bool_with_time_and_easing(id.with("slide"), open, theme::lasts(UNFOLD), egui::emath::easing::cubic_in_out);
    let tall: f32 = ctx.data(|d| d.get_temp(id.with("tall"))).unwrap_or(0.0);
    (shown, (tall * shown).round())
}

/// What folds and unfolds by sliding: it shows little by little, from its top.
fn slide(ui: &mut egui::Ui, id: egui::Id, open: bool, add: impl FnOnce(&mut egui::Ui)) {
    let (shown, tall) = slid(ui.ctx(), id, open);
    if shown <= 0.0 {
        return;
    }
    // What separates it from the next line slides with it.
    let gap = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::hover());
    ui.spacing_mut().item_spacing.y = gap;
    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("slide").max_rect(rect.with_max_y(rect.top() + 2000.0)).layout(Layout::top_down(Align::Min)));
    if shown < 1.0 {
        inner.set_clip_rect(rect.expand2(vec2(4.0, 0.0)).intersect(ui.clip_rect()));
        inner.multiply_opacity(shown);
    }
    let top = inner.cursor().top();
    add(&mut inner);
    let whole = (inner.min_rect().bottom() - top).max(0.0) + gap;
    let known: Option<f32> = ui.data(|d| d.get_temp(id.with("tall")));
    if known.is_none_or(|known| (known - whole).abs() > 0.5) {
        ui.data_mut(|d| d.insert_temp(id.with("tall"), whole));
        ui.ctx().request_repaint();
    }
}

/// The button that brings a program up to date, and what came of it. True when clicked.
fn update_part(ui: &mut egui::Ui, label: &str, running: &str, update: &Value) -> bool {
    if update["running"] == true {
        let width = ui.available_width();
        ui.add_enabled_ui(false, |ui| icon_button(ui, Some(icon::SYNC), running, Look::Plain, Some(width)));
        return false;
    }
    let clicked = wide_with(ui, icon::SYNC, label, Look::Plain);
    if let Some(said) = update["said"].as_str().filter(|s| !s.is_empty()) {
        let said = if said.contains("already on the latest") { "Antigravity est déjà à jour." } else { said };
        let colour = if update["ok"] == true { OK } else { BAD };
        ui.add(egui::Label::new(RichText::new(said).color(colour).small()).wrap());
    }
    clicked
}

/// Something goes on: a wheel that turns, or a still dot without effects, as a
/// wheel has the whole window drawn again at each turn.
fn busy(ui: &mut egui::Ui) {
    if theme::is_plain() {
        let (place, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        ui.painter().circle_filled(place.center(), 4.0, RUN);
    } else {
        ui.spinner();
    }
}

/// A line between two parts of a block.
fn block_rule(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range().shrink(6.0), rect.center().y, egui::Stroke::new(1.0, theme::EDGE()));
}

/// A group of figures, at the foot of the side bar.
fn meter_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    block_rule(ui);
    egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// When the five-hour limit starts again, from what /usage gave ("31 oct. 22:30"):
/// "Repart à 22:30" today, "Repart demain à 1:30" past midnight; nothing
/// without a time.
fn session_reset(resets: &str, today: u32) -> Option<String> {
    let mut words = resets.split_whitespace();
    let day: u32 = words.next()?.parse().ok()?;
    let clock = words.last().filter(|w| w.contains(':'))?;
    Some(again_at(day, clock, today))
}

fn again_at(day: u32, clock: &str, today: u32) -> String {
    if day == today { format!("Repart à {clock}") } else { format!("Repart demain à {clock}") }
}

/// The parts of a moment Antigravity gives in UTC: "2026-11-07 03:55:33 UTC".
fn utc_parts(resets: &str) -> Option<[u16; 6]> {
    let (date, rest) = resets.trim().split_once(' ')?;
    let time = rest.strip_suffix("UTC")?.trim();
    let mut parts = date.split('-').chain(time.split(':')).map(|p| p.parse::<u16>().ok());
    let mut found = [0u16; 6];
    for part in &mut found {
        *part = parts.next()??;
    }
    (parts.next().is_none() && (1..=12).contains(&found[1]) && (1..=31).contains(&found[2])).then_some(found)
}

/// When Gemini's five-hour limit starts again, on the player's clock.
fn utc_reset(resets: &str, today: u32) -> Option<String> {
    let (day, hour, minute) = crate::system::utc_to_local(utc_parts(resets)?)?;
    Some(again_at(day, &format!("{hour}:{minute:02}"), today))
}

/// When a week's limit starts again, on the player's clock: its day says it all,
/// since it is never more than a week away.
fn utc_week_reset(resets: &str, today: u32) -> Option<String> {
    let (day, hour, minute) = crate::system::utc_to_local(utc_parts(resets)?)?;
    Some(if day == today { format!("Repart à {hour}:{minute:02}") } else { format!("Repart le {day} à {hour}:{minute:02}") })
}

/// One figure: its name, when it starts again and its percentage on one line, a bar
/// under them. The bar turns when it gets short.
fn meter(ui: &mut egui::Ui, name: &str, percent: f64, colour: Option<Color32>, again: Option<String>, hover: &str) {
    let colour = colour.unwrap_or(if percent >= 90.0 { BAD } else if percent >= 70.0 { WAIT } else { OK });
    let response = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).size(12.0).color(theme::TEXT()));
            if let Some(again) = again {
                ui.label(RichText::new(again).size(11.0).color(theme::WEAK()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ink = if percent >= 70.0 { colour } else { theme::TEXT() };
                ui.label(RichText::new(format!("{percent} %")).font(theme::bold(12.0)).color(ink));
            });
        });
        let (track, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
        ui.painter().rect_filled(track, 2.5, theme::HOVER());
        if percent > 0.0 {
            let mut filled = track;
            filled.set_width((track.width() * (percent / 100.0).clamp(0.0, 1.0) as f32).max(5.0));
            theme::gradient_box(ui.painter(), filled, 2.5, colour.gamma_multiply(0.65), colour);
        }
    }).response;
    if !hover.is_empty() {
        response.on_hover_text(hover);
    }
}

/// A plan's use as a ring that fills, its name and when it starts again beside it.
fn use_ring(ui: &egui::Ui, place: egui::Rect, name: &str, percent: f64, words: &str) {
    let painter = ui.painter();
    let middle = egui::pos2(place.left() + 27.0, place.center().y);
    let (round, thick) = (18.0, 4.0);
    painter.circle_stroke(middle, round, egui::Stroke::new(thick, theme::HELD()));
    let shown = ui.ctx().animate_value_with_time(egui::Id::new(("use ring", name)), percent.clamp(0.0, 100.0) as f32 / 100.0, theme::lasts(0.5));
    let colour = if percent >= 90.0 { BAD } else if percent >= 70.0 { WAIT } else if name == "Claude" { theme::ACCENT() } else { theme::GLOW3() };
    if shown > 0.004 {
        let turn = |part: f32| middle + round * egui::Vec2::angled(std::f32::consts::TAU * (part - 0.25));
        let steps = (shown * 64.0).ceil().max(2.0);
        painter.add(egui::Shape::line((0..=steps as usize).map(|at| turn(shown * at as f32 / steps)).collect(), egui::Stroke::new(thick, colour)));
        // Round ends.
        for end in [0.0, shown] {
            painter.circle_filled(turn(end), thick / 2.0, colour);
        }
    }
    painter.text(middle, egui::Align2::CENTER_CENTER, format!("{percent:.0}%"), theme::bold(10.5), theme::TEXT());
    let left = middle.x + round + 9.0;
    for (text, font, ink, y) in [(name, egui::FontId::proportional(12.5), theme::TEXT(), -8.0), (words, egui::FontId::proportional(10.5), theme::WEAK(), 8.0)] {
        let (text, _) = elide(ui, text, &font, place.right() - left - 1.0);
        painter.text(egui::pos2(left, middle.y + y), egui::Align2::LEFT_CENTER, text, font, ink);
    }
}

/// "Repart à 22:30" in the little room beside a ring.
fn shortly(again: Option<String>, otherwise: &str) -> String {
    again.map_or_else(|| otherwise.to_owned(), |said| said.replace("Repart demain à", "demain").replace("Repart à", "repart"))
}

/// The top of a link's card: its icon in a circle, its name and what it says, and a dot of the same colour.
fn link_line(ui: &mut egui::Ui, glyph: char, name: &str, status: &str, colour: Color32) {
    ui.horizontal(|ui| {
        let (spot, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
        ui.painter().circle(spot.center(), 16.0, theme::IDLE(), egui::Stroke::new(1.0, theme::EDGE()));
        match theme::icon_font(15.0) {
            Some(font) => { ui.painter().text(spot.center(), egui::Align2::CENTER_CENTER, glyph, font, theme::TEXT()); }
            None => { ui.painter().text(spot.center(), egui::Align2::CENTER_CENTER, &name[..1], egui::FontId::proportional(14.0), theme::TEXT()); }
        }
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.set_max_width(ui.available_width() - 16.0);
            ui.label(RichText::new(name).font(theme::bold(14.0)).color(theme::TEXT()));
            ui.add(egui::Label::new(RichText::new(status).small().color(if colour == OFF { theme::WEAK() } else { colour })).wrap());
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| dot(ui, colour));
    });
    ui.add_space(4.0);
}

/// The frame of a big link card.
fn link_frame() -> egui::Frame {
    egui::Frame::new().fill(theme::CARD()).stroke(egui::Stroke::new(1.0, theme::EDGE())).inner_margin(22).corner_radius(14)
}

/// The two ends of a link joined by a line: the Ai-telier on the left, what it links
/// to on the right, a check between them once it is made and moving dots until then.
fn bond(ui: &mut egui::Ui, glyph: char, name: &str, ready: bool) {
    let (band, _) = ui.allocate_exact_size(vec2(ui.available_width(), 74.0), Sense::hover());
    let (left, right) = (band.center() - vec2(110.0, 10.0), band.center() + vec2(110.0, -10.0));
    let painter = ui.painter();
    painter.line_segment([left + vec2(26.0, 0.0), right - vec2(26.0, 0.0)], egui::Stroke::new(2.0, if ready { OK } else { theme::EDGE() }));
    for (centre, glyph, name) in [(left, icon::ROBOT, "Ai-telier"), (right, glyph, name)] {
        painter.circle(centre, 22.0, theme::IDLE(), egui::Stroke::new(1.0, theme::EDGE()));
        if let Some(font) = theme::icon_font(18.0) {
            painter.text(centre, egui::Align2::CENTER_CENTER, glyph, font, theme::TEXT());
        }
        painter.text(centre + vec2(0.0, 34.0), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(12.0), theme::WEAK());
    }
    let middle = egui::pos2(band.center().x, left.y);
    if ready {
        painter.circle_filled(middle, 11.0, OK);
        if let Some(font) = theme::icon_font(11.0) {
            painter.text(middle, egui::Align2::CENTER_CENTER, icon::CHECK, font, theme::DEEP());
        }
    } else {
        let clock = Clock::of(ui.ctx());
        let turn = (clock.time * 3.0) as usize % 3;
        for dot in 0..3 {
            let colour = if dot == turn { theme::ACCENT() } else { theme::ACCENT().gamma_multiply(0.35) };
            painter.circle_filled(middle + vec2((dot as f32 - 1.0) * 9.0, 0.0), 3.0, colour);
        }
        clock.again(ui.ctx(), std::time::Duration::from_millis(120));
    }
    ui.add_space(8.0);
}

/// A big card's heading, centred, with a check before it once the link is made.
fn bond_heading(ui: &mut egui::Ui, heading: &str, ready: bool) {
    ui.vertical_centered(|ui| {
        ui.horizontal(|ui| {
            let width = ui.painter().layout_no_wrap(heading.to_owned(), theme::bold(17.0), theme::TEXT()).size().x + if ready { 24.0 } else { 0.0 };
            ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
            if ready && let Some(font) = theme::icon_font(15.0) {
                ui.label(RichText::new(icon::CHECK.to_string()).font(font).color(OK));
            }
            ui.label(RichText::new(heading).font(theme::bold(17.0)).color(theme::TEXT()));
        });
    });
}

/// The steps of a link in their box: how many are done, a bar, then each step with
/// its hint while it is not done. Each step reads "{label} : fait|à toi|arrêté|en attente".
fn steps_box(ui: &mut egui::Ui, heading: &str, steps: &[Value], ready: bool) {
    let done = steps.iter().filter(|s| s["state"] == "done").count();
    egui::Frame::new().fill(theme::DEEP()).stroke(egui::Stroke::new(1.0, theme::EDGE())).corner_radius(8).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(heading).color(theme::TEXT()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(format!("{done}/{}", steps.len())).color(theme::WEAK())));
        });
        bar(ui, done as f32 / steps.len().max(1) as f32, if ready { OK } else { theme::ACCENT() });
        ui.add_space(6.0);
        for step in steps {
            let state = step["state"].as_str().unwrap_or("");
            let label = step["label"].as_str().unwrap_or("");
            let hint = step["hint"].as_str().unwrap_or("");
            let hint_colour = if state == "stopped" || step["bad"] == true { BAD } else { theme::WEAK() };
            let said = match state { "done" => "fait", "manual" => "à toi", "stopped" => "arrêté", _ => "en attente" };
            let row = ui.horizontal(|ui| {
                let (spot, _) = ui.allocate_exact_size(vec2(20.0, 18.0), Sense::hover());
                let centre = spot.center();
                match (state, theme::icon_font(12.0)) {
                    ("done", Some(font)) => { ui.painter().text(centre, egui::Align2::CENTER_CENTER, icon::CHECK, font, OK); }
                    ("manual", _) => {
                        ui.painter().circle_stroke(centre, 5.0, egui::Stroke::new(1.4, WAIT));
                        ui.painter().circle_filled(centre, 2.0, WAIT);
                    }
                    ("stopped", _) => {
                        ui.painter().circle_stroke(centre, 5.0, egui::Stroke::new(1.4, BAD));
                        ui.painter().line_segment([centre - vec2(2.2, 2.2), centre + vec2(2.2, 2.2)], egui::Stroke::new(1.4, BAD));
                        ui.painter().line_segment([centre + vec2(-2.2, 2.2), centre + vec2(2.2, -2.2)], egui::Stroke::new(1.4, BAD));
                    }
                    _ => { ui.painter().circle_stroke(centre, 4.5, egui::Stroke::new(1.4, theme::ACCENT())); }
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(label).color(if state == "done" { theme::TEXT() } else { theme::WEAK() }));
                    if state != "done" {
                        ui.add(egui::Label::new(RichText::new(hint).small().color(hint_colour)).wrap());
                    }
                });
            }).response;
            row.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("{label} : {said}")));
        }
    });
}

/// A grey word that acts as a link, at the foot of a big card.
fn foot_link(ui: &mut egui::Ui, text: &str) -> bool {
    ui.add(egui::Label::new(RichText::new(text).color(theme::WEAK())).sense(Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(theme::CARD()).stroke(egui::Stroke::new(1.0, theme::EDGE())).corner_radius(theme::round(10.0)).inner_margin(12).glazed(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    ui.add_space(8.0);
}

/// A card's title, and a small i: a click on it unfolds what the card is for under
/// the title, a second one folds it. The choice is kept while the window is open.
fn title(ui: &mut egui::Ui, text: &str, hint: &str) {
    let id = egui::Id::new(("explained", text));
    let mut open = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).font(theme::bold(15.0)).color(theme::TEXT()));
        if !hint.is_empty() {
            let (rect, response) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, open, format!("À quoi sert : {text}")));
            let hovered = response.hovered();
            let colour = if open || hovered { theme::ACCENT() } else { theme::WEAK() };
            if open {
                ui.painter().circle_filled(rect.center(), 7.5, theme::ACCENT().gamma_multiply(0.18));
            }
            ui.painter().circle_stroke(rect.center(), 7.0, egui::Stroke::new(1.2, colour));
            ui.painter().text(rect.center() + vec2(0.0, 0.5), egui::Align2::CENTER_CENTER, "i", egui::FontId::proportional(11.5), colour);
            let tip = if open { "Replier l'explication" } else { "À quoi sert cette carte ? (clic)" };
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                open = !open;
                ui.data_mut(|data| data.insert_temp(id, open));
            }
        }
    });
    if open && !hint.is_empty() {
        ui.add(egui::Label::new(RichText::new(hint).color(theme::WEAK())).wrap());
    }
    ui.add_space(2.0);
}

/// Folds the side panel away (`open`: it is open now), or brings it back.
fn fold_button(ui: &mut egui::Ui, open: bool) -> egui::Response {
    let label = if open { "Replier le menu" } else { "Déplier le menu" };
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let hovered = response.hovered();
    // Only the arrow answers the pointer, leaning to where the panel goes; the usual look has its square.
    let usual = theme::finish() == Finish::Usual;
    if hovered && usual {
        ui.painter().rect_filled(rect, 6.0, theme::HOVER());
    }
    let ink = if !hovered { theme::WEAK() } else if usual { theme::TEXT() } else { theme::ACCENT() };
    let lean = if usual { 0.0 } else { 3.0 * ui.ctx().animate_bool_with_time(response.id.with("lit"), hovered, theme::lasts(0.12)) };
    let rect = rect.translate(vec2(-lean, 0.0));
    match theme::icon_font(14.0) {
        Some(font) => { ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, if open { icon::CHEVRON_LEFT } else { icon::CHEVRON_RIGHT }, font, ink); }
        None => { ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, if open { "«" } else { "»" }, egui::FontId::proportional(18.0), ink); }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label)
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    /// The one thing the card is for.
    Main,
    /// The same, its colours always moving: the time they go by.
    Living(f64),
    Danger,
}

/// A button with an icon before its words. Without `width`, as wide as its words.
/// How long the pointer rests on a text cut short before it shows whole, in seconds.
const REST: f32 = 1.2;

/// A text cut with "…" to fit `room`, and whether it had to be.
fn elide(ui: &egui::Ui, text: &str, font: &egui::FontId, room: f32) -> (String, bool) {
    let width = |shown: &str| ui.painter().layout_no_wrap(shown.to_owned(), font.clone(), theme::TEXT()).size().x;
    if width(text) <= room {
        return (text.to_owned(), false);
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut low, mut high) = (0, chars.len());
    // The most characters that fit with the "…".
    while low < high {
        let middle = (low + high).div_ceil(2);
        let shown: String = chars[..middle].iter().collect::<String>().trim_end().to_owned() + "…";
        if width(&shown) <= room { low = middle } else { high = middle - 1 }
    }
    (chars[..low].iter().collect::<String>().trim_end().to_owned() + "…", true)
}

/// The whole of a text cut short, in big, once the pointer has rested on it a moment.
fn whole_on_rest(response: &egui::Response, text: &str) {
    if !response.hovered() {
        return;
    }
    let rested = response.ctx.input(|i| i.pointer.time_since_last_movement());
    if rested >= REST {
        response.show_tooltip_ui(|ui| {
            ui.set_max_width(460.0);
            ui.label(RichText::new(text).size(17.0).color(theme::TEXT()));
        });
    } else {
        response.ctx.request_repaint_after(std::time::Duration::from_secs_f32(REST - rested + 0.05));
    }
}

/// How long the lights take to go once round a main button.
const SPIN: f64 = 0.9;

/// Where the lights of a main button's edge stand: once round, fast and
/// slowing to a stop, when the pointer comes onto it and again at each press;
/// still after that.
fn spin(ui: &egui::Ui, id: egui::Id, hovered: bool, held: bool) -> f32 {
    if theme::is_plain() {
        return 0.0;
    }
    let key = id.with("spin");
    let now = ui.input(|i| i.time);
    let pressed = held && ui.input(|i| i.pointer.any_pressed());
    let started: Option<f64> = ui.ctx().data(|d| d.get_temp(key));
    let started = match (hovered || held, started) {
        (false, _) => {
            ui.ctx().data_mut(|d| d.remove::<f64>(key));
            return 0.0;
        }
        (true, Some(start)) if !pressed => start,
        _ => {
            ui.ctx().data_mut(|d| d.insert_temp(key, now));
            now
        }
    };
    let along = ((now - started) / SPIN).clamp(0.0, 1.0) as f32;
    if along < 1.0 {
        ui.ctx().request_repaint();
    }
    egui::emath::easing::cubic_out(along)
}

fn icon_button(ui: &mut egui::Ui, icon: Option<char>, label: &str, look: Look, width: Option<f32>) -> egui::Response {
    sized_button(ui, icon, label, look, width, 30.0)
}

fn sized_button(ui: &mut egui::Ui, icon: Option<char>, label: &str, look: Look, width: Option<f32>, height: f32) -> egui::Response {
    let icon_font = icon.and(theme::icon_font(15.0));
    let lead = if icon_font.is_some() { 24.0 } else { 0.0 };
    let mut font = egui::TextStyle::Button.resolve(ui.style());
    if height < 28.0 {
        font.size = 12.0;
    }
    let words = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), theme::TEXT()).size();
    let size = vec2(width.unwrap_or(words.x + lead + 24.0), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    // In a button of a set width, words too long are cut, and shown whole when the pointer rests.
    let (shown, cut) = elide(ui, label, &font, (size.x - lead - 24.0).max(10.0));
    if cut {
        whole_on_rest(&response, label);
    }
    if ui.is_rect_visible(rect) {
        let (hovered, held) = (response.hovered() && enabled, response.is_pointer_button_down_on() && enabled);
        let (fill, ink) = match look {
            Look::Main | Look::Living(_) => (if held { theme::ACCENT().gamma_multiply(0.8) } else if hovered { theme::ACCENT_HOVER() } else { theme::ACCENT() }, Color32::WHITE),
            Look::Danger => (if hovered { BAD.gamma_multiply(0.22) } else { Color32::TRANSPARENT }, BAD),
            Look::Plain => (if held { theme::HELD() } else if hovered { theme::HOVER() } else { theme::IDLE() }, theme::TEXT()),
        };
        let ink = if enabled { ink } else { ink.gamma_multiply(0.45) };
        let painter = ui.painter();
        let dressed = theme::finish() != Finish::Usual;
        let round = theme::pill(rect, 7.0);
        let ink = if matches!(look, Look::Main | Look::Living(_)) && enabled { if dressed && look == Look::Main { Color32::WHITE } else { theme::NEON_INK() } } else { ink };
        if let (Look::Living(time), true) = (look, enabled) {
            let spin = spin(ui, response.id, hovered, held);
            theme::living_box(painter, rect, round, ui.ctx().animate_bool_with_time(response.id.with("lit"), hovered || held, theme::lasts(0.15)), time, spin);
        } else if dressed && enabled && look != Look::Plain {
            let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), hovered || held, theme::lasts(0.15));
            if look == Look::Main {
                // A little darker than the accent: white is read on it.
                theme::full_box(painter, rect, round, (theme::mix(theme::ACCENT(), Color32::BLACK, 0.16), theme::mix(theme::ACCENT2(), Color32::BLACK, 0.16)), lit, held);
            } else {
                if glass::worn() {
                    glass::pane(painter, rect, round, BAD, 0.16 + 0.18 * lit);
                } else {
                    painter.rect_filled(rect, round, BAD.gamma_multiply(0.09 + 0.14 * lit));
                }
            }
        } else if look == Look::Main && enabled {
            let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), hovered || held, theme::lasts(0.15));
            let turn = spin(ui, response.id, hovered, held);
            theme::neon_box(painter, rect, round, if held { 1.0 } else { lit * 0.8 }, lit, turn);
        } else {
            match look {
                Look::Plain if enabled => {
                    let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), hovered || held, theme::lasts(0.15));
                    theme::button_box(painter, rect, round, lit, held);
                }
                _ => { painter.rect_filled(rect, round, if glass::worn() { fill.gamma_multiply(0.5) } else { fill }); }
            }
        }
        if look == Look::Danger {
            painter.rect_stroke(rect, round, egui::Stroke::new(1.0, BAD.gamma_multiply(0.5)), egui::StrokeKind::Inside);
        }
        // Words in the middle of a button sized to them, from the left in a wide one.
        let start = if width.is_some() { rect.left() + 12.0 } else { rect.center().x - (lead + words.x) / 2.0 };
        if let (Some(icon), Some(icon_font)) = (icon, icon_font) {
            painter.text(egui::pos2(start + 8.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, icon_font, ink);
        }
        painter.text(egui::pos2(start + lead, rect.center().y), egui::Align2::LEFT_CENTER, shown, font, ink);
    }
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// A button with only words, for a dialog or a card: as egui draws it in a menu
/// and in the usual window, as every other button in the other finishes.
fn push(ui: &mut egui::Ui, label: impl Into<String>) -> egui::Response {
    push_as(ui, label, Look::Plain)
}

fn push_as(ui: &mut egui::Ui, label: impl Into<String>, look: Look) -> egui::Response {
    let label = label.into();
    if theme::finish() == Finish::Usual || egui::containers::menu::is_in_menu(ui) {
        let words = RichText::new(&label);
        return ui.button(if look == Look::Danger { words.color(BAD) } else { words });
    }
    icon_button(ui, None, &label, look, None)
}

/// The same, when it can be pushed.
fn push_if(ui: &mut egui::Ui, can: bool, label: impl Into<String>, look: Look) -> egui::Response {
    ui.add_enabled_ui(can, |ui| push_as(ui, label, look)).inner
}

/// Around a dialog: with room about it when the window is not dressed as usual.
fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    let style = ctx.global_style();
    let frame = egui::Frame::popup(&style);
    if theme::finish() == Finish::Usual { frame } else { frame.inner_margin(18).corner_radius(theme::round(12.0)) }
}

/// A small one, in a line of words.
fn tiny(ui: &mut egui::Ui, label: impl Into<String>) -> egui::Response {
    tiny_as(ui, label, Look::Plain)
}

fn tiny_as(ui: &mut egui::Ui, label: impl Into<String>, look: Look) -> egui::Response {
    let label = label.into();
    if theme::finish() == Finish::Usual || egui::containers::menu::is_in_menu(ui) {
        let words = RichText::new(&label);
        return ui.add(egui::Button::new(if look == Look::Danger { words.color(BAD) } else { words }).small());
    }
    sized_button(ui, None, &label, look, None, 22.0)
}

/// A text cut at `count` characters with "…", and whether it was.
fn elide_plain(text: &str, count: usize) -> (String, bool) {
    if text.chars().count() <= count {
        return (text.to_owned(), false);
    }
    (text.chars().take(count - 1).collect::<String>().trim_end().to_owned() + "…", true)
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

enum ChangesNext {
    Merge(String),
    Discard,
}

/// What a task changed: its commits, its files on the left, the chosen file's
/// lines on the right with what was added in green and what was removed in red.
fn changes_view(ui: &mut egui::Ui, changes: &Changes, chosen: &mut usize) {
    if !changes.commits.is_empty() {
        egui::CollapsingHeader::new(RichText::new(format!("{} commit(s)", changes.commits.len())).color(theme::WEAK())).id_salt("changes-commits").show(ui, |ui| {
            for commit in &changes.commits {
                ui.label(RichText::new(format!("• {commit}")).small());
            }
        });
    }
    if changes.files.is_empty() {
        ui.add_space(12.0);
        ui.label(RichText::new("Aucun changement pour l'instant.").color(theme::WEAK()));
        ui.add_space(12.0);
        return;
    }
    let (added, removed) = changes.files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{} fichier(s)", changes.files.len())).color(theme::WEAK()));
        ui.label(RichText::new(format!("+{added}")).color(OK));
        ui.label(RichText::new(format!("−{removed}")).color(BAD));
    });
    *chosen = (*chosen).min(changes.files.len() - 1);
    let height = ui.available_height().max(120.0);
    ui.horizontal_top(|ui| {
        let list_width = 280.0;
        ui.allocate_ui_with_layout(vec2(list_width, height), Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(vec2(list_width, height));
            egui::ScrollArea::vertical().id_salt("changes-files").auto_shrink([false, false]).show(ui, |ui| {
                for (at, file) in changes.files.iter().enumerate() {
                    if file_row(ui, file, at == *chosen).clicked() {
                        *chosen = at;
                    }
                }
            });
        });
        let file = &changes.files[*chosen];
        egui::Frame::new().fill(view::BACKGROUND).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
            let size = vec2(ui.available_width(), height - 16.0);
            ui.set_min_size(size);
            ui.set_max_size(size);
            if file.binary {
                ui.label(RichText::new("Fichier binaire : son contenu ne s'affiche pas.").color(theme::WEAK()));
                return;
            }
            if file.lines.is_empty() {
                ui.label(RichText::new(if file.kind == 'R' { "Renommé, sans autre changement." } else { "Fichier vide." }).color(theme::WEAK()));
                return;
            }
            // One line under the other, not in the row this sits in.
            ui.vertical(|ui| diff_lines(ui, file));
        });
    });
}

/// A file's lines, only those on screen drawn: a big change stays smooth.
fn diff_lines(ui: &mut egui::Ui, file: &FileChange) {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let row = ui.fonts_mut(|fonts| fonts.row_height(&font)) + 2.0;
    egui::ScrollArea::both().id_salt(("changes-lines", &file.path)).auto_shrink([false, false]).show_rows(ui, row, file.lines.len(), |ui, rows| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for line in &file.lines[rows] {
            let (ink, fill) = if line.starts_with("@@") {
                (theme::ACCENT(), Color32::TRANSPARENT)
            } else if line.starts_with('+') {
                (OK, OK.gamma_multiply(0.14))
            } else if line.starts_with('-') {
                (BAD, BAD.gamma_multiply(0.14))
            } else {
                (theme::TEXT().gamma_multiply(0.8), Color32::TRANSPARENT)
            };
            let galley = ui.painter().layout_no_wrap(line.replace('\t', "    "), font.clone(), ink);
            let width = (galley.size().x + 8.0).max(ui.available_width());
            let (rect, _) = ui.allocate_exact_size(vec2(width, row), Sense::hover());
            if fill != Color32::TRANSPARENT {
                ui.painter().rect_filled(rect, 0.0, fill);
            }
            ui.painter().galley(egui::pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0), galley, ink);
        }
    });
}

/// One file in the changes list: what happened to it, its name, how much moved.
fn file_row(ui: &mut egui::Ui, file: &FileChange, chosen: bool) -> egui::Response {
    let (letter, colour) = match file.kind {
        'A' => ("A", OK),
        'D' => ("S", BAD),
        'R' => ("R", RUN),
        _ => ("M", theme::WEAK()),
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let name = file.path.rsplit('/').next().unwrap_or(&file.path).to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::SelectableLabel, true, &file.path));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if chosen {
            painter.rect_filled(rect, 5.0, theme::HELD());
        } else if response.hovered() {
            painter.rect_filled(rect, 5.0, theme::HOVER());
        }
        let mid = rect.center().y;
        painter.text(egui::pos2(rect.left() + 8.0, mid), egui::Align2::LEFT_CENTER, letter, theme::bold(13.0), colour);
        let counts = format!("+{} −{}", file.added, file.removed);
        let small = egui::FontId::proportional(11.5);
        let counts_width = painter.layout_no_wrap(counts.clone(), small.clone(), theme::WEAK()).size().x;
        let room = rect.width() - 26.0 - counts_width - 14.0;
        let font = egui::FontId::proportional(13.5);
        let mut shown = name.clone();
        while shown.chars().count() > 4 && painter.layout_no_wrap(shown.clone(), font.clone(), theme::TEXT()).size().x > room {
            shown = format!("{}…", crate::system::head(&shown, shown.chars().count().saturating_sub(3)));
        }
        painter.text(egui::pos2(rect.left() + 26.0, mid), egui::Align2::LEFT_CENTER, shown, font, theme::TEXT());
        painter.text(egui::pos2(rect.right() - 6.0, mid), egui::Align2::RIGHT_CENTER, counts, small, theme::WEAK());
    }
    let hint = match &file.was {
        Some(was) => format!("{was} → {}", file.path),
        None => file.path.clone(),
    };
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint)
}

/// A button the width of the side panel.
fn wide_with(ui: &mut egui::Ui, icon: char, label: &str, look: Look) -> bool {
    let width = ui.available_width();
    icon_button(ui, Some(icon), label, look, Some(width)).clicked()
}

/// A label before what it names, all of them the same width so the pickers line up.
fn labelled<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(64.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(64.0);
            ui.label(RichText::new(label).color(theme::WEAK()));
        });
        add(ui)
    }).inner
}

fn pick(ui: &mut egui::Ui, id: &str, value: &str, options: &[(String, String)]) -> Option<String> {
    let shown = options.iter().find(|o| o.0 == value).map(|o| o.1.clone()).unwrap_or_else(|| value.to_owned());
    let mut chosen = None;
    let width = (ui.available_width() - 4.0).clamp(60.0, 190.0);
    let font = egui::TextStyle::Button.resolve(ui.style());
    // The arrow and the margins take about 30 points.
    let (cut, was_cut) = elide(ui, &shown, &font, width - 30.0);
    let picked = egui::ComboBox::from_id_salt(id).selected_text(cut).width(width).truncate().show_ui(ui, |ui| {
        ui.set_max_width(420.0);
        for (key, label) in options {
            if ui.add(egui::Button::selectable(key == value, label).truncate()).on_hover_text(label).clicked() {
                chosen = Some(key.clone());
            }
        }
    });
    if was_cut {
        whole_on_rest(&picked.response, &shown);
    }
    chosen
}

fn owned(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

impl App {
    pub fn new(atelier: Arc<Atelier>, probe: Option<Probe>) -> Self {
        let (done_tx, done_rx) = channel();
        let state = atelier.state();
        // A probe shows the page it is told; else the one left last time.
        let kept = state["settings"]["page"].as_str().map(str::to_owned);
        let tab = match probe.as_ref().map_or(kept.as_deref(), |p| p.tab.as_deref()) {
            Some("home") => Tab::Home,
            Some("projects") => Tab::Projects,
            Some("models") => Tab::Models,
            Some("project") => Tab::Projects,
            Some("connections") => Tab::Links,
            Some("model") => Tab::Model,
            Some("settings") => Tab::Settings,
            _ => Tab::Work,
        };
        // A probe can open things, to see them without clicking.
        if probe.is_some() && let Ok(account) = std::env::var("ATELIER_PROBE_SESSION") {
            for account in account.split(',') {
                let _ = atelier.open_free_session(account);
            }
        }
        if probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("blender-view") {
            let _ = atelier.show_blender();
        }
        if probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("shell") {
            let _ = atelier.open_shell();
            let _ = atelier.open_shell();
        }
        // The card of a game being linked to Studio, to see it without clicking.
        let linking = (probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("linking"))
            .then(|| Linking { project: state["project"].as_str().unwrap_or("").to_owned(), started: Instant::now() });
        // The card of an account signing in, the same way.
        let signing = (probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("signing"))
            .then(|| Signing { id: "claude".into(), name: "Claude Code".into(), provider: "claude".into(), terminal: String::new(),
                               hidden: false, read_at: Instant::now(), ended: None, back: (Tab::Links, None) });
        // A probe can show one tab of the project's page.
        let mut insights = insight::Insights::default();
        insights.shown = probe.as_ref().and_then(|_| std::env::var("ATELIER_PROBE_INSIGHT").ok()).and_then(|n| insight::Shown::named(&n)).unwrap_or_default();
        let blending = (probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("blender")).then(Instant::now);
        // The first task's changes, read at once: the picture is taken later.
        let dialog = match &state["tasks"][0] {
            task if probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("changes") && task.is_object() => {
                let ident = task["id"].as_str().unwrap_or("").to_owned();
                let read = atelier.task_changes(&ident).map_err(|p| p.to_string());
                Dialog::Changes { ident, whose: Whose::Task, title: task["title"].as_str().unwrap_or("").to_owned(), branch: task["branch"].as_str().unwrap_or("").to_owned(),
                                  loaded: Arc::new(Mutex::new(Some(read))), chosen: 0 }
            }
            _ if probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("allowed") => {
                Dialog::Allowed { project: state["project"].as_str().unwrap_or("").to_owned(), rule: "bash tools/build.sh --release".to_owned(), request: None }
            }
            _ if probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("search") => {
                Dialog::Search { text: std::env::var("ATELIER_PROBE_SEARCH").unwrap_or_default(), chosen: 0 }
            }
            _ if probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("new-task") => {
                Dialog::NewTask { project: state["project"].as_str().unwrap_or("").to_owned(), account: "claude".to_owned(), task: String::new(), images: Vec::new() }
            }
            _ if probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("requests") => Dialog::Requests,
            _ if probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("often") => Dialog::OftenAsked,
            _ if probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("skills") => Dialog::Skills { list: atelier.skills(), said: String::new() },
            _ => Dialog::None,
        };
        let project_open = if probe.is_some() {
            match tab {
                // A subject of the settings.
                Tab::Settings => std::env::var("ATELIER_PROBE_SUBJECT").ok(),
                _ => (std::env::var("ATELIER_PROBE_TAB").as_deref() == Ok("project")).then(|| state["project"].as_str().unwrap_or("").to_owned()),
            }
        } else {
            state["settings"]["page_project"].as_str().filter(|p| !p.is_empty() && tab == Tab::Projects).map(str::to_owned)
        };
        Self { atelier, state, opening: None, read_at: Instant::now(), window_read: Instant::now(), tab, dialog, notice: String::new(), focused: None, reveal: None, tree: egui_tiles::Tree::empty("panes"), logins_read_at: None, watch: sounds::Watch::default(), playing: Default::default(), dialog_notice: String::new(),
               project_view: Arc::new(Mutex::new(Value::Null)), project_reading: Arc::new(AtomicBool::new(false)),
               project_views: Default::default(), project_views_reading: Default::default(), project_views_read: None, project_filter: String::new(), library: Library::default(), insights,
               project_open, rojo_answers: Default::default(), rojo_reading: Default::default(), rojo_read: None, history: Vec::new(), page_since: Instant::now(), project_read: Instant::now() - std::time::Duration::from_secs(60), waiting: Vec::new(),
               links: Arc::new(Mutex::new(Value::Null)), links_reading: Arc::new(AtomicBool::new(false)), links_read_at: None, linking, signing, blending, blender_view: BlenderView::default(),
               probe, frames: 0, causes: Default::default(), done_tx, done_rx, chats: Default::default(), finished_at: Default::default(), lives: Default::default(), textures: Default::default(), roulette: roulette::Roulette::starting(), team: std::env::var("ATELIER_PROBE_TEAM").is_ok(), forward: None, after_menu: None, bar_to: None }
    }

    /// Git and folders take a moment: slow actions leave the window's thread.
    fn in_background(&self, ctx: &egui::Context, work: impl FnOnce(&Arc<Atelier>) -> Result<(), String> + Send + 'static) {
        let (atelier, tx, ctx) = (self.atelier.clone(), self.done_tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(work(&atelier));
            ctx.request_repaint();
        });
    }

    fn account_options(&self) -> Vec<(String, String)> {
        self.atelier.accounts().iter().map(|a: &Account| (a.id.clone(), a.name.clone())).collect()
    }

    fn project_options(&self) -> Vec<(String, String)> {
        self.state["project_list"].as_array().into_iter().flatten()
            .filter_map(|p| p["name"].as_str().map(|n| (n.to_owned(), n.to_owned()))).collect()
    }

    /// The branch open in a project's folder, and them all for a list, read
    /// by git meanwhile, not in the thread that draws the window.
    fn read_branches(&self, ctx: &egui::Context, project: &str) -> Branches {
        let slot: Branches = Arc::new(Mutex::new(None));
        let (atelier, filled, ctx, project) = (self.atelier.clone(), slot.clone(), ctx.clone(), project.to_owned());
        std::thread::spawn(move || {
            let read = match atelier.project_branches(Some(&project)) {
                Ok(view) => {
                    let names = view["branches"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str()).map(|name| (name.to_owned(), name.to_owned())).collect();
                    (view["open"].as_str().unwrap_or("").to_owned(), names)
                }
                Err(_) => (String::new(), Vec::new()),
            };
            *filled.lock().unwrap() = Some(read);
            ctx.request_repaint();
        });
        slot
    }

    fn new_mission(&mut self, ctx: &egui::Context) {
        let project = self.current_project();
        self.new_mission_in(ctx, project);
    }

    fn new_mission_in(&mut self, ctx: &egui::Context, project: String) {
        let reading = Some(self.read_branches(ctx, &project));
        self.dialog = Dialog::NewMission { project, from: String::new(), branches: Vec::new(), mission: String::new(), reading };
    }

    /// The changes window opens at once; git reads them meanwhile, not in the
    /// thread that draws the window.
    fn open_changes(&mut self, ctx: &egui::Context, ident: &str, whose: Whose, title: &str) {
        let loaded = Arc::new(Mutex::new(None));
        let (atelier, slot, ctx, wanted) = (self.atelier.clone(), loaded.clone(), ctx.clone(), ident.to_owned());
        std::thread::spawn(move || {
            let read = match whose {
                Whose::Task => atelier.task_changes(&wanted),
                Whose::Agent => atelier.agent_changes(&wanted),
            };
            *slot.lock().unwrap() = Some(read.map_err(|p| p.to_string()));
            ctx.request_repaint();
        });
        self.dialog = Dialog::Changes { ident: ident.to_owned(), whose, title: title.to_owned(), branch: format!("atelier/{ident}"), loaded, chosen: 0 };
    }

    fn current_project(&self) -> String {
        self.state["project"].as_str().unwrap_or("").to_owned()
    }

    fn side(&mut self, ui: &mut egui::Ui) {
        // As tall as it will be, known before it is drawn: it slides without shaking.
        let id = egui::Id::new("consumption");
        let rest: Option<f32> = ui.data(|d| d.get_temp(id.with("rest")));
        let mut panel = egui::Panel::bottom("side-footer").frame(egui::Frame::NONE).show_separator_line(false);
        if let Some(rest) = rest {
            panel = panel.exact_size(rest + slid(ui.ctx(), id, self.consumption_open(ui.ctx())).1);
        }
        panel.show(ui, |ui| {
            let top = ui.cursor().top();
            self.footer(ui);
            let tall = ui.cursor().top() - top - slid(ui.ctx(), id, self.consumption_open(ui.ctx())).1;
            if rest.is_none_or(|rest| (rest - tall).abs() > 0.5) {
                ui.data_mut(|d| d.insert_temp(id.with("rest"), tall));
                ui.ctx().request_repaint();
            }
        });
        let logins_read_at = self.logins_read_at;
        ui.horizontal(|ui| {
            let mut name = egui::text::LayoutJob::default();
            for (part, ink) in [("Ai", theme::ACCENT()), ("-telier", theme::TEXT())] {
                name.append(part, 0.0, egui::TextFormat::simple(theme::bold(20.0), ink));
            }
            ui.label(name);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if fold_button(ui, true).clicked() {
                    self.setting("side", "closed");
                }
                let light = theme::is_light();
                let (rect, response) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                let label = if light { "Thème sombre" } else { "Thème clair" };
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
                if response.hovered() {
                    ui.painter().rect_filled(rect, 6.0, theme::IDLE());
                }
                if let Some(font) = theme::icon_font(14.0) {
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, if light { icon::MOON } else { icon::SUN }, font, theme::WEAK());
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label).clicked() {
                    self.setting("theme", if light { "dark" } else { "light" });
                }
            });
        });
        self.logins_read_at = logins_read_at;
        ui.add_space(2.0);
        block(ui, |ui| {
            self.project_switch(ui);
            self.rojo_line(ui);
            block_rule(ui);
            self.search_line(ui);
        });
        let width = ui.available_width();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Nothing in it may widen the panel: what is too long is cut.
            ui.set_max_width(width);
            block(ui, |ui| self.start_area(ui));
            // Dressed otherwise, what is set once waits at the foot with the figures.
            let places = if self.finish() == Finish::Usual { 0..7 } else { 0..4 };
            block(ui, |ui| self.nav(ui, places));
            self.running(ui);
        });
    }

    /// The way to start: a new task, the others behind a +, and the session's
    /// settings folded into one line.
    fn start_area(&mut self, ui: &mut egui::Ui) {
        let settings = self.state["settings"].clone();
        let chosen = settings["account"].as_str().unwrap_or("claude").to_owned();
        let width = ui.available_width();
        if icon_button(ui, Some(icon::TASK), "Nouvelle tâche", Look::Living(self.drift(ui.ctx())), Some(width)).clicked() {
            self.dialog = Dialog::NewTask { project: self.current_project(), account: chosen.clone(), task: String::new(), images: Vec::new() };
        }
        ui.horizontal(|ui| {
            let width = ui.available_width() - 38.0;
            if icon_button(ui, Some(icon::CHAT), "Session libre", Look::Plain, Some(width)).on_hover_text("Une session Claude Code (ou Antigravity) ouverte tout de suite, comme chef d'orchestre").clicked() {
                match self.atelier.open_free_session(&chosen) {
                    Ok(terminal) => self.reveal_terminal(&terminal.id),
                    Err(problem) => self.notice = problem.to_string(),
                }
            }
            let (rect, more) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
            more.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Autres façons de commencer"));
            let lit = ui.ctx().animate_bool_with_time(more.id.with("lit"), more.hovered(), theme::lasts(0.15));
            theme::button_box(ui.painter(), rect, theme::pill(rect, 7.0), lit, more.is_pointer_button_down_on());
            // Drawn, not written: a letter sits too low in its line.
            let (middle, arm) = (egui::emath::GuiRounding::round_to_pixels(rect.center(), ui.ctx().pixels_per_point()), 5.5);
            for out in [vec2(arm, 0.0), vec2(0.0, arm)] {
                ui.painter().line_segment([middle - out, middle + out], egui::Stroke::new(1.5, theme::TEXT()));
            }
            let more = more.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Super agent, agent local");
            egui::Popup::menu(&more).width(220.0).show(|ui| {
                if icon_button(ui, Some(icon::FLAG), "Nouveau super agent", Look::Plain, Some(210.0)).on_hover_text("Une IA seule sur une grosse tâche, dans sa branche ; elle peut lancer des sub agents").clicked() {
                    self.new_mission(ui.ctx());
                }
                if icon_button(ui, Some(icon::ROBOT), "Nouvel agent local", Look::Plain, Some(210.0)).on_hover_text("Gratuit, pour une petite tâche, sur ta carte graphique").clicked() {
                    self.dialog = Dialog::NewAgent { project: self.current_project(), title: String::new(), task: String::new() };
                }
            });
        });
        // What the next sessions use, in one line; a click unfolds the choices.
        let account = self.atelier.accounts().into_iter().find(|a| a.id == chosen).map(|a| a.name).unwrap_or_else(|| chosen.clone());
        let mut line = account;
        if chosen.starts_with("claude") {
            for (key, list) in [("claude_model", &CLAUDE_MODELS[..]), ("claude_effort", &CLAUDE_EFFORTS[..])] {
                let value = settings[key].as_str().unwrap_or("");
                if let Some((_, label)) = list.iter().find(|(k, _)| *k == value) {
                    line.push_str(" · ");
                    line.push_str(label);
                }
            }
        }
        let id = egui::Id::new("session-settings");
        let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, open, "Réglages des sessions"));
        if response.hovered() {
            ui.painter().rect_filled(rect, 6.0, theme::IDLE());
        }
        let font = egui::FontId::proportional(12.0);
        let (shown, _) = elide(ui, &line, &font, rect.width() - 30.0);
        ui.painter().text(egui::pos2(rect.left() + 6.0, rect.center().y), egui::Align2::LEFT_CENTER, shown, font, theme::WEAK());
        ui.painter().text(egui::pos2(rect.right() - 10.0, rect.center().y), egui::Align2::CENTER_CENTER, if open { "▴" } else { "▾" }, egui::FontId::proportional(12.0), theme::WEAK());
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Le compte, le modèle et l'effort des prochaines sessions").clicked() {
            open = !open;
            ui.data_mut(|d| d.insert_temp(id, open));
        }
        slide(ui, id, open, |ui| self.session_settings(ui, &settings, &chosen));
    }

    /// What runs, under the places of the bar.
    fn running(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let running = ["tasks", "terminals", "agents", "free_sessions"].iter().any(|key| self.state[*key].as_array().is_some_and(|list| !list.is_empty()));
        let requests = self.state["requests"].as_u64().unwrap_or(0);
        let often = self.state["often_asked"].as_u64().unwrap_or(0);
        if running || requests > 0 || often > 0 {
            block(ui, |ui| self.running_block(ui, running, requests, often));
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
    }

    fn running_block(&mut self, ui: &mut egui::Ui, running: bool, requests: u64, often: u64) {
        if running {
            let ctx = ui.ctx().clone();
            self.sessions(ui, &ctx);
        }
        if requests > 0 {
            let link = ui.add(egui::Label::new(RichText::new(format!("{requests} demande(s) en attente du chef ›")).color(sound_colour(Sound::Request))).sense(Sense::click()));
            if link.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Les voir, et en autoriser pour de bon").clicked() {
                self.dialog = Dialog::Requests;
            }
        }
        if often > 0 {
            let text = RichText::new(format!("! {often} commande(s) souvent demandée(s) ›")).strong().color(theme::ACCENT());
            let link = ui.add(egui::Label::new(text).sense(Sense::click()));
            if link.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Les super agents l'ont demandée 10 fois ou plus : tu peux l'autoriser pour de bon").clicked() {
                self.dialog = Dialog::OftenAsked;
            }
        }
    }

    fn session_settings(&mut self, ui: &mut egui::Ui, settings: &Value, chosen: &str) {
        let chosen = chosen.to_owned();
        {
            let accounts = self.account_options();
            labelled(ui, "Compte", |ui| {
                if let Some(value) = pick(ui, "account", &chosen, &accounts) {
                    self.setting("account", &value);
                }
            });
            if chosen.starts_with("claude") {
                labelled(ui, "Modèle", |ui| {
                    if let Some(value) = pick(ui, "claude_model", settings["claude_model"].as_str().unwrap_or(""), &owned(&CLAUDE_MODELS)) {
                        self.setting("claude_model", &value);
                    }
                });
                labelled(ui, "Effort", |ui| {
                    if let Some(value) = pick(ui, "claude_effort", settings["claude_effort"].as_str().unwrap_or(""), &owned(&CLAUDE_EFFORTS)) {
                        self.setting("claude_effort", &value);
                    }
                });
            }
            if chosen == "antigravity" {
                self.agy_pickers(ui, settings, "session");
            }
            if wide_with(ui, icon::PERSON_ADD, "Ajouter un compte", Look::Plain) {
                self.dialog = Dialog::AddAccount { name: String::new(), provider: "claude".to_owned() };
            }
            let selected = self.atelier.accounts().into_iter().find(|a| a.id == chosen && a.home.is_some());
            if let Some(account) = selected {
                let name = account.name.clone();
                if wide_with(ui, icon::DELETE, &format!("Retirer le compte {name}"), Look::Danger) {
                    let ident = account.id.clone();
                    self.dialog = Dialog::Confirm {
                        text: format!("Retirer le compte « {name} » et son dossier de connexion ?"),
                        yes: Box::new(move |atelier| atelier.remove_account(&ident).map_err(|p| p.to_string())),
                    };
                }
            }
        }
    }

    fn sessions(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        ui.painter().text(egui::pos2(rect.left() + 4.0, rect.center().y), egui::Align2::LEFT_CENTER, "En cours", theme::bold(12.5), theme::WEAK());
        if self.finish() == Finish::Usual {
            self.layout_switch(ui, rect, 12.0);
        }
        let terminals = self.state["terminals"].as_array().cloned().unwrap_or_default();
        let by_id = |id: &Value| terminals.iter().find(|t| t["id"] == *id);
        let mut empty = true;
        let tasks = self.state["tasks"].as_array().cloned().unwrap_or_default();
        let paused = tasks.iter().filter(|t| t["running"] != true && !put_away(t)).count();
        for task in tasks.into_iter().filter(|t| t["running"] == true) {
            empty = false;
            let (colour, tag) = task_state(&task, by_id(&task["terminal"]));
            let tag = format!("{tag} · {}", duration(task["worked"].as_i64().unwrap_or(0)));
            let name = task["title"].as_str().unwrap_or("");
            let row = self.row_response(ui, Mark::of(&task), colour, name, &tag);
            if row.clicked() {
                self.open_task(&task);
            }
            self.task_menu(&row, &task);
        }
        let kept = self.state["free_sessions"].as_array().cloned().unwrap_or_default();
        for terminal in terminals.iter().filter(|t| t["task"].is_null()) {
            empty = false;
            let colour = session_colour(&terminal);
            let free = kept.iter().find(|s| s["terminal"] == terminal["id"]);
            let worked = free.map(|s| s["worked"].as_i64().unwrap_or(0)).unwrap_or_else(|| terminal["worked"].as_i64().unwrap_or(0));
            let row = self.row_response(ui, Mark::Dot, colour, terminal["title"].as_str().unwrap_or(""), &duration(worked));
            if row.clicked() {
                self.reveal_terminal(terminal["id"].as_str().unwrap_or(""));
            }
            if let Some(free) = free {
                self.free_session_menu(&row, free);
            }
        }
        for agent in self.state["agents"].as_array().cloned().unwrap_or_default() {
            empty = false;
            let status = agent["status"].as_str().unwrap_or("");
            let name = format!("{}{}", if agent["parent"].is_null() { "" } else { "↳ " }, agent["title"].as_str().unwrap_or(""));
            let tag = format!("{} · {}", status_label(status), duration(agent["elapsed"].as_i64().unwrap_or(0)));
            if self.row(ui, Mark::Dot, status_colour(status), &name, &tag) {
                self.tab = Tab::Work;
                self.reveal = Some(format!("a-{}", agent["id"].as_str().unwrap_or("")));
            }
        }
        let resting: Vec<&Value> = kept.iter().filter(|s| s["terminal"].is_null() && s["finished"].is_null()).collect();
        let finished: Vec<Value> = kept.iter().filter(|s| s["terminal"].is_null() && !s["finished"].is_null()).cloned().collect();
        if !resting.is_empty() {
            empty = false;
            ui.add_space(4.0);
            ui.label(RichText::new("Sessions libres en pause").small().color(theme::WEAK()));
            for free in resting {
                let tag = duration(free["worked"].as_i64().unwrap_or(0));
                let row = self.free_row(ui, free, &tag)
                    .on_hover_text("Reprendre cette session, avec sa conversation (clic droit : renommer, terminer, retirer)");
                if row.clicked() {
                    self.resume_free(free["id"].as_str().unwrap_or(""));
                }
                self.free_session_menu(&row, free);
            }
        }
        if paused > 0 {
            let words = if paused == 1 { "1 discussion en pause".to_owned() } else { format!("{paused} discussions en pause") };
            if empty && finished.is_empty() {
                ui.label(RichText::new("Rien ne tourne en ce moment.").size(12.5).color(theme::WEAK()));
                ui.add_space(2.0);
            }
            let (rect, link) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
            link.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{words} ›")));
            let painter = ui.painter();
            theme::button_box(painter, rect, theme::pill(rect, 7.0), ui.ctx().animate_bool_with_time(link.id.with("lit"), link.hovered(), theme::lasts(0.15)), link.is_pointer_button_down_on());
            // Two bars: paused.
            for side in [-2.5, 2.5] {
                painter.rect_filled(egui::Rect::from_center_size(egui::pos2(rect.left() + 18.0 + side, rect.center().y), vec2(2.5, 10.0)), 1.0, theme::WEAK());
            }
            painter.text(egui::pos2(rect.left() + 36.0, rect.center().y), egui::Align2::LEFT_CENTER, &words, egui::FontId::proportional(12.5), theme::TEXT());
            painter.text(egui::pos2(rect.right() - 12.0, rect.center().y), egui::Align2::CENTER_CENTER, "›", egui::FontId::proportional(15.0), theme::WEAK());
            if link.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Elles sont dans la page de leur projet").clicked() {
                let current = self.current_project();
                self.go(Tab::Projects, (!current.is_empty()).then_some(current));
            }
        } else if empty {
            ui.weak("Rien pour l'instant.");
        }
        self.finished_list(ui, finished);
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
    }

    /// The free sessions the player marked finished, folded under the rest, the
    /// last finished first: the others are in their project's page. A click
    /// opens one again.
    fn finished_list(&mut self, ui: &mut egui::Ui, mut finished: Vec<Value>) {
        if finished.is_empty() {
            return;
        }
        finished.sort_by(|a, b| b["finished"].as_f64().unwrap_or(0.0).total_cmp(&a["finished"].as_f64().unwrap_or(0.0)));
        ui.add_space(4.0);
        // A probe can show it unfolded.
        let unfolded = self.probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("finished");
        let heading = RichText::new(format!("Archives · {}", finished.len())).small().color(theme::WEAK());
        egui::CollapsingHeader::new(heading).id_salt("finished").default_open(unfolded).show_unindented(ui, |ui| {
            for one in &finished {
                let tag = one["finished"].as_f64().map(pages::day_of).unwrap_or_default();
                let row = self.free_row(ui, one, &tag).on_hover_text("Session libre terminée : un clic la rouvre");
                if row.clicked() {
                    self.resume_free(one["id"].as_str().unwrap_or(""));
                }
                self.free_session_menu(&row, one);
            }
        });
    }

    /// Marks a discussion finished, or not any more. One at work is stopped by
    /// it: asked first.
    fn finish_task(&mut self, task: &Value, finished: bool) {
        let ident = task["id"].as_str().unwrap_or("").to_owned();
        let working = self.state["terminals"].as_array().is_some_and(|all| all.iter().any(|t| t["id"] == task["terminal"] && t["working"] == true));
        if finished && working {
            self.dialog = Dialog::Confirm {
                text: "Cette session travaille encore : l'arrêter et la ranger dans les terminées ?".to_owned(),
                yes: Box::new(move |atelier| atelier.finish_task(&ident, true).map_err(|p| p.to_string())),
            };
            return;
        }
        if let Err(problem) = self.atelier.finish_task(&ident, finished) {
            self.notice = problem.to_string();
        }
        self.read_state();
    }

    /// A discussion's right click, in the bar: finished or not, and its name.
    fn task_menu(&mut self, row: &egui::Response, task: &Value) {
        row.context_menu(|ui| {
            let finished = !task["finished"].is_null();
            if push(ui, if finished { "Remettre en cours" } else { "Marquer comme terminée" }).clicked() {
                self.finish_task(task, !finished);
                ui.close();
            }
            if push(ui, "Renommer…").clicked() {
                self.dialog = Dialog::RenameTask { ident: task["id"].as_str().unwrap_or("").to_owned(), name: task["title"].as_str().unwrap_or("").to_owned() };
                ui.close();
            }
        });
    }

    /// Opens a kept free session again, with its conversation.
    fn resume_free(&mut self, ident: &str) {
        match self.atelier.resume_free_session(ident) {
            Ok(terminal) => {
                self.reveal_terminal(&terminal.id);
                self.read_state();
            }
            Err(problem) => self.notice = problem.to_string(),
        }
    }

    /// A free session not open, on one line, with its two buttons at the end:
    /// finished or not, and off the list.
    fn free_row(&mut self, ui: &mut egui::Ui, free: &Value, tag: &str) -> egui::Response {
        let (ident, name) = (free["id"].as_str().unwrap_or("").to_owned(), free["name"].as_str().unwrap_or("").to_owned());
        let width = ui.available_width();
        let line = ui.allocate_ui_with_layout(vec2((width - 54.0).max(60.0), 24.0), Layout::top_down(Align::Min), |ui| self.row_response(ui, Mark::Dot, OFF, &name, tag));
        let place = |from_left: f32| egui::Rect::from_center_size(egui::pos2(line.response.rect.left() + width - from_left, line.response.rect.center().y), vec2(24.0, 24.0));
        let finished = !free["finished"].is_null();
        let (picture, plain, verb, hint) = if finished { (icon::UNDO, "↺", "Remettre en cours", "Remettre en cours") }
            else { (icon::CHECK, "✔", "Terminer", "Terminée : la ranger dans les archives") };
        let mut done = None;
        if pages::row_tool(ui, (&ident, picture), place(38.0), plain, &format!("{verb} : {name}"), OK).on_hover_text(hint).clicked() {
            done = Some(self.atelier.finish_free_session(&ident, !finished));
        }
        if pages::row_tool(ui, (&ident, icon::DELETE), place(12.0), "🗑", &format!("Supprimer : {name}"), BAD)
            .on_hover_text("La retirer de la liste ; sa conversation reste dans l'historique de Claude ou d'Antigravity").clicked() {
            done = Some(self.atelier.remove_free_session(&ident));
        }
        if let Some(done) = done {
            if let Err(problem) = done {
                self.notice = problem.to_string();
            }
            self.read_state();
        }
        line.inner
    }

    /// A kept free session's right click: its name, or taking it off the list.
    fn free_session_menu(&mut self, row: &egui::Response, free: &Value) {
        let ident = free["id"].as_str().unwrap_or("").to_owned();
        let name = free["name"].as_str().unwrap_or("").to_owned();
        row.context_menu(|ui| {
            if free["running"] != true && push(ui, "Reprendre").clicked() {
                self.resume_free(&ident);
                ui.close();
            }
            if push(ui, "Renommer…").clicked() {
                self.dialog = Dialog::RenameSession { ident: ident.clone(), name: name.clone() };
                ui.close();
            }
            let finished = !free["finished"].is_null();
            if push(ui, if finished { "Remettre en cours" } else { "Marquer comme terminée" }).clicked() {
                if let Err(problem) = self.atelier.finish_free_session(&ident, !finished) {
                    self.notice = problem.to_string();
                }
                self.read_state();
                ui.close();
            }
            if push(ui, "Retirer de la liste").on_hover_text("La session s'arrête et quitte la liste ; sa conversation reste dans l'historique de Claude ou d'Antigravity").clicked() {
                if let Err(problem) = self.atelier.remove_free_session(&ident) {
                    self.notice = problem.to_string();
                }
                self.read_state();
                ui.close();
            }
        });
    }

    /// Shows a task's session, started again if it was closed.
    fn open_task(&mut self, task: &Value) {
        match task["terminal"].as_str() {
            Some(id) => self.reveal_terminal(id),
            None => {
                let ident = task["id"].as_str().unwrap_or("").to_owned();
                match self.atelier.resume_task(&ident) {
                    Ok(view) => {
                        if let Some(id) = view["terminal"].as_str() {
                            self.reveal_terminal(id);
                        }
                        self.read_state();
                    }
                    Err(problem) => self.notice = problem.to_string(),
                }
            }
        }
    }

    fn row(&self, ui: &mut egui::Ui, mark: Mark, colour: Color32, name: &str, tag: &str) -> bool {
        self.row_response(ui, mark, colour, name, tag).clicked()
    }

    /// A row, as one answer for its name and its tag: to click, or to right-click.
    fn row_response(&self, ui: &mut egui::Ui, which: Mark, colour: Color32, name: &str, tag: &str) -> egui::Response {
        let id = ui.next_auto_id();
        if ui.ctx().read_response(id).is_some_and(|r| r.hovered()) || ui.rect_contains_pointer(egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 24.0))) {
            ui.painter().rect_filled(egui::Rect::from_min_size(ui.cursor().min - vec2(4.0, 1.0), vec2(ui.available_width() + 8.0, 24.0)), 6.0, theme::IDLE());
        }
        let response = ui.horizontal(|ui| {
            mark(ui, which, colour);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let tagged = ui.add(egui::Label::new(RichText::new(tag).small().weak()).sense(Sense::click()));
                let named = ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let (shown, cut) = elide(ui, name, &font, ui.available_width());
                    let label = ui.add(egui::Label::new(shown).selectable(false).sense(Sense::click()));
                    if cut {
                        whole_on_rest(&label, name);
                    }
                    label
                }).inner;
                named.union(tagged)
            }).inner
        });
        response.inner
    }

    pub fn open_project(&mut self, name: &str) {
        self.go(Tab::Projects, Some(name.to_owned()));
    }

    pub fn show_terminal(&mut self, id: &str) {
        self.reveal_terminal(id);
    }

    fn reveal_terminal(&mut self, id: &str) {
        self.go(Tab::Work, None);
        self.focused = Some(id.to_owned());
        self.reveal = Some(format!("t-{id}"));
        for terminal in self.atelier.terminals() {
            if terminal.id == id {
                terminal.acknowledge();
            }
        }
    }

    fn setting(&mut self, key: &str, value: &str) {
        if let Err(problem) = self.atelier.change_setting(key, value) {
            self.notice = problem.to_string();
        }
        self.read_state();
    }

    fn projects_tab(&mut self, ui: &mut egui::Ui) {
        let current = self.current_project();
        // Read meanwhile, never while the window waits: asking Rojo can take a second.
        if !current.is_empty() && self.project_read.elapsed().as_secs() >= 3 && !self.project_reading.swap(true, Ordering::SeqCst) {
            self.project_read = Instant::now();
            let (atelier, slot, reading, ctx, name) = (self.atelier.clone(), self.project_view.clone(), self.project_reading.clone(), ui.ctx().clone(), current.clone());
            std::thread::spawn(move || {
                if let Ok(view) = atelier.project_view(&name) {
                    *slot.lock().unwrap() = view;
                }
                reading.store(false, Ordering::SeqCst);
                ctx.request_repaint();
            });
        }
        // Another project's, until this one's is read.
        let view = Some(self.project_view.lock().unwrap().clone()).filter(|v| v["name"] == current.as_str()).unwrap_or(Value::Null);
        let test = self.state["project_list"].as_array().into_iter().flatten()
            .find(|p| p["name"] == current.as_str()).and_then(|p| p["test"].as_str()).unwrap_or("").to_owned();
        let ctx = ui.ctx().clone();
        if !current.is_empty() {
            card(ui, |ui| {
                title(ui, &format!("En détail : {current}"), "");
                ui.add(egui::Label::new(RichText::new(view["path"].as_str().unwrap_or("")).small().weak()).truncate());
                let changes = view["changes"].as_i64().unwrap_or(0);
                let branch = match view["branch"].as_str() { Some("") => "pas sous git", Some(branch) => branch, None => "…" };
                ui.label(if changes > 0 { format!("Branche : {branch} · {changes} modif.") } else { format!("Branche : {branch}") });
                let tests = &view["tests"];
                ui.horizontal(|ui| {
                    let state = tests["state"].as_str().unwrap_or("");
                    dot(ui, match state { "running" => RUN, "passed" => OK, "failed" => BAD, _ => OFF });
                    let text = if test.is_empty() {
                        "pas de commande de test".to_owned()
                    } else if state.is_empty() {
                        "pas encore lancés".to_owned()
                    } else if state == "running" {
                        "en cours…".to_owned()
                    } else {
                        format!("{} · {} s", tests["summary"].as_str().unwrap_or(""), tests["seconds"])
                    };
                    let finished = state == "passed" || state == "failed";
                    if ui.add(egui::Label::new(format!("Tests : {text}")).truncate().sense(Sense::click())).clicked() && finished {
                        self.dialog = Dialog::Text { title: "Tests".to_owned(), text: self.atelier.projects.output_of(&current) };
                    }
                });
                if !test.is_empty() && push_if(ui, tests["state"] != "running", "Tester", Look::Plain).clicked() {
                    if let Err(problem) = self.atelier.run_project_tests(&current) {
                        self.notice = problem.to_string();
                    }
                    self.project_read = Instant::now() - std::time::Duration::from_secs(60);
                }
                let mut trusted = self.atelier.config()["projects"][current.as_str()]["trust_missions"] == true;
                let hint = "Chaque super agent travaille dans sa propre copie du projet, sur sa branche. Sans cette case, Antigravity demande s'il peut faire confiance à cette copie. Ses règles ne changent pas : push, merge et les autres commandes passent toujours par le chef.";
                if tick(ui, &mut trusted, "Super agents : faire confiance à leur copie").on_hover_text(hint).changed()
                    && let Err(problem) = self.atelier.set_project_trust(&current, trusted) {
                    self.notice = problem.to_string();
                }
                let mut confined = self.atelier.config()["projects"][current.as_str()]["confined_code"] == true;
                let hint = "Les super agents lancent eux-mêmes du Python et des scripts Blender, sans demander, avec des droits réduits : ils lisent comme toi, mais n'écrivent que dans art/3d (leur copie et ce projet), et s'arrêtent au bout de 5 minutes. Ils peuvent quand même lire tes fichiers et aller sur Internet.";
                if tick(ui, &mut confined, "Super agents : Python et Blender, enfermés dans art/3d").on_hover_text(hint).changed()
                    && let Err(problem) = self.atelier.set_confined_code(&current, confined) {
                    self.notice = problem.to_string();
                }
                let count = self.atelier.always_allowed(&current).len();
                if push(ui, format!("Commandes toujours autorisées ({count})")).on_hover_text("Ce que les super agents de ce projet lancent sans rien demander").clicked() {
                    self.dialog = Dialog::Allowed { project: current.clone(), rule: String::new(), request: None };
                }
                if view["roblox"] == true {
                    let rojo = &view["rojo"];
                    let (running, ours) = (rojo["running"] == true, rojo["ours"] == true);
                    ui.horizontal(|ui| {
                        dot(ui, if running { OK } else { OFF });
                        ui.label(format!("Rojo : {}", if !running { "arrêté" } else if ours { "en marche" } else { "lancé ailleurs" }));
                        if (!running || ours) && push(ui, if running { "Arrêter" } else { "Lancer" }).clicked() {
                            if running {
                                self.atelier.projects.stop_rojo(&current);
                            } else {
                                self.link_studio(&current);
                            }
                            self.project_read = Instant::now() - std::time::Duration::from_secs(60);
                        }
                    });
                    ui.horizontal(|ui| {
                        let open = view["studio"] == true;
                        dot(ui, if open { OK } else { OFF });
                        ui.label(if open { "Studio : ouvert" } else { "Studio : fermé" });
                    });
                }
            });
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(3));
    }

    /// Model and effort of Antigravity's sessions, as `agy models` lists them.
    fn agy_pickers(&mut self, ui: &mut egui::Ui, settings: &Value, place: &str) {
        let models = self.state["agy_models"].as_array().cloned().unwrap_or_default();
        let current = settings["agy_model"].as_str().unwrap_or("").to_owned();
        let name_of = |model: &Value| model["name"].as_str().unwrap_or("").to_owned();
        let found = models.iter().find(|m| m["id"] == current.as_str());
        let name = found.map(name_of).unwrap_or_else(|| current.clone());
        let effort = found.and_then(|m| m["effort"].as_str()).unwrap_or("").to_owned();
        let mut names = vec![(String::new(), "par défaut".to_owned())];
        for model in &models {
            if !names.iter().any(|n| n.0 == name_of(model)) {
                names.push((name_of(model), name_of(model)));
            }
        }
        labelled(ui, "Modèle", |ui| {
            if let Some(chosen) = pick(ui, &format!("{place}-agy-model"), &name, &names) {
                let same = |m: &&Value| name_of(m) == chosen;
                let id = models.iter().filter(same).find(|m| m["effort"] == effort.as_str())
                    .or_else(|| models.iter().filter(same).find(|m| m["effort"] == "medium"))
                    .or_else(|| models.iter().find(same))
                    .and_then(|m| m["id"].as_str()).unwrap_or("").to_owned();
                self.setting("agy_model", &id);
            }
        });
        let efforts: Vec<(String, String)> = models.iter().filter(|m| name_of(m) == name).filter_map(|m| {
            let label = match m["effort"].as_str()? { "low" => "faible", "medium" => "moyen", "high" => "élevé", other => other };
            Some((m["id"].as_str()?.to_owned(), label.to_owned()))
        }).collect();
        if efforts.len() > 1 {
            labelled(ui, "Effort", |ui| {
                if let Some(id) = pick(ui, &format!("{place}-agy-effort"), &current, &efforts) {
                    self.setting("agy_model", &id);
                }
            });
        }
    }

    /// Reads the links of the project in the background, at most every `every` seconds.
    fn read_links(&mut self, ctx: &egui::Context, every: f32, github_now: bool) {
        if self.links_read_at.is_some_and(|at| at.elapsed().as_secs_f32() < every) || self.links_reading.swap(true, Ordering::SeqCst) {
            return;
        }
        self.links_read_at = Some(Instant::now());
        let (atelier, links, reading, ctx, project) = (self.atelier.clone(), self.links.clone(), self.links_reading.clone(), ctx.clone(), self.current_project());
        std::thread::spawn(move || {
            let read = atelier.connections(&project, github_now);
            *links.lock().unwrap() = read;
            reading.store(false, Ordering::SeqCst);
            ctx.request_repaint();
        });
    }

    /// Starts Rojo if it is not running, and shows the card of the link being made.
    fn link_studio(&mut self, project: &str) {
        if !self.atelier.projects.rojo_running(project)
            && let Err(problem) = self.atelier.start_rojo(project) {
            self.notice = problem.to_string();
            return;
        }
        self.linking = Some(Linking { project: project.to_owned(), started: Instant::now() });
        self.links_read_at = None;
        self.project_read = Instant::now() - std::time::Duration::from_secs(60);
    }

    fn links_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // While the tab is open, a sign-in finished in a panel shows by itself.
        if self.logins_read_at.is_none_or(|at| at.elapsed().as_secs() >= 15) {
            self.logins_read_at = Some(Instant::now());
            let atelier = self.atelier.clone();
            std::thread::spawn(move || atelier.refresh_logins());
        }
        self.read_links(&ctx, 3.0, false);
        let links = self.links.lock().unwrap().clone();
        let current = self.current_project();
        let read = links["project"] == current.as_str();
        card(ui, |ui| {
            title(ui, "Connexions", "Ce que l'Ai-telier relie : Roblox Studio pour le jeu, GitHub pour envoyer le travail, et tes comptes d'IA. Un point vert : c'est branché.");
        });

        let studio = &links["studio"];
        let (status, colour) = if !read {
            ("Vérification…".to_owned(), OFF)
        } else if links["roblox"] != true {
            ("Le projet en cours n'est pas un jeu Roblox.".to_owned(), OFF)
        } else if studio["ready"] == true {
            ("Relié : Rojo et Studio sont en marche.".to_owned(), OK)
        } else if studio["rojo"] == true {
            ("Rojo est en marche, Studio est fermé.".to_owned(), WAIT)
        } else {
            ("Pas relié.".to_owned(), OFF)
        };
        card(ui, |ui| {
            link_line(ui, icon::GAME, "Roblox Studio", &status, colour);
            if read && links["roblox"] == true && studio["ready"] != true && wide_with(ui, icon::LINK, "Relier à Studio", Look::Main) {
                self.link_studio(&current);
            }
        });

        let blender = &links["blender"];
        let said = blender["said"].as_str().unwrap_or("").to_owned();
        let (status, colour) = if !blender.is_object() {
            ("Vérification…".to_owned(), OFF)
        } else if blender["hidden"] == true {
            ("Ouvert dans l'Ai-telier, sans fenêtre : Claude peut s'en servir.".to_owned(), OK)
        } else if blender["ready"] == true {
            ("Relié : Claude peut s'en servir.".to_owned(), OK)
        } else if blender["installed"] != true {
            ("Blender n'est pas installé.".to_owned(), OFF)
        } else if blender["busy"] == true {
            ("Ouverture…".to_owned(), WAIT)
        } else if !said.is_empty() {
            (said, BAD)
        } else {
            ("Blender est fermé.".to_owned(), OFF)
        };
        card(ui, |ui| {
            link_line(ui, icon::CUBE, "Blender", &status, colour);
            if blender["installed"] == true && blender["pane"] != true && blender["ready"] != true && wide_with(ui, icon::CUBE, "Voir Blender ici", Look::Main) {
                self.show_blender();
            }
            if blender["installed"] == true && blender["ready"] != true && wide_with(ui, icon::PLAY, "Ouvrir Blender", Look::Plain) {
                self.open_blender();
            }
        });

        let github = &links["github"];
        let (status, colour) = match github["state"].as_str() {
            _ if !read || current.is_empty() => (if current.is_empty() { "Pas de projet en cours.".to_owned() } else { "Vérification…".to_owned() }, OFF),
            Some("ok") => (github["said"].as_str().unwrap_or("").to_owned(), OK),
            Some("unreachable") => (github["said"].as_str().unwrap_or("").to_owned(), BAD),
            Some(_) => (github["said"].as_str().unwrap_or("").to_owned(), OFF),
            None => ("Vérification…".to_owned(), OFF),
        };
        card(ui, |ui| {
            link_line(ui, icon::CLOUD, "GitHub", &status, colour);
            if read && !current.is_empty() {
                let checking = self.links_reading.load(Ordering::SeqCst);
                if ui.add_enabled_ui(!checking, |ui| wide_with(ui, icon::SYNC, if checking { "Vérification…" } else { "Vérifier" }, Look::Plain)).inner {
                    self.links_read_at = None;
                    self.read_links(&ctx, 0.0, true);
                }
            }
        });

        for account in links["accounts"].as_array().cloned().unwrap_or_default() {
            let name = account["name"].as_str().unwrap_or("").to_owned();
            let (status, colour) = match account["connected"].as_bool() {
                None => ("Vérification…".to_owned(), OFF),
                Some(false) => ("Pas connecté.".to_owned(), BAD),
                Some(true) => match account["email"].as_str().filter(|e| !e.is_empty()) {
                    Some(email) => (format!("Connecté : {email}"), OK),
                    None => ("Connecté.".to_owned(), OK),
                },
            };
            let glyph = if account["provider"] == "antigravity" { icon::FLAG } else { icon::CHAT };
            card(ui, |ui| {
                link_line(ui, glyph, &name, &status, colour);
                if account["connected"] == false && wide_with(ui, icon::SIGN_IN, &format!("Se connecter à {name}"), Look::Main) {
                    self.sign_in(account["id"].as_str().unwrap_or(""));
                }
            });
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(3));
    }

    /// The big card of a game being linked to Studio: the Ai-telier and Studio joined,
    /// a check between them once what can be seen is there, and the steps below.
    fn linking_card(&mut self, ctx: &egui::Context) {
        let Some(linking) = &self.linking else { return };
        if !matches!(self.dialog, Dialog::None) {
            return;
        }
        let project = linking.project.clone();
        let waited = linking.started.elapsed().as_secs_f32();
        if self.current_project() == project {
            self.read_links(ctx, 1.0, false);
        }
        let links = self.links.lock().unwrap().clone();
        let read = links["project"] == project.as_str();
        let studio = &links["studio"];
        let ready = read && studio["ready"] == true;
        let mut steps = if read { studio["steps"].as_array().cloned().unwrap_or_default() } else { crate::connections::studio_steps(false, false) };
        if let Some(rojo) = steps.iter_mut().find(|s| s["label"] == "Rojo démarré" && s["state"] == "waiting")
            && waited > 20.0 {
            rojo["hint"] = serde_json::json!(format!("Rojo ne répond pas. Son journal : {}", self.atelier.paths.data.join("rojo.log").display()));
            rojo["bad"] = serde_json::json!(true);
        }
        let mut close = false;
        let mut back = false;
        let modal = egui::Modal::new(egui::Id::new("linking")).frame(link_frame()).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.add_space(6.0);
            bond(ui, icon::GAME, "Roblox Studio", ready);
            bond_heading(ui, &if ready { format!("{project} est ouvert dans Studio") } else { format!("Connexion de {project} à Studio…") }, ready);
            ui.add_space(10.0);
            steps_box(ui, "Mise en route du projet", &steps, ready);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if foot_link(ui, "← Retour aux projets") {
                    back = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ready {
                        if icon_button(ui, Some(icon::CHECK), "C'est fait", Look::Main, None).clicked() {
                            close = true;
                        }
                    } else if foot_link(ui, "Continuer sans attendre") {
                        close = true;
                    }
                });
            });
        });
        if back {
            self.tab = Tab::Projects;
        }
        if close || back || modal.should_close() {
            self.linking = None;
            self.links_read_at = None;
        }
    }

    /// Puts the add-on into Blender if needed and opens it, with the card that follows it.
    /// Opens the Blender panel, with Blender started without a window for it.
    fn show_blender(&mut self) {
        match self.atelier.show_blender() {
            Ok(_) => {
                self.links_read_at = None;
                self.go(Tab::Work, None);
            }
            Err(problem) => self.notice = problem.to_string(),
        }
    }

    /// The Blender panel: the scene, from the side the player turned it to.
    fn blender_panel(&mut self, ui: &mut egui::Ui) {
        self.blender_view.run(&self.atelier, ui.ctx());
        let (status, problem, eye, fresh) = {
            let mut s = self.blender_view.shared.lock().unwrap();
            (s.status.clone(), s.problem.clone(), s.eye, s.picture.take())
        };
        if let Some((serial, image)) = fresh {
            match &mut self.blender_view.texture {
                Some((at, texture)) => {
                    texture.set(image, egui::TextureOptions::LINEAR);
                    *at = serial;
                }
                None => self.blender_view.texture = Some((serial, ui.ctx().load_texture("blender-view", image, egui::TextureOptions::LINEAR))),
            }
        }
        let ready = status == "ready";
        let (said, colour) = match status.as_str() {
            "ready" if !problem.is_empty() => ("Blender ne montre pas la scène", BAD),
            "ready" => ("Claude y construit ce que tu lui demandes", OK),
            "window" => ("Ouvert dans sa propre fenêtre", OK),
            "opening" => ("Ouverture de sa fenêtre…", WAIT),
            "missing" => ("Blender n'est pas installé", OFF),
            "closed" => ("Blender est fermé", OFF),
            _ => ("Démarrage de Blender…", WAIT),
        };
        ui.horizontal(|ui| {
            dot(ui, colour);
            // The buttons first, from the right: the words take the room left, cut if need be.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tiny(ui, "Fermer").clicked() {
                    self.blender_view.texture = None;
                    self.in_background(ui.ctx(), |atelier| {
                        atelier.hide_blender();
                        Ok(())
                    });
                }
                if ready {
                    if tiny(ui, "Ouvrir dans Blender").on_hover_text("La scène passe dans la fenêtre de Blender, pour y travailler toi-même.").clicked() {
                        self.open_blender();
                    }
                    if tiny(ui, "Nouvelle scène").clicked() {
                        self.dialog = Dialog::Confirm {
                            text: "Repartir d'une scène neuve ? Tout ce qui est dans la scène de Blender sera effacé.".to_owned(),
                            yes: Box::new(|atelier| atelier.new_blender_scene().map_err(|p| p.to_string())),
                        };
                    }
                    if eye != crate::blender::Eye::default() && tiny(ui, "Recentrer").clicked() {
                        self.blender_view.shared.lock().unwrap().eye = crate::blender::Eye::default();
                    }
                }
                if matches!(status.as_str(), "closed" | "window") && tiny(ui, "Voir ici").clicked() {
                    self.show_blender();
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(said).small().color(theme::WEAK())).truncate()).on_hover_text(said);
                });
            });
        });
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        ui.painter().rect_filled(rect, 4.0, theme::DEEP());
        ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0, theme::EDGE()), egui::StrokeKind::Inside);
        // The picture as big as the panel, in its own pixels: taken again when it changes size.
        let scale = ui.ctx().pixels_per_point();
        let pixels = |points: f32| ((points * scale / 16.0).floor().max(0.0) as u32 * 16).clamp(64, 1600);
        let size = [pixels(rect.width() - 8.0), pixels(rect.height() - 8.0)];
        let mut serial = 0;
        if let Some((at, texture)) = &self.blender_view.texture
            && ready {
            serial = *at;
            let shown = texture.size_vec2() / scale;
            let fit = (rect.width() / shown.x).min(rect.height() / shown.y);
            let place = egui::Rect::from_center_size(rect.center(), shown * fit);
            ui.painter().image(texture.id(), place, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        let middle = match status.as_str() {
            "ready" if !problem.is_empty() => problem.clone(),
            "ready" if serial == 0 => "Dessin de la scène…".to_owned(),
            "ready" => String::new(),
            "window" => "Blender est ouvert dans sa fenêtre : c'est là que tu vois la scène. Ferme-le, puis « Voir ici » pour la retrouver dans l'Ai-telier.".to_owned(),
            "opening" => "La scène s'ouvre dans la fenêtre de Blender…".to_owned(),
            "missing" => "Blender n'est pas installé sur ce PC.".to_owned(),
            "closed" => "Blender est fermé. « Voir ici » le rouvre, avec la scène telle qu'elle était.".to_owned(),
            _ => "Blender démarre, sans fenêtre…".to_owned(),
        };
        if !middle.is_empty() {
            let text = ui.painter().layout(middle.clone(), egui::FontId::proportional(13.0), theme::WEAK(), (rect.width() - 40.0).max(80.0));
            ui.painter().galley(rect.center() - text.size() / 2.0, text, theme::WEAK());
        }
        if ready && serial > 0 {
            ui.painter().text(rect.left_bottom() + vec2(10.0, -8.0), egui::Align2::LEFT_BOTTOM, "Glisse pour tourner autour · molette pour zoomer",
                              egui::FontId::proportional(11.5), theme::WEAK());
        }
        let label = if ready && serial > 0 { format!("Vue de Blender, image {serial}") } else { middle };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, &label));
        let mut s = self.blender_view.shared.lock().unwrap();
        s.size = size;
        if ready {
            // A hand over the scene, closed on it while it turns, as in 3D programs.
            if response.dragged() || response.is_pointer_button_down_on() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if response.hovered() && serial > 0 {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            if response.dragged() {
                let moved = response.drag_delta();
                s.eye = s.eye.turned(moved.x, moved.y);
            }
            let wheel = if response.hovered() { ui.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
            if wheel != 0.0 {
                s.eye = s.eye.zoomed(wheel);
            }
        }
    }

    fn open_blender(&mut self) {
        match self.atelier.open_blender() {
            Ok(()) => {
                self.blending = Some(Instant::now());
                self.links_read_at = None;
            }
            Err(problem) => self.notice = problem.to_string(),
        }
    }

    /// The big card of Blender being opened: the add-on put in, Blender open, the
    /// add-on answering. All three are seen by the Ai-telier.
    fn blender_card(&mut self, ctx: &egui::Context) {
        let Some(since) = self.blending else { return };
        if !matches!(self.dialog, Dialog::None) {
            return;
        }
        self.read_links(ctx, 1.0, false);
        let links = self.links.lock().unwrap().clone();
        let blender = &links["blender"];
        let ready = blender["ready"] == true;
        let mut said = blender["said"].as_str().unwrap_or("").to_owned();
        if said.is_empty() && blender["window_closed"] == true {
            said = "La fenêtre de Blender a été fermée avant d'être reliée.".to_owned();
        }
        let failed = !said.is_empty() && blender["busy"] != true;
        let mut steps = blender["steps"].as_array().cloned().unwrap_or_else(|| crate::blender::steps(true, false, false));
        let stuck = !ready && blender["busy"] != true && since.elapsed().as_secs() > 60;
        if let Some(step) = steps.iter_mut().find(|s| s["state"] != "done") {
            if failed {
                step["hint"] = serde_json::json!(said);
                step["bad"] = serde_json::json!(true);
            } else if stuck && step["label"] == "Blender ouvert et relié" {
                step["hint"] = serde_json::json!("Blender ne répond pas : dans Blender, touche N, onglet « MCP for Blender », puis démarre le serveur.");
                step["bad"] = serde_json::json!(true);
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        let (mut close, mut again) = (false, false);
        let modal = egui::Modal::new(egui::Id::new("blending")).frame(link_frame()).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.add_space(6.0);
            bond(ui, icon::CUBE, "Blender", ready);
            bond_heading(ui, if ready { "Blender est relié" } else { "Ouverture de Blender…" }, ready);
            if ready {
                ui.vertical_centered(|ui| ui.label(RichText::new("Claude peut voir la scène, modéliser et exporter.").color(theme::WEAK())));
            }
            ui.add_space(10.0);
            steps_box(ui, "Mise en route de Blender", &steps, ready);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ready {
                        if icon_button(ui, Some(icon::CHECK), "C'est fait", Look::Main, None).clicked() {
                            close = true;
                        }
                    } else {
                        if failed && icon_button(ui, Some(icon::SYNC), "Réessayer", Look::Main, None).clicked() {
                            again = true;
                        }
                        ui.add_space(10.0);
                        if foot_link(ui, "Continuer sans attendre") {
                            close = true;
                        }
                    }
                });
            });
        });
        if again {
            self.open_blender();
        } else if close || modal.should_close() {
            self.blending = None;
            self.links_read_at = None;
        }
    }

    /// Opens an account's sign-in in its panel, and the card that follows it.
    fn sign_in(&mut self, ident: &str) {
        let Some(account) = self.atelier.accounts().into_iter().find(|a| a.id == ident) else { return };
        match self.atelier.open_login(ident) {
            Ok(terminal) => {
                let back = self.signing.as_ref().map_or((self.tab, self.project_open.clone()), |s| s.back.clone());
                self.reveal_terminal(&terminal.id);
                self.signing = Some(Signing { id: account.id, name: account.name, provider: account.provider, terminal: terminal.id.clone(),
                                              hidden: false, read_at: Instant::now(), ended: None, back });
            }
            Err(problem) => self.notice = problem.to_string(),
        }
    }

    /// The big card of an account signing in: the Ai-telier and the account joined,
    /// the steps below, read again every two seconds.
    fn signing_card(&mut self, ctx: &egui::Context) {
        let Some(signing) = self.signing.clone() else { return };
        if !matches!(self.dialog, Dialog::None) {
            return;
        }
        let alive = self.atelier.terminals().iter().any(|t| t.id == signing.terminal && t.alive());
        let just_ended = !alive && signing.ended.is_none();
        if just_ended {
            self.signing.as_mut().unwrap().ended = Some(Instant::now());
        }
        if just_ended || signing.read_at.elapsed().as_secs_f32() >= 2.0 {
            self.signing.as_mut().unwrap().read_at = Instant::now();
            let atelier = self.atelier.clone();
            std::thread::spawn(move || atelier.refresh_logins());
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        let login = self.atelier.logins().into_iter().find(|(a, _)| a.id == signing.id).map(|(_, l)| l).unwrap_or(Value::Null);
        let ready = login["connected"] == true;
        let open = alive || self.signing.as_ref().unwrap().ended.is_some_and(|at| at.elapsed().as_secs_f32() < 4.0);
        let steps = crate::connections::sign_in_steps(&signing.provider, open, ready);
        let name = signing.name.clone();
        if signing.hidden && !ready {
            // Out of the way of the panel, until the account is in.
            let mut back = false;
            egui::Area::new(egui::Id::new("signing-bubble")).anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -18.0)).show(ctx, |ui| {
                egui::Frame::new().fill(theme::CARD()).stroke(egui::Stroke::new(1.0, theme::EDGE())).corner_radius(16).inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Connexion à {name} en attente")).color(theme::TEXT()));
                        ui.add_space(8.0);
                        back = foot_link(ui, "Revenir à la carte");
                    });
                });
            });
            if back {
                self.signing.as_mut().unwrap().hidden = false;
            }
            return;
        }
        let glyph = if signing.provider == "antigravity" { icon::FLAG } else { icon::CHAT };
        let (mut close, mut hide, mut again) = (false, false, false);
        let modal = egui::Modal::new(egui::Id::new("signing")).frame(link_frame()).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.add_space(6.0);
            bond(ui, glyph, &name, ready);
            bond_heading(ui, &if ready { format!("{name} est connecté") } else { format!("Connexion à {name}…") }, ready);
            if let Some(email) = login["email"].as_str().filter(|e| ready && !e.is_empty()) {
                ui.vertical_centered(|ui| ui.label(RichText::new(format!("Compte : {email}")).color(theme::WEAK())));
            }
            ui.add_space(10.0);
            steps_box(ui, "Connexion du compte", &steps, ready);
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new("Ton mot de passe reste sur la page du service : l'Ai-telier ne le voit jamais.").small().color(theme::WEAK())).wrap());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if !ready && open && foot_link(ui, "Voir la fenêtre de connexion") {
                    hide = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ready {
                        if icon_button(ui, Some(icon::CHECK), "C'est fait", Look::Main, None).clicked() {
                            close = true;
                        }
                    } else if !open {
                        if icon_button(ui, Some(icon::SYNC), "Réessayer", Look::Main, None).clicked() {
                            again = true;
                        }
                        ui.add_space(10.0);
                        if foot_link(ui, "Fermer") {
                            close = true;
                        }
                    } else if foot_link(ui, "Continuer sans attendre") {
                        close = true;
                    }
                });
            });
        });
        if hide {
            self.signing.as_mut().unwrap().hidden = true;
            self.reveal_terminal(&signing.terminal);
        } else if again {
            self.sign_in(&signing.id);
        } else if close || modal.should_close() {
            self.signing = None;
            self.links_read_at = None;
            (self.tab, self.project_open) = signing.back;
        }
    }

    /// The app's own update: what is new on GitHub, then build it, then restart.
    pub(crate) fn update_card(&mut self, ui: &mut egui::Ui) {
        let source = self.atelier.app_source();
        let state = self.atelier.app_update_state();
        title(ui, "Mise à jour de l'Ai-telier", "");
        if source.is_none() {
            ui.weak("Cet Ai-telier n'a pas été compilé sur ce PC : il ne peut pas se mettre à jour lui-même.");
            return;
        }
        let said = state["said"].as_str().unwrap_or("");
        let mut letters = said.chars();
        let said = &letters.next().map(|first| first.to_uppercase().chain(letters).collect::<String>()).unwrap_or_default();
        match state["step"].as_str().unwrap_or("") {
            "checking" => { ui.weak("Recherche des nouveautés sur GitHub…"); }
            "installing" => {
                ui.horizontal(|ui| {
                    busy(ui);
                    ui.label("Téléchargement et compilation… (une à quelques minutes)");
                });
                ui.weak("Tu peux continuer à utiliser l'Ai-telier pendant ce temps.");
            }
            "news" => {
                let commits = state["commits"].as_array().cloned().unwrap_or_default();
                ui.label(RichText::new(format!("{} nouveauté{} sur GitHub :", commits.len(), if commits.len() > 1 { "s" } else { "" })).color(OK));
                for commit in commits.iter().take(8) {
                    ui.add(egui::Label::new(RichText::new(format!("• {}", commit.as_str().unwrap_or(""))).small()).wrap());
                }
                if commits.len() > 8 {
                    ui.weak(format!("… et {} autres", commits.len() - 8));
                }
                ui.add_space(4.0);
                if wide_with(ui, icon::SYNC, "Mettre à jour l'Ai-telier", Look::Main) {
                    self.atelier.install_app_update();
                }
            }
            "ready" => {
                ui.label(RichText::new("Nouvelle version prête.").color(OK));
                if wide_with(ui, icon::POWER, "Redémarrer l'Ai-telier", Look::Main) {
                    self.dialog = Dialog::Confirm {
                        text: "Redémarrer l'Ai-telier sur la nouvelle version ? Les sessions ouvertes seront fermées ; leur travail est gardé.".to_owned(),
                        yes: Box::new(|atelier| atelier.restart_app().map_err(|p| p.to_string())),
                    };
                }
            }
            step => {
                if step == "failed" {
                    ui.add(egui::Label::new(RichText::new(said).color(egui::Color32::from_rgb(230, 120, 100)).small()).wrap());
                } else if !said.is_empty() {
                    ui.label(RichText::new(said).color(OK));
                }
                if state["retry"] == true {
                    if wide_with(ui, icon::SYNC, "Réessayer la compilation", Look::Main) {
                        self.atelier.install_app_update();
                    }
                } else if wide_with(ui, icon::SYNC, "Chercher une mise à jour", Look::Plain) {
                    self.atelier.check_app_update();
                }
            }
        }
    }

    fn model_tab(&mut self, ui: &mut egui::Ui) {
        let model = self.state["model"].clone();
        let kind = model["kind"].as_str().unwrap_or("off").to_owned();
        card(ui, |ui| {
            title(ui, "Modèle local", "");
            let name = model["model"].as_str().unwrap_or("");
            ui.label(RichText::new(if name.is_empty() { "aucun modèle choisi".to_owned() } else { short_model(name) }).font(theme::bold(14.0)));
            let config = self.atelier.config();
            let file = config["llama"]["model"].as_str().unwrap_or("").to_owned();
            if !file.is_empty() && std::path::Path::new(&file).is_file() {
                ui.add(egui::Label::new(RichText::new(&file).small().weak()).truncate()).on_hover_text(&file);
            } else if !name.is_empty() {
                ui.add(egui::Label::new(RichText::new("dans Ollama").small().weak()));
            }
            ui.weak(model["note"].as_str().unwrap_or(""));
            let running = kind == "llama.cpp" || kind == "ollama";
            let free = !running && kind != "starting";
            let width = ui.available_width();
            let change = ui.add_enabled_ui(free, |ui| icon_button(ui, Some(icon::FOLDER), "Changer de modèle", Look::Plain, Some(width))).inner;
            if change.on_disabled_hover_text("Arrête d'abord le modèle pour en changer").clicked() {
                self.dialog = Dialog::LocalModel {
                    file,
                    server: config["llama"]["server"].as_str().unwrap_or("").to_owned(),
                    ollama: config["ollama"]["model"].as_str().unwrap_or("").to_owned(),
                };
            }
            let label = if running { "Arrêter le modèle" } else if kind == "starting" { "Démarrage…" } else { "Lancer le modèle" };
            let (glyph, look) = if running { (icon::STOP, Look::Danger) } else { (icon::PLAY, Look::Main) };
            let width = ui.available_width();
            if ui.add_enabled_ui(kind != "starting", |ui| icon_button(ui, Some(glyph), label, look, Some(width))).inner.clicked() {
                if running {
                    if let Err(problem) = self.atelier.stop_model() {
                        self.notice = problem.to_string();
                    }
                } else {
                    self.atelier.start_model();
                }
                self.read_state();
            }
            ui.label(format!("Vitesse : {} tok/s", self.state["speed"]));
            let gpu = self.state["gpu"].clone();
            if !gpu.is_null() {
                let (used, total, load) = (gpu["used"].as_f64().unwrap_or(0.0), gpu["total"].as_f64().unwrap_or(1.0), gpu["load"].as_f64().unwrap_or(0.0));
                ui.label(format!("Mémoire carte : {:.1} / {:.0} Go", used / 1024.0, total / 1024.0));
                bar(ui, (used / total) as f32, RUN);
                ui.label(format!("Charge carte : {load} %"));
                bar(ui, (load / 100.0) as f32, RUN);
            }
        });
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        hub(ui, |ui| self.footer_block(ui));
    }

    fn consumption_open(&self, ctx: &egui::Context) -> bool {
        // A probe can show it unfolded.
        let unfolded = self.probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("consumption");
        ctx.data(|d| d.get_temp::<bool>(egui::Id::new("consumption"))).unwrap_or(unfolded)
    }

    fn footer_block(&mut self, ui: &mut egui::Ui) {
        if self.finish() != Finish::Usual {
            self.rings(ui);
            self.dock(ui);
            return;
        }
        let most = self.state["usage"]["limits"].as_array().into_iter().flatten().filter_map(|l| l["percent"].as_f64()).fold(None, |most: Option<f64>, p| Some(most.map_or(p, |m| m.max(p))));
        let id = egui::Id::new("consumption");
        let mut open = self.consumption_open(ui.ctx());
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, open, "Consommation"));
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(rect, 6.0, theme::IDLE());
        }
        painter.text(egui::pos2(rect.left() + 4.0, rect.center().y), egui::Align2::LEFT_CENTER, "Consommation", theme::bold(12.5), theme::WEAK());
        let arrow = egui::pos2(rect.right() - 12.0, rect.center().y);
        match theme::icon_font(10.0) {
            Some(font) => painter.text(arrow, egui::Align2::CENTER_CENTER, if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_UP }, font, theme::WEAK()),
            None => painter.text(arrow, egui::Align2::CENTER_CENTER, if open { "▾" } else { "▴" }, egui::FontId::proportional(12.0), theme::WEAK()),
        };
        // Folded, the plan's highest figure says enough.
        if let Some(most) = most.filter(|_| !open) {
            let colour = if most >= 90.0 { BAD } else if most >= 70.0 { WAIT } else { OK };
            let said = painter.text(egui::pos2(rect.right() - 28.0, rect.center().y), egui::Align2::RIGHT_CENTER, format!("Claude {most:.0} %"), egui::FontId::proportional(12.0), theme::TEXT());
            painter.circle_filled(egui::pos2(said.left() - 9.0, rect.center().y), 3.0, colour);
        }
        // Read again, on its line once there is something to read.
        let known = !self.state["usage"].is_null() || self.state["agy_usage"].as_array().is_some_and(|all| !all.is_empty());
        if open && known {
            let place = egui::Rect::from_center_size(egui::pos2(rect.right() - 36.0, rect.center().y), vec2(24.0, 24.0));
            if pages::row_tool(ui, ("consumption", icon::SYNC), place, "⟳", "Actualiser", theme::TEXT()).on_hover_text("Relire les chiffres").clicked() {
                self.atelier.refresh_usage();
            }
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            open = !open;
            ui.data_mut(|d| d.insert_temp(id, open));
        }
        slide(ui, id, open, |ui| self.meters(ui));
        block_rule(ui);
        ui.horizontal(|ui| {
            let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
            if icon_button(ui, Some(icon::TERMINAL), "Terminal", Look::Plain, Some(half)).clicked() {
                match self.atelier.open_shell() {
                    Ok(terminal) => self.reveal_terminal(&terminal.id),
                    Err(problem) => self.notice = problem.to_string(),
                }
            }
            if icon_button(ui, Some(icon::POWER), "Arrêter", Look::Danger, Some(half)).on_hover_text("Ferme l'Ai-telier et tout ce qui tourne dedans").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }

    /// Each plan's use, as rings: a click unfolds the figures under them.
    fn rings(&mut self, ui: &mut egui::Ui) {
        let id = egui::Id::new("consumption");
        let mut open = self.consumption_open(ui.ctx());
        let today = crate::system::local_day();
        let highest = |list: &Value, key: &str| list.as_array().into_iter().flatten().filter(|l| l[key].is_number())
            .max_by(|a, b| a[key].as_f64().unwrap_or(0.0).total_cmp(&b[key].as_f64().unwrap_or(0.0))).cloned();
        let mut plans = Vec::new();
        // The limit the nearest to its end tells for its plan.
        if let Some(limit) = highest(&self.state["usage"]["limits"], "percent") {
            let percent = limit["percent"].as_f64().unwrap_or(0.0);
            let again = if limit["name"] == "Session" { session_reset(limit["resets"].as_str().unwrap_or(""), today) } else { None };
            let name = limit["name"].as_str().unwrap_or("").to_lowercase();
            plans.push(("Claude", percent, if percent == 0.0 { "tout est libre".to_owned() } else { shortly(again, &name) }));
        }
        if let Some(limit) = highest(&self.state["agy_usage"], "used") {
            let percent = limit["used"].as_f64().unwrap_or(0.0);
            let resets = limit["resets"].as_str().unwrap_or("");
            let (again, window) = if limit["window"] == "5 h" { (utc_reset(resets, today), "5 h") } else { (None, "semaine") };
            plans.push(("Antigravity", percent, if percent == 0.0 { "tout est libre".to_owned() } else { shortly(again, window) }));
        }
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), if plans.is_empty() { 28.0 } else { 54.0 }), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, open, "Consommation"));
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
        if lit > 0.0 {
            ui.painter().rect_filled(rect, 14.0, theme::IDLE().gamma_multiply(lit));
        }
        if plans.is_empty() {
            ui.painter().text(rect.left_center() + vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, "Consommation", theme::bold(12.5), theme::WEAK());
        }
        let half = rect.width() / plans.len().max(1) as f32;
        for (at, (name, percent, words)) in plans.iter().enumerate() {
            let place = egui::Rect::from_min_size(rect.min + vec2(at as f32 * half, 0.0), vec2(half, rect.height()));
            use_ring(ui, place, name, *percent, words);
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if open { "Replier le détail" } else { "Voir le détail de la consommation" }).clicked() {
            open = !open;
            ui.data_mut(|d| d.insert_temp(id, open));
        }
        let known = !plans.is_empty();
        slide(ui, id, open, |ui| {
            if known {
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
                ui.painter().text(line.left_center() + vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, "En détail", theme::bold(12.0), theme::WEAK());
                let place = egui::Rect::from_center_size(egui::pos2(line.right() - 14.0, line.center().y), vec2(24.0, 22.0));
                if pages::row_tool(ui, ("consumption", icon::SYNC), place, "⟳", "Actualiser", theme::TEXT()).on_hover_text("Relire les chiffres").clicked() {
                    self.atelier.refresh_usage();
                }
            }
            self.meters(ui);
        });
    }

    /// What is set once, the terminal and the way out: icons in a row, their names under the pointer.
    fn dock(&mut self, ui: &mut egui::Ui) {
        const PLACES: [(Option<Tab>, char, &str, &str); 5] = [
            (Some(Tab::Links), icon::LINK, "Connexions", ""),
            (Some(Tab::Model), icon::ROBOT, "Modèle local", ""),
            (None, icon::TERMINAL, "Terminal", ""),
            (Some(Tab::Settings), icon::SETTINGS, "Paramètres", ""),
            (None, icon::POWER, "Arrêter", " : ferme l'Ai-telier et tout ce qui tourne dedans"),
        ];
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
        ui.painter().rect(bar, theme::round(11.0), theme::STRONG().gamma_multiply(0.05), egui::Stroke::new(1.0, theme::STRONG().gamma_multiply(0.09)), egui::StrokeKind::Inside);
        let inside = bar.shrink(4.0);
        let wide = inside.width() / PLACES.len() as f32;
        for (at, (tab, glyph, name, more)) in PLACES.into_iter().enumerate() {
            let place = egui::Rect::from_min_size(inside.min + vec2(at as f32 * wide, 0.0), vec2(wide, inside.height())).shrink2(vec2(2.0, 0.0));
            let response = ui.interact(place, ui.id().with(("dock", name)), Sense::click());
            let chosen = tab == Some(self.tab);
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, chosen, name));
            let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.14));
            let on = ui.ctx().animate_bool_with_time(response.id.with("on"), chosen, theme::lasts(0.18));
            let (light, ink) = if name == "Arrêter" { (BAD, BAD) } else { (theme::ACCENT(), theme::mix(theme::TEXT(), theme::STRONG(), lit.max(on))) };
            let raised = place.translate(vec2(0.0, -2.0 * lit));
            let strength = (0.24 * on).max(0.20 * lit);
            if strength > 0.0 {
                ui.painter().rect_filled(raised, theme::round(8.0), light.gamma_multiply(strength));
            }
            match theme::icon_font(16.0) {
                Some(font) => { ui.painter().text(raised.center(), egui::Align2::CENTER_CENTER, glyph, font, ink); }
                None => { ui.painter().text(raised.center(), egui::Align2::CENTER_CENTER, &name[..1], egui::FontId::proportional(15.0), ink); }
            }
            // The local model's state on its icon: nothing while it is off.
            if tab == Some(Tab::Model) && let Some(state) = self.model_light() {
                ui.painter().circle_filled(raised.center() + vec2(11.0, -9.0), 3.5, state);
            }
            if !response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{name}{more}")).clicked() {
                continue;
            }
            match (tab, name) {
                (Some(tab), _) => self.go(tab, None),
                (None, "Terminal") => match self.atelier.open_shell() {
                    Ok(terminal) => self.reveal_terminal(&terminal.id),
                    Err(problem) => self.notice = problem.to_string(),
                },
                _ => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }
    }

    /// The colour of the local model's state; none while it is off.
    fn model_light(&self) -> Option<Color32> {
        match self.state["model"]["kind"].as_str().unwrap_or("off") { "off" => None, "none" => Some(BAD), "starting" => Some(WAIT), _ => Some(OK) }
    }

    /// What is used, by whom: a card for each plan, then one for this PC.
    fn meters(&mut self, ui: &mut egui::Ui) {
        let today = crate::system::local_day();
        if let Some(limits) = self.state["usage"]["limits"].as_array().cloned() {
            let plan = self.state["account"]["plan"].as_str().unwrap_or("").to_owned();
            meter_card(ui, |ui| {
                meter_title(ui, "claude", "Claude", &plan);
                for limit in &limits {
                    let resets = limit["resets"].as_str().unwrap_or("");
                    let hover = if resets.is_empty() { String::new() } else { format!("Repart {resets}") };
                    // The five-hour limit says when it starts again, read with the figures.
                    let again = if limit["name"] == "Session" { session_reset(resets, today) } else { None };
                    meter(ui, limit["name"].as_str().unwrap_or(""), limit["percent"].as_f64().unwrap_or(0.0), None, again, &hover);
                }
            });
        }
        let usage = self.state["agy_usage"].as_array().cloned().unwrap_or_default();
        // Claude and GPT through Antigravity: nothing to say until they are used.
        let shown: Vec<&Value> = usage.iter().filter(|l| l["group"] != "Claude/GPT" || l["used"].as_f64().unwrap_or(0.0) > 0.0).collect();
        if !shown.is_empty() {
            // The short window first, in each group.
            let mut groups: Vec<&str> = Vec::new();
            for limit in &shown {
                let group = limit["group"].as_str().unwrap_or("");
                if !groups.contains(&group) {
                    groups.push(group);
                }
            }
            meter_card(ui, |ui| {
                // Google counts the Gemini chat apart: its page shows other figures.
                meter_title(ui, "antigravity", "Antigravity", "(pas le chat Gemini)");
                for group in groups {
                    for wanted in [true, false] {
                        for limit in shown.iter().filter(|l| l["group"] == group && (l["window"] == "5 h") == wanted) {
                            let name = format!("{group} {}", limit["window"].as_str().unwrap_or(""));
                            // Both say when they start again.
                            let resets = limit["resets"].as_str().unwrap_or("");
                            let again = if wanted { utc_reset(resets, today) } else { utc_week_reset(resets, today) };
                            meter(ui, &name, limit["used"].as_f64().unwrap_or(0.0), None, again, "Ce que les sessions et super agents d'Antigravity ont utilisé ; le chat Gemini a son propre quota");
                        }
                    }
                }
            });
        }
        // This PC: its processor and its graphics card, side by side.
        let gpu = self.state["gpu"].clone();
        let mut here = Vec::new();
        if let Some(load) = self.state["processor"].as_f64() {
            here.push(("Processeur", load, String::new()));
        }
        if !gpu.is_null() {
            let (used, total) = (gpu["used"].as_f64().unwrap_or(0.0), gpu["total"].as_f64().unwrap_or(1.0));
            here.push(("Carte", (100.0 * used / total).round(), format!("Mémoire de la carte graphique : {:.1} / {:.0} Go", used / 1024.0, total / 1024.0)));
        }
        if !here.is_empty() {
            meter_card(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui.columns(here.len(), |columns| {
                    for (ui, (name, percent, hover)) in columns.iter_mut().zip(&here) {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        meter(ui, name, *percent, Some(RUN), None, hover);
                    }
                });
            });
        }
    }

    fn panels(&mut self, ui: &mut egui::Ui) {
        let terminals = self.atelier.terminals();
        let agents = self.atelier.agents();
        let blender = self.atelier.blender_pane();
        self.sync_panes(&terminals, &agents, blender);
        let count = terminals.len() + agents.len() + blender as usize;
        if count == 0 {
            self.welcome(ui);
            return;
        }
        if self.finish() != Finish::Usual {
            // The way to look at the sessions, over them, at the right.
            let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            self.layout_switch(ui, strip.with_max_x(strip.right() - 6.0).shrink2(vec2(0.0, 2.0)), 13.5);
        }
        // A session asked for is shown where it can be worked in.
        self.team &= self.reveal.is_none();
        if self.team {
            // No session has the keyboard here: what is typed or pasted goes to none unseen.
            self.focused = None;
            self.show_team(ui, &roulette::Open { terminals: &terminals, agents: &agents, blender });
            return;
        }
        self.forward = None;
        if self.shows_roulette() {
            self.show_roulette(ui, &roulette::Open { terminals: &terminals, agents: &agents, blender });
            return;
        }
        if let Some(wanted) = self.reveal.take() {
            let wanted = if let Some(id) = wanted.strip_prefix("t-") { Pane::Terminal(id.to_owned()) } else { Pane::Agent(wanted[2..].to_owned()) };
            self.tree.make_active(|_, tile| matches!(tile, egui_tiles::Tile::Pane(pane) if *pane == wanted));
        }
        // Out of self for the time it draws: the panes need the rest of the window.
        let mut tree = std::mem::replace(&mut self.tree, egui_tiles::Tree::empty("panes"));
        tree.ui(&mut Panes { app: self, terminals, agents }, ui);
        self.tree = tree;
    }

    /// The discussions to take up again, the last used first: tasks and free sessions, not those filed away.
    fn lately(&self) -> Vec<(bool, Value)> {
        let kept = |key: &str| self.state[key].as_array().cloned().unwrap_or_default().into_iter().filter(|x| x["finished"].is_null() && x["running"] != true);
        let mut found: Vec<(bool, Value)> = kept("tasks").map(|t| (true, t)).chain(kept("free_sessions").map(|s| (false, s))).collect();
        found.sort_by(|a, b| b.1["used"].as_f64().unwrap_or(0.0).total_cmp(&a.1["used"].as_f64().unwrap_or(0.0)));
        found.truncate(LATELY);
        found
    }

    /// The folder a discussion works on, in words: the project's, or the Ai-telier's own for a free session.
    fn works_in(&self, task: bool, entry: &Value) -> (String, String) {
        if !task {
            return ("Tous les projets".to_owned(), "Session libre : elle peut travailler sur chacun de tes projets".to_owned());
        }
        let project = entry["project"].as_str().unwrap_or("");
        let path = self.state["project_list"].as_array().and_then(|list| list.iter().find(|p| p["name"] == project)?["path"].as_str()).unwrap_or("").replace('/', "\\");
        let words = if path.is_empty() { project.to_owned() } else { format!("{project}  ·  {path}") };
        (words, format!("Sa copie du projet : {}\nSa branche : {}", entry["folder"].as_str().unwrap_or("").replace('/', "\\"), entry["branch"].as_str().unwrap_or("")))
    }

    /// The home page, also shown in place of the sessions with nothing open: the logo, the ways
    /// to start, what is open and the last discussions to take up again.
    fn welcome(&mut self, ui: &mut egui::Ui) {
        let (open, lately) = (self.opened(), self.lately());
        if !open.is_empty() || !lately.is_empty() {
            return self.home(ui, open, lately);
        }
        let room = ui.max_rect();
        let (size, gap) = (vec2(250.0, 118.0), 14.0);
        let columns = if room.width() >= 2.0 * size.x + gap { 2.0 } else { 1.0 };
        let rows = (STARTS.len() as f32 / columns).ceil();
        let below = 62.0 + rows * size.y + (rows - 1.0) * gap;
        let logo = if room.height() >= below + 150.0 { 132.0 } else { 0.0 };
        let top = (room.center().y - (below + logo) / 2.0).max(room.top() + 4.0);
        let middle = room.center().x;
        if logo > 0.0 {
            self.floating_logo(ui, egui::pos2(middle, top + 50.0));
        }
        let top = top + logo;
        ui.painter().text(egui::pos2(middle, top), egui::Align2::CENTER_TOP, "Par quoi commencer ?", theme::bold(22.0), theme::TEXT());
        ui.put(egui::Rect::from_center_size(egui::pos2(middle, top + 42.0), vec2(340.0_f32.min(room.width()), 20.0)),
               egui::Label::new(RichText::new("Rien d'ouvert pour l'instant.").color(theme::WEAK())));
        let corner = egui::pos2(middle - (columns * size.x + (columns - 1.0) * gap) / 2.0, top + 62.0);
        let mut chosen = None;
        for (at, (glyph, name, words)) in STARTS.iter().enumerate() {
            let (column, line) = ((at as f32) % columns, (at as f32 / columns).floor());
            let rect = egui::Rect::from_min_size(corner + vec2(column * (size.x + gap), line * (size.y + gap)), size);
            let response = ui.interact(rect, egui::Id::new(("welcome", at)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Commencer : {name}")));
            let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
            let painter = ui.painter();
            let rect = rect.translate(vec2(0.0, -3.0 * lit));
            if lit > 0.0 {
                theme::neon_box(painter, rect, theme::round(12.0), lit, lit, 0.0);
                if !glass::worn() {
                    painter.rect_filled(rect.shrink(1.5), theme::round(12.0) - 1.5, theme::CARD().gamma_multiply(1.0 - 0.25 * lit));
                }
            } else {
                glass::slab(painter, rect, theme::round(12.0), theme::CARD(), egui::Stroke::new(1.0, theme::EDGE()));
            }
            let inside = rect.shrink(16.0);
            if let Some(font) = theme::icon_font(22.0) {
                painter.text(inside.left_top(), egui::Align2::LEFT_TOP, glyph, font, theme::ACCENT());
            }
            painter.text(inside.left_top() + vec2(0.0, 34.0), egui::Align2::LEFT_TOP, name, theme::bold(15.0), theme::TEXT());
            let text = painter.layout(words.to_string(), egui::FontId::proportional(12.5), theme::WEAK(), inside.width());
            painter.galley(inside.left_top() + vec2(0.0, 56.0), text, theme::WEAK());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                chosen = Some(at);
            }
        }
        if let Some(at) = chosen {
            self.start(ui.ctx(), at);
        }
    }

    /// The logo turning slowly and floating a little. Its straight edges show every
    /// step: it is drawn far more often than the lights.
    fn floating_logo(&self, ui: &egui::Ui, middle: egui::Pos2) {
        let time = self.drift(ui.ctx());
        if self.moving() {
            Clock::of(ui.ctx()).again(ui.ctx(), LOGO_FRAME);
        }
        let wave = |every: f64| (time / every * std::f64::consts::TAU).sin() as f32;
        let turn = (time / LOGO_TURN * std::f64::consts::TAU) as f32 % std::f32::consts::TAU + 0.1 * wave(7.0);
        let ink = if theme::is_light() { Color32::from_rgb(38, 36, 34) } else { Color32::from_rgb(244, 243, 241) };
        opening::logo(ui.painter(), middle + vec2(0.0, 4.0 * wave(7.0)), 92.0, turn, ink);
    }

    /// One of the ways to start.
    fn start(&mut self, ctx: &egui::Context, which: usize) {
        match which {
            0 => self.dialog = Dialog::NewTask { project: self.current_project(), account: self.chosen_account(), task: String::new(), images: Vec::new() },
            1 => match self.atelier.open_free_session(&self.chosen_account()) {
                Ok(terminal) => self.reveal_terminal(&terminal.id),
                Err(problem) => self.notice = problem.to_string(),
            },
            2 => self.new_mission(ctx),
            _ => self.dialog = Dialog::NewAgent { project: self.current_project(), title: String::new(), task: String::new() },
        }
    }

    /// The sessions and local agents open now, for the home page.
    fn opened(&self) -> Vec<Opened> {
        let (terminals, agents) = (self.atelier.terminals(), self.atelier.agents());
        let views = self.state["terminals"].as_array();
        let sessions = terminals.iter().filter(|t| t.spec.kind != "login").map(|t| {
            let view = views.and_then(|all| all.iter().find(|v| v["id"] == t.id.as_str())).unwrap_or(&Value::Null);
            let project = t.spec.task.as_deref().and_then(|id| self.state["tasks"].as_array()?.iter().find(|x| x["id"] == id)?["project"].as_str());
            let says = if view["asking"] == true || view["waiting"] == true { "t'attend" } else if view["alive"] == false { "finie" } else { "ouverte" };
            let place = match (project, t.spec.kind.as_str()) { (Some(project), _) => project, (None, "shell") => "Terminal", _ => "Tous les projets" };
            Opened { pane: Pane::Terminal(t.id.clone()), name: self.pane_name(&Pane::Terminal(t.id.clone()), &terminals, &agents), words: format!("{place} · {says}"), colour: session_colour(view) }
        });
        let local = agents.iter().map(|a| {
            let pane = Pane::Agent(a.setup.ident.clone());
            Opened { name: self.pane_name(&pane, &terminals, &agents), pane, words: format!("{} · agent local, {}", a.setup.project, status_label(&a.status()).to_lowercase()), colour: status_colour(&a.status()) }
        });
        sessions.chain(local).collect()
    }

    fn home(&mut self, ui: &mut egui::Ui, open: Vec<Opened>, lately: Vec<(bool, Value)>) {
        let room = ui.max_rect();
        let wide = (room.width() - 24.0).min(760.0);
        let gap = 10.0;
        let columns = if wide >= 740.0 { 4 } else { 2 };
        let starts = STARTS.len().div_ceil(columns) as f32 * (34.0 + gap);
        let row = 58.0;
        let below = 66.0 + starts + 8.0 + (open.len() + lately.len()) as f32 * (row + 8.0);
        // The logo only where there is room for it.
        let logo = if room.height() >= below + 150.0 { 132.0 } else { 0.0 };
        egui::ScrollArea::vertical().id_salt("home").auto_shrink([false, false]).show(ui, |ui| {
            let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), (below + logo + 12.0).max(room.height() - 4.0)), Sense::hover());
            let middle = area.center().x;
            let mut y = area.top() + ((area.height() - below - logo) / 2.0).max(6.0);
            if logo > 0.0 {
                self.floating_logo(ui, egui::pos2(middle, y + 50.0));
                y += logo;
            }
            ui.painter().text(egui::pos2(middle, y), egui::Align2::CENTER_TOP, "On reprend où ?", theme::bold(24.0), theme::TEXT());
            let words = match open.len() {
                0 => "Tes dernières discussions, dans leur dossier de travail.".to_owned(),
                1 => "1 session ouverte, elle continue pendant que tu es ici.".to_owned(),
                n => format!("{n} sessions ouvertes, elles continuent pendant que tu es ici."),
            };
            ui.put(egui::Rect::from_center_size(egui::pos2(middle, y + 44.0), vec2(wide, 20.0)), egui::Label::new(RichText::new(words).color(theme::WEAK())));
            y += 66.0;
            let left = middle - wide / 2.0;
            let width = (wide - gap * (columns as f32 - 1.0)) / columns as f32;
            for (at, (glyph, name, hint)) in STARTS.iter().enumerate() {
                let place = egui::Rect::from_min_size(egui::pos2(left + (at % columns) as f32 * (width + gap), y + (at / columns) as f32 * (34.0 + gap)), vec2(width, 34.0));
                let look = if at == 0 { Look::Main } else { Look::Plain };
                let button = ui.scope_builder(egui::UiBuilder::new().id_salt(("start", at)).max_rect(place), |ui| sized_button(ui, Some(*glyph), name, look, Some(width), 34.0)).inner;
                button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Commencer : {name}")));
                if button.on_hover_text(*hint).clicked() {
                    self.start(ui.ctx(), at);
                }
            }
            y += starts + 8.0;
            let place = |at: usize| egui::Rect::from_min_size(egui::pos2(left, y + at as f32 * (row + 8.0)), vec2(wide, row));
            for (at, session) in open.iter().enumerate() {
                let line = HomeRow { label: format!("Y aller : {}", session.name), name: &session.name, words: &session.words, does: "Y aller", when: String::new() };
                let response = home_row(ui, place(at), ("open", at), &line, |painter, at| { painter.circle_filled(at, 4.5, session.colour); });
                if response.clicked() {
                    match &session.pane {
                        Pane::Terminal(id) => self.reveal_terminal(id),
                        Pane::Agent(id) => {
                            self.go(Tab::Work, None);
                            self.reveal = Some(format!("a-{id}"));
                        }
                        Pane::Blender => {}
                    }
                }
            }
            for (at, (task, entry)) in lately.iter().enumerate() {
                let name = entry[if *task { "title" } else { "name" }].as_str().unwrap_or("");
                let (folder, more) = self.works_in(*task, entry);
                let when = pages::day_of(entry["used"].as_f64().unwrap_or(0.0));
                let line = HomeRow { label: format!("Reprendre : {name}, dans {folder}"), name, words: &folder, does: "Reprendre", when };
                let mark = if *task { Mark::of(entry) } else { Mark::Dot };
                let response = home_row(ui, place(open.len() + at), ("lately", at), &line, |painter, at| { painter.extend(mark.shapes(at, 5.0, if *task { theme::ACCENT() } else { OFF })); });
                if response.on_hover_text(more).clicked() {
                    if *task { self.open_task(entry) } else { self.resume_free(entry["id"].as_str().unwrap_or("")) }
                }
            }
        });
    }

    /// The account the next sessions use.
    fn chosen_account(&self) -> String {
        self.state["settings"]["account"].as_str().unwrap_or("claude").to_owned()
    }

    /// Takes away the tiles of what closed, and finds a place for what opened,
    /// leaving the layout the player made as it is.
    fn sync_panes(&mut self, terminals: &[Arc<Terminal>], agents: &[Arc<Agent>], blender: bool) {
        let open: Vec<Pane> = terminals.iter().map(|t| Pane::Terminal(t.id.clone()))
            .chain(agents.iter().map(|a| Pane::Agent(a.setup.ident.clone())))
            .chain(blender.then_some(Pane::Blender)).collect();
        let gone: Vec<egui_tiles::TileId> = self.tree.tiles.iter().filter_map(|(id, tile)| match tile {
            egui_tiles::Tile::Pane(pane) if !open.contains(pane) => Some(*id),
            _ => None,
        }).collect();
        for tile in gone {
            self.tree.remove_recursively(tile);
        }
        for pane in open {
            if self.tree.tiles.find_pane(&pane).is_some() {
                continue;
            }
            let tile = self.tree.tiles.insert_pane(pane);
            let tab = self.tree.tiles.insert_tab_tile(vec![tile]);
            let root = self.tree.root.filter(|root| self.tree.tiles.get(*root).is_some());
            let Some(root) = root else {
                self.tree.root = Some(self.tree.tiles.insert_grid_tile(vec![tab]));
                continue;
            };
            match self.tree.tiles.get_mut(root) {
                Some(egui_tiles::Tile::Container(container)) if container.kind() != egui_tiles::ContainerKind::Tabs => container.add_child(tab),
                _ => self.tree.root = Some(self.tree.tiles.insert_grid_tile(vec![root, tab])),
            }
        }
    }

    /// What a session is called, in its tab or on its card.
    fn pane_name(&self, pane: &Pane, terminals: &[Arc<Terminal>], agents: &[Arc<Agent>]) -> String {
        match pane {
            Pane::Terminal(id) => terminals.iter().find(|t| t.id == *id).map(|t| {
                let task = t.spec.task.as_deref().and_then(|task| self.state["tasks"].as_array()?.iter().find(|x| x["id"] == task)?["title"].as_str());
                // A kept free session, under the name it has now.
                let named = || self.state["free_sessions"].as_array()?.iter().find(|x| x["terminal"] == t.id.as_str())?["name"].as_str();
                task.or_else(named).map(str::to_owned).unwrap_or_else(|| t.spec.title.clone())
            }),
            Pane::Agent(id) => agents.iter().find(|a| a.setup.ident == *id)
                .map(|a| if a.setup.title.is_empty() { "Agent local".to_owned() } else { a.setup.title.clone() }),
            Pane::Blender => Some("Blender".to_owned()),
        }.unwrap_or_default()
    }

    /// Where each session on show sits, as the tests see it: as a roulette, only the middle one and the one beside it.
    pub fn pane_places(&self) -> Vec<(Pane, egui::Rect)> {
        if self.shows_roulette() {
            return self.middle_card().into_iter().chain(self.aside_card()).collect();
        }
        self.tree.active_tiles().into_iter().filter_map(|tile| {
            Some((self.tree.tiles.get_pane(&tile)?.clone(), self.tree.tiles.rect(tile)?))
        }).collect()
    }

    /// What a session's edge shows, and how many of its messages are still coming in, as the tests see them.
    pub fn liveliness(&self, id: &str) -> (String, usize) {
        let life = self.lives.get(id).map(|life| format!("{life:?}")).unwrap_or_default();
        (life, self.chats.get(id).map_or(0, |chat| chat.arriving()))
    }

    fn terminal_panel(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        if !self.has_band(terminal) {
            self.session_head(ui, terminal);
            self.session_body(ui, terminal);
            return;
        }
        // In glass the conversation goes on under the head, as tall as it was last time.
        let whole = ui.available_rect_before_wrap();
        let id = egui::Id::new(("band", &terminal.id));
        let tall = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(34.0);
        self.roulette.band = tall;
        self.chat_view(ui, terminal, whole);
        self.roulette.band = 0.0;
        let place = whole.expand(3.0).with_max_y(whole.top() + tall);
        ui.interact(place, id.with("over"), Sense::click_and_drag());
        glass::band(ui.painter(), place, 8.0);
        let used = ui.scope_builder(egui::UiBuilder::new().id_salt(id).max_rect(whole), |ui| {
            self.session_head(ui, terminal);
            ui.min_rect().height() + 4.0
        }).inner;
        if (used - tall).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_repaint();
        }
    }

    /// A session's state, model and buttons, over its terminal or its discussion.
    fn session_head(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        let view = terminal.view();
        let colour = session_colour(&view);
        let steps = self.steps_of(&view);
        let task_id = terminal.spec.task.clone();
        let task = task_id.as_ref().and_then(|id| self.state["tasks"].as_array().and_then(|tasks| tasks.iter().find(|t| t["id"] == id.as_str())).cloned());
        // The + and the microphone at the right of the top bar, as tools of the tab.
        // Shown as a chat, they sit beside its line to write in instead.
        let with_tools = view["alive"] == true && matches!(terminal.spec.kind.as_str(), "claude" | "antigravity" | "shell") && !self.shows_chat(terminal);
        let bar = ui.available_rect_before_wrap();
        let tools_place = egui::Rect::from_min_size(egui::pos2(bar.right() - TOOLS.x, bar.top()), TOOLS);
        let room = if with_tools { bar.with_max_x(tools_place.left() - 8.0) } else { bar };
        ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| ui.horizontal_wrapped(|ui| {
            if with_tools {
                ui.set_min_height(TOOLS.y);
            }
            mark(ui, task.as_ref().map(Mark::of).unwrap_or(Mark::Dot), colour);
            let worked = task.as_ref().map(|t| t["worked"].as_i64().unwrap_or(0)).unwrap_or_else(|| view["worked"].as_i64().unwrap_or(0));
            ui.small(duration(worked));
            let live = view["live_model"].as_str().unwrap_or("");
            if !live.is_empty() {
                ui.small(live);
            }
            if terminal.spec.kind == "claude" && self.bar_to.as_deref() != Some(&terminal.id) {
                for (key, command, options, hint) in [("model", "/model", &CLAUDE_MODELS[1..], "modèle…"), ("effort", "/effort", &CLAUDE_EFFORTS[1..], "effort…")] {
                    // Switching a running session: type Claude Code's own commands into it.
                    let id = format!("{key}-{}", terminal.id);
                    let mut chosen = None;
                    egui::ComboBox::from_id_salt(id).selected_text(hint).width(84.0).show_ui(ui, |ui| {
                        for (value, label) in options {
                            if ui.selectable_label(false, *label).clicked() {
                                chosen = Some(*value);
                            }
                        }
                    });
                    if let Some(value) = chosen {
                        terminal.write(format!("{command} {value}\r").into_bytes());
                        self.focused = Some(terminal.id.clone());
                    }
                }
            }
            if let Some(steps) = steps.as_ref().filter(|_| self.shows_roulette()) {
                self.steps_words(ui, steps);
            }
            if self.finish() == Finish::Usual {
                self.session_actions(ui, terminal, task.as_ref());
                return;
            }
            self.session_menu(ui, terminal);
        }));
        if with_tools {
            self.tools(ui, terminal, tools_place);
        }
        // As a roulette, the line is on the card's head.
        if let Some(steps) = steps.as_ref().filter(|_| !self.shows_roulette()) {
            let working = self.life_of(ui.ctx(), &terminal.id, &view) == roulette::Life::Working;
            self.steps_row(ui, steps, working);
        }
    }

    /// Its tests, and what can be done with it.
    fn session_menu(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        let task = terminal.spec.task.as_ref().and_then(|id| self.state["tasks"].as_array().and_then(|tasks| tasks.iter().find(|t| t["id"] == id.as_str())).cloned());
        let tests = |app: &mut Self, ui: &mut egui::Ui| if let Some(task) = &task { app.tests_state(ui, task); };
        // From the right, the menu stays at the end.
        let turned = ui.layout().prefer_right_to_left();
        if !turned {
            tests(self, ui);
        }
        let menu = ui.menu_button("···", |ui| {
            ui.set_min_width(170.0);
            if turned && terminal.spec.kind == "claude" && self.bar_to.as_deref() != Some(&terminal.id) {
                for (name, command, options) in [("Modèle", "/model", &CLAUDE_MODELS[1..]), ("Effort", "/effort", &CLAUDE_EFFORTS[1..])] {
                    ui.menu_button(name, |ui| for (value, label) in options {
                        if ui.button(*label).clicked() {
                            terminal.write(format!("{command} {value}\r").into_bytes());
                            self.focused = Some(terminal.id.clone());
                            ui.close();
                        }
                    });
                }
            }
            self.session_actions(ui, terminal, task.as_ref());
        });
        menu.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Actions de la session"));
        menu.response.on_hover_text("Terminal, changements, tests, pause…");
        if turned {
            tests(self, ui);
        }
    }

    /// Its terminal or its discussion, in the room left.
    fn session_body(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        let view = terminal.view();
        // The keyboard goes to the program itself: its own input line, with all it
        // offers there (its commands as they are typed, its history, its menus).
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        if self.shows_chat(terminal) {
            self.chat_view(ui, terminal, rect);
            return;
        }
        ui.painter().rect_filled(rect, 4.0, view::BACKGROUND);
        let in_use = self.focused.as_deref() == Some(&terminal.id) && matches!(self.dialog, Dialog::None);
        let edge = if in_use { theme::ACCENT() } else { theme::EDGE() };
        ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        if view::screen(ui, terminal, rect, in_use) {
            self.focused = Some(terminal.id.clone());
            terminal.acknowledge();
        }
        if matches!(terminal.spec.kind.as_str(), "claude" | "antigravity" | "shell") && view["alive"] == true {
            self.voice_bubble(ui, terminal, rect);
        }
        if view["alive"] == false {
            ui.painter().text(rect.right_bottom() - vec2(8.0, 8.0), egui::Align2::RIGHT_BOTTOM, "[terminal fermé]",
                              egui::FontId::proportional(12.0), Color32::GRAY);
        }
    }

    /// What can be done with a session: one after the other in its top bar, or in its menu.
    fn session_actions(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>, task: Option<&Value>) {
        self.chat_switch(ui, terminal);
        if let Some(task) = task {
            let ident = task["id"].as_str().unwrap_or("").to_owned();
            ui.small(task["branch"].as_str().unwrap_or(""));
            if tiny(ui, "Changements").clicked() {
                self.open_changes(ui.ctx(), &ident, Whose::Task, task["title"].as_str().unwrap_or(""));
            }
            let state = task["tests"]["state"].as_str().unwrap_or("");
            if ui.add_enabled_ui(state != "running", |ui| tiny(ui, "Tester")).inner.clicked() {
                if let Err(problem) = self.atelier.run_task_tests(&ident) {
                    self.notice = problem.to_string();
                }
                self.read_state();
            }
            if self.finish() == Finish::Usual {
                self.tests_state(ui, task);
            }
            if tiny(ui, "Pause").clicked() {
                self.atelier.close_terminal(&terminal.id);
                self.read_state();
                return;
            }
            if tiny_as(ui, "Supprimer", Look::Danger).clicked() {
                let target = ident.clone();
                self.dialog = Dialog::Confirm {
                    text: "Supprimer cette tâche, sa copie et sa branche ? Son travail est perdu s'il n'a pas été fusionné.".to_owned(),
                    yes: Box::new(move |atelier| atelier.discard_task(&target).map_err(|p| p.to_string())),
                };
            }
        } else if tiny(ui, "Fermer").clicked() {
            self.atelier.close_terminal(&terminal.id);
            self.read_state();
        }
    }

    /// How a task's tests went; a click shows what they said.
    fn tests_state(&mut self, ui: &mut egui::Ui, task: &Value) {
        let tests = &task["tests"];
        let state = tests["state"].as_str().unwrap_or("");
        if state.is_empty() {
            return;
        }
        let summary = tests["summary"].as_str().unwrap_or("");
        let (text, colour) = match state {
            "running" => ("tests en cours…", RUN),
            "passed" => (if summary.is_empty() { "tests ok" } else { summary }, OK),
            _ => (if summary.is_empty() { "tests en échec" } else { summary }, BAD),
        };
        if ui.add(egui::Label::new(RichText::new(text).small().color(colour)).sense(Sense::click())).clicked() {
            let text = self.atelier.task_tests_output(task["id"].as_str().unwrap_or("")).unwrap_or_default();
            self.dialog = Dialog::Text { title: "Tests de la tâche".to_owned(), text };
        }
    }

    /// The + for images and the microphone, at the right of the session's top bar.
    fn tools(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>, place: egui::Rect) {
        let plus = egui::Rect::from_center_size(egui::pos2(place.left() + 13.0, place.center().y), vec2(TOOLS.y, TOOLS.y));
        let microphone = egui::Rect::from_center_size(egui::pos2(place.right() - 13.0, place.center().y), vec2(TOOLS.y, TOOLS.y));
        ui.scope_builder(egui::UiBuilder::new().max_rect(plus), |ui| self.bar_images_menu(ui, terminal));
        ui.scope_builder(egui::UiBuilder::new().max_rect(microphone), |ui| self.microphone_button(ui, terminal));
    }

    /// While the player speaks, a small bubble at the bottom of the session with their
    /// voice of the last moments, the newest on the right; then, while Whisper writes,
    /// the same bubble waiting. Nothing is written before the end.
    fn voice_bubble(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>, screen: egui::Rect) {
        let Some(stage) = self.atelier.dictation_stage(&terminal.id) else { return };
        let width = crate::voice::LEVEL_BARS as f32 * 4.0 + 26.0;
        let bubble = egui::Rect::from_center_size(egui::pos2(screen.center().x, screen.bottom() - 14.0 - BUBBLE_HEIGHT / 2.0), vec2(width, BUBBLE_HEIGHT));
        let label = if stage == "listening" { "Dictée en cours" } else { "Transcription en cours" };
        let response = ui.interact(bubble, egui::Id::new(("voice", &terminal.id)), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, label));
        let painter = ui.painter_at(screen);
        painter.rect(bubble, BUBBLE_HEIGHT / 2.0, theme::DEEP(), egui::Stroke::new(1.0, theme::ACCENT().gamma_multiply(0.7)), egui::StrokeKind::Inside);
        let middle = bubble.center().y;
        if stage == "listening" {
            for (at, level) in self.atelier.dictation_levels(&terminal.id).iter().enumerate() {
                let x = bubble.left() + 15.0 + at as f32 * 4.0;
                if *level < 0.05 {
                    painter.circle_filled(egui::pos2(x, middle), 1.0, theme::ACCENT().gamma_multiply(0.5));
                } else {
                    let half = 1.5 + level * 9.0;
                    painter.line_segment([egui::pos2(x, middle - half), egui::pos2(x, middle + half)], egui::Stroke::new(2.0, theme::ACCENT()));
                }
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
        } else {
            // Three dots taking turns while Whisper writes.
            let turn = (ui.input(|i| i.time) * 3.0) as usize % 3;
            for dot in 0..3 {
                let colour = if dot == turn { theme::ACCENT() } else { theme::ACCENT().gamma_multiply(0.35) };
                painter.circle_filled(egui::pos2(bubble.center().x + (dot as f32 - 1.0) * 10.0, middle), 3.0, colour);
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    fn bar_images_menu(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        // The same round light under the pointer as the microphone's.
        let place = ui.max_rect();
        if ui.rect_contains_pointer(place) {
            ui.painter().circle_filled(place.center(), 12.0, theme::HOVER());
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        ui.spacing_mut().button_padding = egui::Vec2::ZERO;
        ui.style_mut().visuals.button_frame = false;
        ui.centered_and_justified(|ui| self.bar_plus(ui, terminal));
    }

    fn bar_plus(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        // Drawn by hand, like the microphone: a font's + sits on its line, not in the middle.
        let place = ui.max_rect();
        let plus = RichText::new("+").size(20.0).color(Color32::TRANSPARENT);
        let stroke = egui::Stroke::new(1.6, theme::TEXT());
        ui.painter().line_segment([place.center() - vec2(6.0, 0.0), place.center() + vec2(6.0, 0.0)], stroke);
        ui.painter().line_segment([place.center() - vec2(0.0, 6.0), place.center() + vec2(0.0, 6.0)], stroke);
        let menu = ui.menu_button(plus, |ui| {
            ui.style_mut().visuals.button_frame = true;
            ui.spacing_mut().button_padding = vec2(6.0, 3.0);
            if push(ui, "Coller une image").clicked() {
                match (self.atelier.clipboard)().image {
                    Some(image) => self.attach_image(terminal, &image),
                    None => self.notice = NO_IMAGE.to_owned(),
                }
                self.focused = Some(terminal.id.clone());
                ui.close();
            }
            if push(ui, "Choisir une image…").clicked() {
                if let Some(files) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_files() {
                    for file in files {
                        match std::fs::read(&file) {
                            Ok(raw) => self.attach_image(terminal, &raw),
                            Err(error) => self.notice = error.to_string(),
                        }
                    }
                }
                self.focused = Some(terminal.id.clone());
                ui.close();
            }
        });
        menu.response.on_hover_text("Ajouter une image. Ctrl+V ou glisser-déposer marchent aussi.");
    }

    fn microphone_button(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        let stage = self.atelier.dictation_stage(&terminal.id);
        let (place, response) = ui.allocate_exact_size(vec2(TOOLS.y, TOOLS.y), Sense::click());
        let blocked = if stage.is_none() { self.atelier.dictation_blocked() } else { None };
        let label = match stage {
            Some("listening") => "Terminer la dictée",
            Some(_) => "Transcription…",
            None if blocked.is_some() => "Micro indisponible",
            None => "Micro",
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        let hovered = response.hovered();
        match stage {
            Some("writing") => {
                ui.put(place, egui::Spinner::new().size(16.0));
                ui.ctx().request_repaint();
            }
            Some(_) => {
                // Red while listening, with a square to stop: the voice shows in the bubble.
                ui.painter().circle_filled(place.center(), 12.0, BAD);
                ui.painter().rect_filled(egui::Rect::from_center_size(place.center(), vec2(8.0, 8.0)), 1.5, Color32::WHITE);
            }
            None if blocked.is_some() => {
                let grey = theme::WEAK();
                paint_microphone(ui.painter(), place.center(), grey);
                ui.painter().line_segment([place.center() + vec2(-9.0, -9.0), place.center() + vec2(9.0, 9.0)], egui::Stroke::new(2.0, BAD));
            }
            None => {
                if hovered {
                    ui.painter().circle_filled(place.center(), 12.0, theme::HOVER());
                }
                paint_microphone(ui.painter(), place.center(), theme::TEXT());
            }
        }
        let line = if self.writes_in_chat(terminal) { "dans la barre d'écriture" } else { "sur la ligne de la session" };
        let hint = blocked.clone().unwrap_or_else(|| format!("Clique, parle, puis reclique : le texte arrive {line}, à toi de le relire et de l'envoyer avec Entrée."));
        let clicked = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked();
        if clicked && stage != Some("writing") && blocked.is_none() {
            let into_chat = self.writes_in_chat(terminal);
            let started = if stage.is_none() && into_chat { self.atelier.toggle_dictation_for_window(terminal) } else { self.atelier.toggle_dictation(terminal) };
            match started {
                Ok(()) if stage.is_none() => self.chats.entry(terminal.id.clone()).or_default().dictating = into_chat,
                Ok(()) => {}
                Err(problem) => self.notice = problem.to_string(),
            }
            self.focused = Some(terminal.id.clone());
        }
    }

    /// What Whisper wrote is already on the session's input line: the keyboard goes
    /// there, for the player to read it, change it, and send it.
    fn take_dictated(&mut self) {
        let Some((id, said)) = self.atelier.take_dictated() else { return };
        if id == DIALOG_DICTATION {
            // After what is already written: the player may have typed, then spoken.
            if let Dialog::NewTask { task: text, .. } | Dialog::NewAgent { task: text, .. } | Dialog::NewMission { mission: text, .. } = &mut self.dialog {
                if !text.trim().is_empty() && !text.ends_with(char::is_whitespace) {
                    text.push(' ');
                }
                text.push_str(&said);
            }
            return;
        }
        if self.dictated_into_chat(&id, &said) {
            return;
        }
        if matches!(self.dialog, Dialog::None) {
            self.focused = Some(id);
        }
    }

    /// The microphone under a window's text, and what it is doing. True while it
    /// listens or writes: the window waits for the text before it launches anything.
    fn text_microphone(&mut self, ui: &mut egui::Ui) -> bool {
        let stage = self.atelier.dictation_stage(DIALOG_DICTATION);
        let blocked = if stage.is_none() { self.atelier.dictation_blocked() } else { None };
        ui.horizontal(|ui| {
            let (place, response) = ui.allocate_exact_size(vec2(TOOLS.y, TOOLS.y), Sense::click());
            let label = match stage {
                Some("listening") => "Terminer la dictée",
                Some(_) => "Transcription…",
                None if blocked.is_some() => "Micro indisponible",
                None => "Dicter",
            };
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
            match stage {
                Some("writing") => {
                    ui.put(place, egui::Spinner::new().size(16.0));
                    ui.ctx().request_repaint();
                }
                Some(_) => {
                    ui.painter().circle_filled(place.center(), 12.0, BAD);
                    ui.painter().rect_filled(egui::Rect::from_center_size(place.center(), vec2(8.0, 8.0)), 1.5, Color32::WHITE);
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                }
                None if blocked.is_some() => {
                    paint_microphone(ui.painter(), place.center(), theme::WEAK());
                    ui.painter().line_segment([place.center() + vec2(-9.0, -9.0), place.center() + vec2(9.0, 9.0)], egui::Stroke::new(2.0, BAD));
                }
                None => {
                    if response.hovered() {
                        ui.painter().circle_filled(place.center(), 12.0, theme::HOVER());
                    }
                    paint_microphone(ui.painter(), place.center(), theme::TEXT());
                }
            }
            let hint = blocked.clone().unwrap_or_else(|| "Clique, parle, puis reclique : le texte s'ajoute à la consigne, à toi de le relire.".to_owned());
            let clicked = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked();
            if stage == Some("listening") {
                // The voice of the last moments, as in a session's bubble.
                let levels = self.atelier.dictation_levels(DIALOG_DICTATION);
                let (bars, _) = ui.allocate_exact_size(vec2(levels.len() as f32 * 4.0, 18.0), Sense::hover());
                for (at, level) in levels.iter().enumerate() {
                    let height = 2.0 + 14.0 * level.clamp(0.0, 1.0);
                    let x = bars.left() + at as f32 * 4.0 + 1.5;
                    ui.painter().line_segment([egui::pos2(x, bars.center().y - height / 2.0), egui::pos2(x, bars.center().y + height / 2.0)],
                                              egui::Stroke::new(2.0, theme::ACCENT()));
                }
            }
            let said = match stage {
                Some("listening") => "J'écoute… reclique quand tu as fini.",
                Some(_) => "J'écris ce que tu as dit…",
                None => blocked.as_deref().map_or("Dicter la consigne", |_| "Micro indisponible"),
            };
            ui.label(RichText::new(said).small().color(if stage.is_some() { theme::TEXT() } else { theme::WEAK() }));
            if clicked && stage != Some("writing") && blocked.is_none()
                && let Err(problem) = self.atelier.toggle_text_dictation(DIALOG_DICTATION) {
                self.notice = problem.to_string();
            }
        });
        stage.is_some()
    }

    fn agent_panel(&mut self, ui: &mut egui::Ui, agent: &Arc<Agent>) {
        let view = agent.view();
        let ident = agent.setup.ident.clone();
        let status = view["status"].as_str().unwrap_or("");
        ui.horizontal(|ui| {
            dot(ui, status_colour(status));
            if agent.setup.parent.is_some() {
                ui.small("pour une tâche");
            }
        });
        ui.add(egui::Label::new(RichText::new(crate::system::head(&agent.setup.task, 300)).small().weak()).wrap());
        ui.horizontal_wrapped(|ui| {
            ui.small(format!("{} · {} · {} tok/s · {} min max · aide {} / {}", status_label(status),
                             duration(view["elapsed"].as_i64().unwrap_or(0)), view["speed"], view["limit"], view["helps"], view["max_helps"]));
        });
        ui.horizontal(|ui| {
            if tiny(ui, "Changements").clicked() {
                self.open_changes(ui.ctx(), &ident, Whose::Agent, &agent.setup.title);
            }
            if tiny(ui, "Arrêter").clicked() {
                let working = agent.clone();
                std::thread::spawn(move || working.stop());
            }
            if tiny_as(ui, "Supprimer", Look::Danger).clicked() {
                let target = ident.clone();
                self.dialog = Dialog::Confirm {
                    text: "Supprimer cet agent, sa copie de travail et sa branche ?".to_owned(),
                    yes: Box::new(move |atelier| atelier.discard(&target).map_err(|p| p.to_string())),
                };
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt(("log", &ident)).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
            let events = agent.events();
            for event in &events[events.len().saturating_sub(200)..] {
                let (lead, colour) = match event.kind.as_str() {
                    "tool" => ("→ ", theme::ACCENT()),
                    "result" => ("  ", Color32::GRAY),
                    "help" => ("", WAIT),
                    "status" => ("", theme::STRONG()),
                    _ => ("", Color32::LIGHT_GRAY),
                };
                ui.add(egui::Label::new(RichText::new(format!("{lead}{}", event.text)).small().color(colour)).wrap());
            }
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if matches!(self.dialog, Dialog::None) {
            return;
        }
        let mut dialog = std::mem::replace(&mut self.dialog, Dialog::None);
        let mut keep = true;
        let dropped: Vec<PathBuf> = ctx.input(|input| input.raw.dropped_files.iter().filter_map(|file| file.path.clone()).collect());
        let projects = self.project_options();
        let accounts = self.account_options();
        let searching = matches!(dialog, Dialog::Search { .. });
        let modal = egui::Modal::new(egui::Id::new("dialog")).frame(dialog_frame(ctx));
        // The search sits high, as one expects it.
        let modal = if searching { modal.area(egui::Modal::default_area(egui::Id::new("dialog-area")).anchor(egui::Align2::CENTER_TOP, vec2(0.0, 90.0))) } else { modal };
        let shown = modal.show(ctx, |ui| {
            let wide = matches!(dialog, Dialog::Changes { .. });
            ui.set_width(if wide { (ctx.content_rect().width() - 140.0).clamp(620.0, 1300.0) } else { 620.0 });
            match &mut dialog {
                Dialog::None => {}
                Dialog::NewAgent { project, title, task } => {
                    ui.heading("Nouvel agent local");
                    ui.weak("Une tâche précise et petite marche mieux qu'une grande tâche floue.");
                    if let Some(value) = pick(ui, "agent-project", project, &projects) {
                        *project = value;
                    }
                    ui.add(egui::TextEdit::singleline(title).char_limit(60).hint_text("Titre (facultatif) : ce qu'on verra sur sa colonne").desired_width(f32::INFINITY));
                    ui.add(egui::TextEdit::multiline(task).desired_rows(9).desired_width(f32::INFINITY).hint_text("Ce que l'agent doit faire, les fichiers concernés, comment savoir que c'est réussi…"));
                    let dictating = self.text_microphone(ui);
                    ui.horizontal(|ui| {
                        if push(ui, "Annuler").clicked() {
                            keep = false;
                        }
                        if push_if(ui, !dictating, "Lancer", Look::Main).clicked() {
                            let (task, project, title) = (task.clone(), project.clone(), title.clone());
                            self.in_background(ctx, move |atelier| {
                                atelier.spawn(&task, Some(&project), None, Some(&title)).map(|_| ()).map_err(|p| p.to_string())
                            });
                            keep = false;
                        }
                    });
                }
                Dialog::NewTask { project, account, task, images } => {
                    ui.heading("Nouvelle tâche");
                    ui.weak("Une IA s'en charge dans sa propre copie du projet, sur sa propre branche : lance-en plusieurs, elles avancent en même temps sans se gêner.");
                    ui.horizontal(|ui| {
                        if let Some(value) = pick(ui, "task-project", project, &projects) {
                            *project = value;
                        }
                        if let Some(value) = pick(ui, "task-account", account, &accounts) {
                            *account = value;
                        }
                    });
                    ui.add(egui::TextEdit::multiline(task).desired_rows(9).desired_width(f32::INFINITY).hint_text("Ce qu'il faut faire. L'IA te posera ses questions dans son panneau."));
                    let dictating = self.text_microphone(ui);
                    ui.label("Images (facultatif) : glisse-les dans la fenêtre, ou :");
                    ui.horizontal(|ui| {
                        if push(ui, "Choisir…").clicked()
                            && let Some(files) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_files() {
                            add_images(images, &files, &mut self.notice);
                        }
                        if push(ui, "Coller").clicked() {
                            match (self.atelier.clipboard)().image {
                                Some(png) if images.len() < IMAGE_COUNT => images.push(("image collée".to_owned(), png)),
                                Some(_) => self.notice = format!("{IMAGE_COUNT} images au plus par tâche."),
                                None => self.notice = NO_IMAGE.to_owned(),
                            }
                        }
                    });
                    add_images(images, &dropped, &mut self.notice);
                    let mut gone = None;
                    for (index, (name, _)) in images.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.small(name);
                            if tiny(ui, "×").clicked() {
                                gone = Some(index);
                            }
                        });
                    }
                    if let Some(index) = gone {
                        images.remove(index);
                    }
                    ui.horizontal(|ui| {
                        if push(ui, "Annuler").clicked() {
                            keep = false;
                        }
                        if push_if(ui, !dictating, "Lancer", Look::Main).clicked() {
                            let (task, project, account) = (task.clone(), project.clone(), account.clone());
                            let raw: Vec<Vec<u8>> = images.iter().map(|i| i.1.clone()).collect();
                            self.in_background(ctx, move |atelier| {
                                atelier.start_task(&task, Some(&project), raw, Some(&account)).map(|_| ()).map_err(|p| p.to_string())
                            });
                            keep = false;
                        }
                    });
                }
                Dialog::NewMission { project, from, branches, mission, reading } => {
                    if let Some(read) = reading.as_ref().and_then(|slot| slot.lock().unwrap().take()) {
                        (*from, *branches) = read;
                        *reading = None;
                    }
                    ui.heading("Nouveau super agent");
                    ui.weak("Il s'en charge dans sa propre copie du projet, sur sa propre branche, et te rend un seul compte rendu. Il modifie sa copie et lance les tests seul ; pour le reste, il demande au chef.");
                    if let Some(value) = pick(ui, "mission-project", project, &projects) {
                        *project = value;
                        *reading = Some(self.read_branches(ctx, project));
                    }
                    labelled(ui, "Partir de la branche", |ui| {
                        if reading.is_some() {
                            busy(ui);
                            ui.label(RichText::new("Lecture des branches…").color(theme::WEAK()));
                        } else if let Some(value) = pick(ui, "mission-branch", from, branches) {
                            *from = value;
                        }
                    });
                    ui.weak("Il ne verra que cette branche, et ne pourra pas en changer.");
                    ui.add(egui::TextEdit::multiline(mission).desired_rows(9).desired_width(f32::INFINITY).hint_text("Sa tâche : le but, les fichiers, ce qu'il ne faut pas toucher."));
                    let dictating = self.text_microphone(ui);
                    ui.horizontal(|ui| {
                        if push(ui, "Annuler").clicked() {
                            keep = false;
                        }
                        // Not before its branch is known: it would start from one it was not given.
                        if push_if(ui, reading.is_none() && !dictating, "Lancer", Look::Main).clicked() {
                            let (mission, project, from) = (mission.clone(), project.clone(), from.clone());
                            self.in_background(ctx, move |atelier| {
                                atelier.start_mission(&mission, Some(&project), Some(&from)).map(|_| ()).map_err(|p| p.to_string())
                            });
                            keep = false;
                        }
                    });
                }
                Dialog::AddProject { path, name, named, test, roblox } => {
                    ui.heading("Ajouter un dossier");
                    ui.weak("N'importe quel dossier de travail : un jeu, un site, des scripts…");
                    labelled(ui, "Dossier", |ui| {
                        let edited = ui.add(egui::TextEdit::singleline(path).hint_text(r"C:\Dev\MonProjet").desired_width(440.0)).changed();
                        let mut picked = false;
                        if push(ui, "Choisir…").clicked()
                            && let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            *path = folder.to_string_lossy().into_owned();
                            picked = true;
                        }
                        if (edited || picked) && !*named {
                            *name = folder_name(path);
                        }
                    });
                    labelled(ui, "Nom", |ui| {
                        if ui.add(egui::TextEdit::singleline(name).char_limit(40)).changed() {
                            *named = !name.is_empty();
                        }
                    });
                    labelled(ui, "Commande de test (facultatif)", |ui| {
                        ui.add(egui::TextEdit::singleline(test).hint_text("bash ./tools/test.sh"));
                    });
                    tick(ui, roblox, "Projet Roblox (Rojo et Studio)");
                    let mut next = None;
                    ui.horizontal(|ui| {
                        if push(ui, "Annuler").clicked() {
                            keep = false;
                        }
                        if push_as(ui, "Ajouter", Look::Main).clicked() {
                            match self.atelier.add_project(name, path, test, *roblox, false) {
                                Ok(()) => keep = false,
                                Err(Problem::NeedsGit(_)) => next = Some(Dialog::OfferGit { path: path.clone(), name: name.clone(), test: test.clone(), roblox: *roblox }),
                                Err(problem) => self.notice = problem.to_string(),
                            }
                        }
                    });
                    if let Some(next) = next {
                        dialog = next;
                    }
                }
                Dialog::OfferGit { path, name, test, roblox } => {
                    ui.heading("Préparer ce dossier ?");
                    ui.label("Ce dossier n'est pas encore suivi par git, dont les tâches ont besoin pour travailler chacune sur sa copie.\n\nLe préparer ? (git init, puis un premier commit de ce qu'il contient ; rien n'est supprimé)");
                    ui.horizontal(|ui| {
                        if push(ui, "Non").clicked() {
                            keep = false;
                        }
                        if push_as(ui, "Oui, le préparer", Look::Main).clicked() {
                            if let Err(problem) = self.atelier.add_project(name, path, test, *roblox, true) {
                                self.notice = problem.to_string();
                            }
                            keep = false;
                        }
                    });
                }
                Dialog::LocalModel { file, server, ollama } => {
                    ui.heading("Modèle local");
                    ui.weak("Un fichier .gguf lancé par llama.cpp, sur ta carte graphique. Sans fichier, un modèle déjà téléchargé dans Ollama. Pris au prochain lancement du modèle.");
                    ui.add_space(6.0);
                    let row = |ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str, pick: Option<(&str, &[&str])>| {
                        labelled(ui, label, |ui| {
                            let room = ui.available_width() - if pick.is_some() { 90.0 } else { 0.0 };
                            ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(room));
                            if let Some((kind, extensions)) = pick
                                && push(ui, "Choisir…").clicked()
                                && let Some(chosen) = rfd::FileDialog::new().add_filter(kind, extensions).pick_file() {
                                *value = chosen.to_string_lossy().into_owned();
                            }
                        });
                    };
                    ui.spacing_mut().item_spacing.y = 8.0;
                    row(ui, "Fichier", file, r"C:\Modeles\mon-modele.gguf", Some(("Modèle", &["gguf"])));
                    row(ui, "Serveur", server, r"C:\llama.cpp\llama-server.exe", Some(("llama-server", &["exe"])));
                    row(ui, "Ollama", ollama, "sans fichier : ex. qwen3:14b", None);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if push(ui, "Annuler").clicked() {
                            keep = false;
                        }
                        if push_as(ui, "Enregistrer", Look::Main).clicked() {
                            match self.atelier.set_local_model(file, server, ollama) {
                                Ok(()) => keep = false,
                                Err(problem) => self.notice = problem.to_string(),
                            }
                        }
                    });
                }
                Dialog::AddAccount { name, provider } => {
                    ui.heading("Ajouter un compte");
                    labelled(ui, "Quel compte ?", |ui| {
                        for (value, label) in [("claude", "Claude"), ("antigravity", "Google (Antigravity)")] {
                            if ui.selectable_label(provider == value, label).clicked() {
                                *provider = value.to_owned();
                            }
                        }
                    });
                    if provider == "claude" {
                        ui.label("Ceci crée un compte Claude. Tu t'y connecteras sur le site de Claude, depuis l'onglet Paramètres : l'Ai-telier ne voit jamais ton mot de passe.");
                        labelled(ui, "Nom", |ui| {
                            ui.text_edit_singleline(name);
                        });
                    } else {
                        ui.label("Antigravity ne connaît qu'un seul compte Google à la fois sur une même session Windows : il n'y a rien à créer ici.");
                        ui.label("Pour changer de compte : Paramètres, Se déconnecter, puis Se connecter avec l'autre.");
                        ui.label("Pour deux comptes en même temps : un sur ce PC, l'autre sur ton laptop.");
                    }
                    ui.horizontal(|ui| {
                        if push(ui, "Annuler").clicked() {
                            keep = false;
                        }
                        if provider == "claude" && push_as(ui, "Créer le compte Claude", Look::Main).clicked() {
                            match self.atelier.add_account(name, provider) {
                                Ok(_) => keep = false,
                                Err(problem) => self.notice = problem.to_string(),
                            }
                        }
                    });
                }
                renaming @ (Dialog::RenameSession { .. } | Dialog::RenameTask { .. }) => {
                    let task = matches!(renaming, Dialog::RenameTask { .. });
                    let (Dialog::RenameSession { ident, name } | Dialog::RenameTask { ident, name }) = renaming else { unreachable!() };
                    ui.heading("Renommer la session");
                    let field = ui.add(egui::TextEdit::singleline(name).desired_width(280.0));
                    field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Nom de la session"));
                    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if push(ui, "Annuler").clicked() {
                            keep = false;
                        }
                        if push_as(ui, "Renommer", Look::Main).clicked() || entered {
                            let renamed = if task { self.atelier.rename_task(ident, name) } else { self.atelier.rename_free_session(ident, name) };
                            match renamed {
                                Ok(()) => {
                                    keep = false;
                                    self.read_state();
                                }
                                Err(problem) => self.notice = problem.to_string(),
                            }
                        }
                    });
                }
                Dialog::DeleteTask { ident, title, commits, unsaved, branch } => {
                    ui.heading("Supprimer la session");
                    ui.label(format!("« {title} » s'arrête et quitte la liste, avec sa copie du projet."));
                    if *unsaved > 0 {
                        ui.colored_label(BAD, if *unsaved > 1 { format!("{unsaved} fichiers modifiés sans commit seront perdus.") } else { "1 fichier modifié sans commit sera perdu.".to_owned() });
                    }
                    let held = match *commits { 0 => String::new(), 1 => " (1 commit)".to_owned(), n => format!(" ({n} commits)") };
                    tick(ui, branch, &format!("Supprimer aussi sa branche{held}"));
                    if *branch && *commits > 0 {
                        ui.colored_label(BAD, "Ce qui n'a pas été fusionné sera perdu.");
                    } else if !*branch {
                        ui.weak("Sa branche reste dans le projet, avec ses commits.");
                    }
                    ui.horizontal(|ui| {
                        if push(ui, "Annuler").clicked() {
                            keep = false;
                        }
                        if push_as(ui, "Supprimer", Look::Danger).clicked() {
                            keep = false;
                            let (target, whole) = (ident.clone(), *branch);
                            self.in_background(ctx, Box::new(move |atelier: &Arc<Atelier>| {
                                if whole { atelier.discard_task(&target) } else { atelier.discard_task_but_branch(&target) }.map_err(|p| p.to_string())
                            }));
                        }
                    });
                }
                Dialog::Search { text, chosen } => {
                    if self.search_dialog(ui, text, chosen) {
                        keep = false;
                    }
                }
                Dialog::NewCategory { project, name } => {
                    ui.heading("Nouvelle catégorie");
                    ui.weak(format!("Pour ranger « {project} » et les projets du même genre : Jeux, Sites, Outils, Musique…"));
                    let field = ui.add(egui::TextEdit::singleline(name).char_limit(40).hint_text("Nom de la catégorie").desired_width(f32::INFINITY));
                    if name.is_empty() {
                        field.request_focus();
                    }
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if push(ui, "Annuler").clicked() {
                            keep = false;
                        }
                        if push_if(ui, !name.trim().is_empty(), "Créer", Look::Main).clicked() || (enter && !name.trim().is_empty()) {
                            match self.atelier.set_project_category(project, name) {
                                Ok(_) => keep = false,
                                Err(problem) => self.notice = problem.to_string(),
                            }
                        }
                    });
                }
                Dialog::Skills { list: skills, said } => {
                    use crate::skills::{Place, Tool};
                    ui.heading("Skills");
                    ui.weak("Des savoir-faire que Claude Code et Antigravity chargent d'eux-mêmes quand une tâche en a besoin. Un skill coupé est mis de côté, pas effacé ; il revient à la prochaine session.");
                    ui.add_space(6.0);
                    let mut changed = false;
                    egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                        for tool in [Tool::Claude, Tool::Antigravity] {
                            ui.add_space(6.0);
                            ui.label(RichText::new(if tool == Tool::Claude { "Claude Code" } else { "Antigravity" }).font(theme::bold(16.0)).color(theme::TEXT()));
                            let mine = if tool == Tool::Claude { self.atelier.paths.claude_home.join("skills") } else { self.atelier.paths.gemini_home.join("config").join("skills") };
                            let mut groups: Vec<(String, Place)> = vec![("Les tiens, pour tous les projets".to_owned(), Place::Mine)];
                            for skill in skills.iter().filter(|s| s.tool == tool) {
                                if let Place::Project(name) = &skill.place
                                    && !groups.iter().any(|(_, place)| place == &skill.place) {
                                    groups.push((format!("Du projet {name}"), skill.place.clone()));
                                }
                            }
                            if tool == Tool::Claude {
                                groups.push(("Du compte Claude".to_owned(), Place::Account));
                            }
                            for (heading, place) in groups {
                                let here: Vec<&crate::skills::Skill> = skills.iter().filter(|s| s.tool == tool && s.place == place).collect();
                                ui.add_space(4.0);
                                ui.label(RichText::new(heading).font(theme::bold(13.0)).color(theme::ACCENT()));
                                if here.is_empty() {
                                    let shown = mine.join("<nom>").join("SKILL.md");
                                    ui.label(RichText::new(format!("Aucun pour l'instant. Un skill se range dans {}.", shown.display())).small().color(theme::WEAK()));
                                }
                                if place == Place::Account && !here.is_empty() {
                                    ui.label(RichText::new("Apportés par ton compte : ils se règlent dans l'app Claude.").small().color(theme::WEAK()));
                                }
                                for skill in here {
                                    let folder = skill.folder.to_string_lossy().into_owned();
                                    ui.horizontal(|ui| {
                                        if place == Place::Account {
                                            dot(ui, OK);
                                            ui.label(RichText::new(&skill.name).strong());
                                            return;
                                        }
                                        let mut on = skill.on;
                                        let label = if tool == Tool::Claude { format!("Skill : {}", skill.name) } else { format!("Skill Antigravity : {}", skill.name) };
                                        let toggle = tick(ui, &mut on, &skill.name);
                                        toggle.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, label.clone()));
                                        if toggle.changed() {
                                            match self.atelier.set_skill(&folder, on) {
                                                Ok(()) => changed = true,
                                                Err(problem) => self.notice = problem.to_string(),
                                            }
                                        }
                                        if tool == Tool::Claude {
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if self.atelier.skill_in_antigravity(skill) {
                                                    ui.label(RichText::new("déjà dans Antigravity").small().color(theme::WEAK()));
                                                    return;
                                                }
                                                let copy = tiny(ui, "Copier vers Antigravity")
                                                    .on_hover_text("Le même skill pour Antigravity, adapté comme il le demande : nommé d'après son dossier, avec sa description. L'original ne change pas.");
                                                copy.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Copier vers Antigravity : {}", skill.name)));
                                                if copy.clicked() {
                                                    match self.atelier.copy_skill_to_antigravity(&folder) {
                                                        Ok(to_check) if to_check.is_empty() => {
                                                            *said = format!("« {} » est copié pour Antigravity.", skill.name);
                                                            changed = true;
                                                        }
                                                        Ok(to_check) => {
                                                            let words: Vec<String> = to_check.iter().map(|w| format!("« {w} »")).collect();
                                                            *said = format!("« {} » est copié pour Antigravity. À relire : il parle de {}, propre à Claude.", skill.name, words.join(", "));
                                                            changed = true;
                                                        }
                                                        Err(problem) => self.notice = problem.to_string(),
                                                    }
                                                }
                                            });
                                        }
                                    });
                                    if !skill.description.is_empty() {
                                        ui.add(egui::Label::new(RichText::new(elide_plain(&skill.description, 160).0).small().color(theme::WEAK())).wrap());
                                    }
                                }
                            }
                        }
                    });
                    if changed {
                        *skills = self.atelier.skills();
                    }
                    if !said.is_empty() {
                        ui.add(egui::Label::new(RichText::new(said.as_str()).small().color(theme::ACCENT())).wrap());
                    }
                    ui.add_space(6.0);
                    if push(ui, "Fermer").clicked() {
                        keep = false;
                    }
                }
                Dialog::Requests => {
                    ui.heading("Demandes des super agents");
                    ui.weak("Les commandes que les super agents ont demandé à lancer, les plus récentes en haut. Rien à faire pour celles déjà faites. « Toujours autoriser… » sert seulement si tu veux qu'ils puissent relancer une commande sans demander la prochaine fois.");
                    ui.add_space(6.0);
                    let requests = self.atelier.recent_requests();
                    if requests.is_empty() {
                        ui.label("Aucune demande pour l'instant.");
                    }
                    egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
                        for request in &requests {
                            let (ident, command) = (request["id"].as_str().unwrap_or("").to_owned(), request["command"].as_str().unwrap_or("").to_owned());
                            let project = request["project"].as_str().unwrap_or("").to_owned();
                            let waiting = request["status"] == "waiting";
                            let status = match request["status"].as_str().unwrap_or("") {
                                "waiting" => "en attente",
                                "running" => "lancée",
                                "done" => "faite",
                                "refused" => "refusée",
                                "lapsed" => "sans suite",
                                other => other,
                            };
                            card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(request["title"].as_str().unwrap_or("")).strong());
                                    ui.label(RichText::new(format!("{project} · {status}")).small().color(theme::WEAK()));
                                });
                                ui.add(egui::Label::new(RichText::new(elide_plain(&command, 300).0).monospace().small()).wrap());
                                if let Some(why) = request["why"].as_str().filter(|w| !w.is_empty()) {
                                    ui.label(RichText::new(elide_plain(why, 200).0).small().color(theme::WEAK()));
                                }
                                if request["status"] == "lapsed" {
                                    ui.label(RichText::new(request["reason"].as_str().unwrap_or("")).small().color(theme::WEAK()));
                                }
                                ui.horizontal(|ui| {
                                    if waiting && push_as(ui, "Autoriser une fois", Look::Main).clicked()
                                        && let Err(problem) = self.atelier.answer_request(&ident, true, "allowed by the player") {
                                        self.notice = problem.to_string();
                                    }
                                    if waiting && push(ui, "Refuser").clicked()
                                        && let Err(problem) = self.atelier.answer_request(&ident, false, "refused by the player") {
                                        self.notice = problem.to_string();
                                    }
                                    let already = !project.is_empty() && crate::atelier::allowed_by(&self.atelier.always_allowed(&project), &command);
                                    if already {
                                        ui.label(RichText::new("déjà toujours autorisée").small().color(theme::WEAK()));
                                        if tiny(ui, "Voir la liste").clicked() {
                                            self.dialog = Dialog::Allowed { project: project.clone(), rule: String::new(), request: None };
                                            keep = false;
                                        }
                                    } else if !project.is_empty() && push(ui, "Toujours autoriser…").clicked() {
                                        self.dialog = Dialog::Allowed { project: project.clone(), rule: command.clone(), request: waiting.then(|| ident.clone()) };
                                        keep = false;
                                    }
                                });
                            });
                        }
                    });
                    if push(ui, "Fermer").clicked() {
                        keep = false;
                    }
                }
                Dialog::OftenAsked => {
                    ui.heading("Commandes souvent demandées");
                    ui.weak(format!("Les super agents ont demandé ces commandes {} fois ou plus. « Toujours autoriser » les laisse passer sans te demander, avec tout ce qui suit (les options, les fichiers). Les commandes dangereuses restent interdites.", crate::atelier::OFTEN_ASKED));
                    ui.add_space(6.0);
                    let often = self.atelier.often_asked();
                    if often.is_empty() {
                        ui.label("Plus rien à voir ici.");
                    }
                    egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
                        for asked in &often {
                            let project = asked["project"].as_str().unwrap_or("").to_owned();
                            let family = asked["family"].as_str().unwrap_or("").to_owned();
                            card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(family.as_str()).monospace().strong());
                                    ui.label(RichText::new(format!("{project} · demandée {} fois", asked["count"].as_u64().unwrap_or(0))).small().color(theme::WEAK()));
                                });
                                let example = asked["example"].as_str().unwrap_or("");
                                if example != family {
                                    ui.add(egui::Label::new(RichText::new(format!("Dernière : {}", elide_plain(example, 200).0)).small().color(theme::WEAK())).wrap());
                                }
                                ui.horizontal(|ui| {
                                    let allow = push_as(ui, "Toujours autoriser", Look::Main);
                                    allow.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Toujours autoriser : {family}")));
                                    if allow.clicked() {
                                        match self.atelier.always_allow(&project, &family) {
                                            Ok(_) => self.notice.clear(),
                                            Err(problem) => self.notice = problem.to_string(),
                                        }
                                    }
                                    let ignore = push(ui, "Ne plus proposer");
                                    ignore.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Ne plus proposer : {family}")));
                                    if ignore.clicked() {
                                        self.atelier.ignore_often_asked(&project, &family);
                                    }
                                });
                            });
                        }
                    });
                    if !self.notice.is_empty() {
                        ui.add(egui::Label::new(RichText::new(self.notice.as_str()).small().color(theme::ACCENT())).wrap());
                    }
                    if push(ui, "Fermer").clicked() {
                        keep = false;
                    }
                }
                Dialog::Allowed { project, rule, request } => {
                    ui.heading(format!("Toujours autorisé : {project}"));
                    ui.weak("Les super agents de ce projet peuvent lancer ces commandes sans te demander. Les commandes dangereuses (push, merge, rm, tout ce qui change git) restent interdites, quoi qu'on mette ici.");
                    ui.add_space(6.0);
                    let rules = self.atelier.always_allowed(project);
                    if rules.is_empty() {
                        ui.label(RichText::new("Rien pour l'instant : seuls git status, diff, log, add, commit et les tests du projet passent seuls.").color(theme::WEAK()));
                    }
                    for known in &rules {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(known.as_str()).monospace());
                            let remove = tiny(ui, "Retirer");
                            remove.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Retirer : {known}")));
                            if remove.clicked()
                                && let Err(problem) = self.atelier.forget_allowed(project, known) {
                                self.notice = problem.to_string();
                            }
                        });
                    }
                    ui.add_space(8.0);
                    ui.label("Ajouter une commande (facultatif), par exemple « python tools/check.py » :");
                    let field = ui.add(egui::TextEdit::multiline(rule).desired_rows(2).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace));
                    field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Commande à toujours autoriser"));
                    ui.horizontal(|ui| {
                        if push(ui, "Fermer").clicked() {
                            keep = false;
                        }
                        let listed = crate::atelier::allowed_by(&rules, rule);
                        let empty = rule.trim().is_empty();
                        if listed && !empty {
                            ui.label(RichText::new("déjà dans la liste : rien à faire, tu peux fermer").color(theme::WEAK()));
                        }
                        if push_if(ui, !empty && !listed, "Toujours autoriser", Look::Main).clicked() {
                            match self.atelier.always_allow(project, rule) {
                                Ok(kept) => {
                                    // The request it came from goes on at once, if its command is now allowed.
                                    if let Some(ident) = request.take() {
                                        let asked = self.atelier.recent_requests().into_iter().find(|r| r["id"] == ident.as_str());
                                        let command = asked.and_then(|r| r["command"].as_str().map(str::to_owned)).unwrap_or_default();
                                        if command == kept || command.starts_with(&format!("{kept} ")) {
                                            let _ = self.atelier.answer_request(&ident, true, "allowed for good by the player");
                                        }
                                    }
                                    rule.clear();
                                    self.notice.clear();
                                }
                                Err(problem) => self.notice = problem.to_string(),
                            }
                        }
                    });
                }
                Dialog::Text { title, text } => {
                    ui.heading(title.as_str());
                    egui::ScrollArea::both().max_height(520.0).stick_to_bottom(title.contains("Tests")).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(text.as_str()).monospace().small()).extend());
                    });
                    if push(ui, "Fermer").clicked() {
                        keep = false;
                    }
                }
                Dialog::Changes { ident, whose, title, branch, loaded, chosen } => {
                    let read = loaded.lock().unwrap().clone();
                    // The same size while reading as after: the window is centred once.
                    let height = (ctx.content_rect().height() - 220.0).clamp(280.0, 680.0);
                    let mut next = None;
                    ui.horizontal(|ui| {
                        ui.heading(format!("Changements : {title}"));
                        ui.label(RichText::new(branch.as_str()).small().color(theme::WEAK()));
                    });
                    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::top_down(Align::Min), |ui| {
                    ui.set_min_height(height);
                    match &read {
                        None => {
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                busy(ui);
                                ui.label(RichText::new("Lecture des changements…").color(theme::WEAK()));
                            });
                            ui.add_space(12.0);
                        }
                        Some(Err(problem)) => {
                            ui.colored_label(BAD, problem.as_str());
                        }
                        Some(Ok(changes)) => changes_view(ui, changes, chosen),
                    }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if icon_button(ui, None, "Fermer", Look::Plain, None).clicked() {
                            keep = false;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let into = match &read { Some(Ok(changes)) => changes.base_branch.clone(), _ => String::new() };
                            let agent = (*whose == Whose::Agent).then(|| self.atelier.agent(ident).ok()).flatten();
                            let for_a_task = agent.as_ref().is_some_and(|a| a.setup.parent.is_some());
                            let working = agent.as_ref().is_some_and(|a| a.working());
                            if for_a_task {
                                ui.label(RichText::new("Sa tâche relira et fusionnera ce travail.").color(theme::WEAK()));
                            } else {
                                let label = if into.is_empty() { "Fusionner".to_owned() } else { format!("Fusionner dans {into}") };
                                let merge = ui.add_enabled_ui(!into.is_empty() && !working, |ui| icon_button(ui, Some(icon::CHECK), &label, Look::Main, None)).inner;
                                if merge.on_disabled_hover_text("Il travaille encore : attends qu'il ait fini, ou arrête-le.").clicked() {
                                    next = Some(ChangesNext::Merge(into));
                                }
                            }
                            if icon_button(ui, Some(icon::DELETE), "Jeter", Look::Danger, None).clicked() {
                                next = Some(ChangesNext::Discard);
                            }
                        });
                    });
                    let (target, whose) = (ident.clone(), *whose);
                    let (one, gone) = match whose {
                        Whose::Task => ("la tâche", "la tâche, sa copie et sa branche disparaissent"),
                        Whose::Agent => ("l'agent", "l'agent, sa copie et sa branche disparaissent"),
                    };
                    match next {
                        Some(ChangesNext::Merge(into)) => {
                            dialog = Dialog::Confirm {
                                text: format!("Fusionner ce travail dans « {into} », dans le dossier du projet ? Ce qui n'était pas encore enregistré l'est d'abord sur la branche de {one} ; ensuite {gone}."),
                                yes: Box::new(move |atelier| match whose {
                                    Whose::Task => atelier.merge_task(&target),
                                    Whose::Agent => atelier.merge_agent(&target),
                                }.map_err(|p| p.to_string())),
                            };
                        }
                        Some(ChangesNext::Discard) => {
                            dialog = Dialog::Confirm {
                                text: format!("Jeter ce travail ? {}, et ce qui a été fait est perdu.", capitalised(gone)),
                                yes: Box::new(move |atelier| match whose {
                                    Whose::Task => atelier.discard_task(&target),
                                    Whose::Agent => atelier.discard(&target),
                                }.map_err(|p| p.to_string())),
                            };
                        }
                        None => {}
                    }
                }
                Dialog::Confirm { text, .. } => {
                    ui.label(text.as_str());
                    ui.horizontal(|ui| {
                        if push(ui, "Annuler").clicked() {
                            keep = false;
                        }
                        if push_as(ui, "Oui", Look::Main).clicked() {
                            keep = false;
                            if let Dialog::Confirm { yes, .. } = std::mem::replace(&mut dialog, Dialog::None) {
                                self.in_background(ctx, yes);
                            }
                        }
                    });
                }
            }
            if !self.notice.is_empty() {
                ui.colored_label(BAD, &self.notice);
            }
        });
        if searching && shown.should_close() {
            keep = false;
        }
        if keep {
            self.dialog = dialog;
        } else {
            self.notice.clear();
            if self.atelier.dictation_stage(DIALOG_DICTATION) == Some("listening") {
                let _ = self.atelier.toggle_text_dictation(DIALOG_DICTATION);
            }
        }
    }

    fn read_state(&mut self) {
        self.state = self.atelier.state();
        self.read_at = Instant::now();
    }

    /// What just happened is said by its sound. Sessions that worked and went
    /// quiet are waiting for you: the list and the title say so, and the taskbar.
    fn announce_waiting(&mut self, ctx: &egui::Context) {
        let now_waiting: Vec<String> = self.state["terminals"].as_array().into_iter().flatten()
            .filter(|t| t["waiting"] == true).filter_map(|t| t["id"].as_str().map(str::to_owned)).collect();
        let fresh = now_waiting.iter().any(|id| !self.waiting.contains(id));
        let notice = if self.notice.is_empty() { self.dialog_notice.clone() } else { self.notice.clone() };
        let sound = self.watch.next(&self.state, &notice, crate::system::now());
        if self.probe.is_none() {
            if let Some(sound) = sound {
                self.atelier.play_sound(sound);
            }
            if fresh && self.state["settings"]["flash"] != "off" {
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
            }
        }
        if now_waiting.len() != self.waiting.len() {
            let title = if now_waiting.is_empty() { "Ai-telier".to_owned() } else { format!("({}) Ai-telier", now_waiting.len()) };
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
        self.waiting = now_waiting;
    }

    /// Plays them all, one after the other, the list showing which is which.
    fn play_all_sounds(&self, ctx: &egui::Context) {
        let (atelier, playing, ctx) = (self.atelier.clone(), self.playing.clone(), ctx.clone());
        std::thread::spawn(move || {
            for sound in sounds::ORDER {
                *playing.lock().unwrap() = Some(sound);
                ctx.request_repaint();
                atelier.play_sound(sound);
                std::thread::sleep(std::time::Duration::from_millis(sound.milliseconds() as u64 + 700));
            }
            *playing.lock().unwrap() = None;
            ctx.request_repaint();
        });
    }

    /// The session the keyboard writes to, when no dialog is in the way.
    fn focused_terminal(&self) -> Option<Arc<Terminal>> {
        if !matches!(self.dialog, Dialog::None) {
            return None;
        }
        self.atelier.terminals().into_iter().find(|t| self.focused.as_deref() == Some(&t.id))
    }

    /// The session a picture goes to: the one the roulette's bar writes to, unless
    /// the player is in a terminal of their own.
    fn pictured_terminal(&self) -> Option<Arc<Terminal>> {
        let focused = self.focused_terminal();
        if !matches!(self.dialog, Dialog::None) || focused.as_ref().is_some_and(|t| !self.shows_chat(t)) {
            return focused;
        }
        let bar = self.bar_to.as_ref().and_then(|id| self.atelier.terminals().into_iter().find(|t| t.id == *id));
        bar.or(focused)
    }

    /// A picture for a session: above the line of its chat, or at its terminal's prompt.
    fn attach_image(&mut self, terminal: &Terminal, raw: &[u8]) {
        if self.writes_in_chat(terminal) {
            self.picture_in_chat(terminal, raw);
            return;
        }
        if let Err(problem) = self.atelier.attach_image(terminal, raw) {
            self.notice = problem.to_string();
        }
    }

    /// Ctrl+V or a right click. Any text was already pasted, as in any terminal.
    fn paste_image(&mut self) {
        if !view::take_paste() {
            return;
        }
        if let Some(terminal) = self.pictured_terminal() {
            let copied = (self.atelier.clipboard)();
            if let (false, Some(image)) = (copied.text, copied.image) {
                self.attach_image(&terminal, &image);
            }
        }
    }

    /// Pictures dropped on the window go to the session in use, or the only one there is.
    fn drop_images(&mut self, ctx: &egui::Context) {
        if !matches!(self.dialog, Dialog::None) {
            return; // its own dialog takes them
        }
        let dropped: Vec<PathBuf> = ctx.input(|input| input.raw.dropped_files.iter().filter_map(|file| file.path.clone()).collect());
        if dropped.is_empty() {
            return;
        }
        let terminals = self.atelier.terminals();
        let target = self.pictured_terminal().or(if terminals.len() == 1 { terminals.first().cloned() } else { None });
        let Some(terminal) = target else {
            self.notice = "Clique d'abord sur la session qui doit recevoir l'image.".to_owned();
            return;
        };
        for file in dropped {
            match std::fs::read(&file) {
                Ok(raw) => self.attach_image(&terminal, &raw),
                Err(error) => self.notice = error.to_string(),
            }
        }
    }

    fn take_picture(&mut self, ctx: &egui::Context) {
        let Some(probe) = &mut self.probe else { return };
        let shot = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = shot {
            let _ = std::fs::write(&probe.out, view::encode_png(&image));
            let causes: Vec<String> = self.causes.iter().map(|(cause, times)| format!("{times} {cause}")).collect();
            let _ = std::fs::write(probe.out.with_extension("frames"), format!("{}
{}", self.frames, causes.join("
")));
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if !probe.asked && Instant::now() >= probe.until {
            probe.asked = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}

fn add_images(images: &mut Vec<(String, Vec<u8>)>, files: &[PathBuf], notice: &mut String) {
    for file in files {
        if images.len() >= IMAGE_COUNT {
            *notice = format!("{IMAGE_COUNT} images au plus par tâche.");
            return;
        }
        match std::fs::read(file) {
            Ok(raw) if image_kind(&raw).is_some() => images.push((file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), raw)),
            Ok(_) => *notice = "seulement des images PNG, JPEG, GIF et WebP".to_owned(),
            Err(error) => *notice = error.to_string(),
        }
    }
}

const NO_IMAGE: &str = "pas d'image dans le presse-papiers : fais ta capture (Win+Maj+S), puis réessaie";

impl eframe::App for App {
    /// A probe can put the pointer somewhere, to see what lights up under it:
    /// ATELIER_PROBE_HOVER="x,y,s", from s seconds before the picture; "x,y,s,up" turns the wheel there, by so many points.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        let Some(probe) = &self.probe else { return };
        let Ok(place) = std::env::var("ATELIER_PROBE_HOVER") else { return };
        let numbers: Vec<f32> = place.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        let ([x, y, before] | [x, y, before, _]) = numbers[..] else { return };
        if probe.until.saturating_duration_since(Instant::now()).as_secs_f32() <= before {
            raw_input.events.push(egui::Event::PointerMoved(egui::pos2(x, y)));
            static TURNED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            // Once the pointer is known to be there.
            if let Some(up) = numbers.get(3) && TURNED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 3 {
                raw_input.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, *up), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move });
            }
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frames += 1;
        if self.probe.is_some() {
            for cause in ui.ctx().repaint_causes() {
                *self.causes.entry(cause.to_string()).or_default() += 1;
            }
        }
        self.draw(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.keep_drafts(true);
        self.atelier.shutdown();
    }
}

impl App {
    /// What happens between frames: news from the background, the title, the probe's picture.
    pub fn tick(&mut self, ctx: &egui::Context) {
        let front = ctx.input(|i| i.viewport().focused.unwrap_or(true) && !i.viewport().minimized.unwrap_or(false));
        // A probe's window is never in front: it can be told to act as if it were.
        let told = self.probe.is_some() && std::env::var("ATELIER_PROBE_AWAKE").is_ok();
        self.atelier.front.store(front || told, Ordering::Relaxed);
        Clock::tick(ctx, front || told);
        if self.atelier.quitting.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let light = self.state["settings"]["theme"] == "light";
        if light != theme::is_light() {
            theme::set_light(ctx, light);
        }
        let accent = self.state["settings"]["accent"].as_str().unwrap_or("orange");
        if accent != theme::accent_id() {
            theme::set_accent(ctx, accent);
        }
        if self.finish() != theme::finish() {
            theme::set_finish(ctx, self.finish());
        }
        self.keep_drafts(false);
        self.take_picture(ctx);
        self.paste_image();
        self.drop_images(ctx);
        self.take_dictated();
        if let Some(problem) = self.atelier.take_dictation_problem() {
            self.notice = problem;
        }
        if self.atelier.show.swap(false, Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if let Ok(done) = self.done_rx.try_recv() {
            match done {
                Ok(()) => self.notice.clear(),
                Err(problem) => self.notice = problem,
            }
            self.read_state();
        }
        if self.read_at.elapsed().as_millis() >= 1000 {
            self.read_state();
            self.announce_waiting(ctx);
        }
        if self.probe.is_none() && self.window_read.elapsed().as_secs() >= 2 {
            self.window_read = Instant::now();
            self.keep_window_place(ctx);
        }
    }

    /// Notes where the window is, for the next time. Maximized, it keeps the place
    /// it had before, to go back to; minimized, nothing changes.
    fn keep_window_place(&mut self, ctx: &egui::Context) {
        let seen = ctx.input(|input| {
            let viewport = input.viewport();
            Some((viewport.outer_rect?, viewport.inner_rect?, viewport.maximized.unwrap_or(false), viewport.minimized.unwrap_or(false)))
        });
        let Some((outer, inner, maximized, minimized)) = seen else { return };
        if minimized {
            return;
        }
        let before = self.state["settings"]["window"].as_str().and_then(saved_window);
        let place = match (maximized, before) {
            (true, Some(before)) => WindowPlace { maximized: true, ..before },
            _ => WindowPlace { position: [outer.min.x, outer.min.y], size: [inner.width(), inner.height()], maximized },
        };
        if before != Some(place) && saved_window(&window_setting(place)).is_some() {
            self.setting("window", &window_setting(place));
        }
    }

    /// The side panel folded away: a button to bring it back, and how many sessions wait.
    fn rail(&mut self, ui: &mut egui::Ui) {
        if self.finish() != Finish::Usual {
            return self.rail_bubble(ui);
        }
        ui.vertical_centered(|ui| {
            ui.add_space(4.0);
            if fold_button(ui, false).clicked() {
                self.setting("side", "open");
            }
            let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
            self.home_button(ui, rect);
            let waiting = self.waiting.len();
            if waiting > 0 {
                ui.add_space(8.0);
                ui.label(RichText::new(waiting.to_string()).font(theme::bold(14.0)).color(WAIT))
                    .on_hover_text(format!("{waiting} session(s) t'attendent"));
            }
        });
    }

    /// Where that bubble is: taller with a number under its arrow.
    fn rail_place(&self, ctx: &egui::Context) -> egui::Rect {
        let number = !self.waiting.is_empty() || !self.atelier.terminals().is_empty() || !self.atelier.agents().is_empty();
        egui::Rect::from_min_size(ctx.content_rect().min + vec2(6.0, 8.0), vec2(36.0, if number { 94.0 } else { 70.0 }))
    }

    /// The side panel folded into one bubble, which is all of it the button that brings it
    /// back: an arrow, and under it how many sessions wait, or are open.
    fn rail_bubble(&mut self, ui: &mut egui::Ui) {
        let waiting = self.waiting.len();
        let open = self.atelier.terminals().len() + self.atelier.agents().len();
        let (number, ink, more) = if waiting > 0 { (waiting, WAIT, "session(s) t'attendent") } else { (open, theme::WEAK(), "session(s) ouverte(s)") };
        let place = self.rail_place(ui.ctx());
        let response = ui.interact(place, ui.id().with("rail"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Déplier le menu"));
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
        let mut painter = ui.painter().clone();
        painter.set_clip_rect(ui.ctx().content_rect());
        let fill = theme::mix(theme::SIDE(), theme::ACCENT(), 0.30 * lit);
        if theme::is_glass() {
            glass::pane(&painter, place, 18.0, fill, 0.5);
        } else {
            painter.rect(place, theme::round(18.0), fill, egui::Stroke::new(1.0, theme::EDGE()), egui::StrokeKind::Inside);
        }
        if lit > 0.0 {
            // Its light goes round the bubble itself.
            painter.rect_stroke(place, if theme::is_glass() { 18.0 } else { theme::round(18.0) }, egui::Stroke::new(1.2, theme::ACCENT().gamma_multiply(0.8 * lit)), egui::StrokeKind::Inside);
        }
        let arrow = egui::pos2(place.center().x + 2.0 * lit, place.top() + 18.0);
        let bright = theme::mix(theme::WEAK(), theme::STRONG(), lit);
        match theme::icon_font(14.0) {
            Some(font) => painter.text(arrow, egui::Align2::CENTER_CENTER, icon::CHEVRON_RIGHT, font, bright),
            None => painter.text(arrow, egui::Align2::CENTER_CENTER, "»", egui::FontId::proportional(18.0), bright),
        };
        let mut hint = "Déplier le menu".to_owned();
        if number > 0 {
            painter.text(egui::pos2(place.center().x, place.top() + 78.0), egui::Align2::CENTER_CENTER, number.to_string(), theme::bold(13.0), ink);
            hint += &format!(" · {number} {more}");
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked() {
            self.setting("side", "open");
        }
        // Over the bubble, which is a button itself.
        self.home_button(ui, egui::Rect::from_center_size(egui::pos2(place.center().x, place.top() + 50.0), vec2(28.0, 28.0)));
    }

    /// The way home while the side panel is folded.
    fn home_button(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let response = ui.interact(rect, ui.id().with("folded home"), Sense::click());
        let here = self.tab == Tab::Home;
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, here, "Accueil"));
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
        let mut painter = ui.painter().clone();
        painter.set_clip_rect(ui.ctx().content_rect());
        let strength = (0.40 * lit).max(if here { 0.26 } else { 0.0 });
        if strength > 0.0 {
            painter.circle_filled(rect.center(), 14.0, theme::ACCENT().gamma_multiply(strength));
        }
        let ink = theme::mix(theme::WEAK(), theme::STRONG(), if here { 1.0 } else { lit });
        match theme::icon_font(15.0) {
            Some(font) => { painter.text(rect.center(), egui::Align2::CENTER_CENTER, icon::HOME, font, ink); }
            None => { painter.text(rect.center(), egui::Align2::CENTER_CENTER, "⌂", egui::FontId::proportional(16.0), ink); }
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Accueil").clicked() {
            self.go(Tab::Home, None);
        }
    }

    /// What went wrong, in a bubble at the bottom right until it is closed.
    fn notice_bubble(&mut self, ctx: &egui::Context) {
        // Over the line to write in, not on it: its button to send stays in reach.
        let line = if self.tab == Tab::Work { self.writing_height() } else { 0.0 };
        egui::Area::new(egui::Id::new("notice"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -16.0 - line))
            .show(ctx, |ui| {
                egui::Frame::new().fill(theme::CARD()).stroke(egui::Stroke::new(1.0, BAD.gamma_multiply(0.6))).corner_radius(10)
                    .inner_margin(egui::Margin { left: 12, right: 8, top: 10, bottom: 10 })
                    .shadow(theme::shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(120) }))
                    .show(ui, |ui| {
                        ui.set_max_width(380.0);
                        ui.horizontal(|ui| {
                            if let Some(font) = theme::icon_font(16.0) {
                                ui.label(RichText::new(icon::WARNING.to_string()).font(font).color(BAD));
                            }
                            ui.add(egui::Label::new(RichText::new(&self.notice).color(theme::TEXT())).wrap());
                            if tiny(ui, "×").clicked() {
                                self.notice.clear();
                            }
                        });
                    });
            });
    }

    /// Whether anything moves by itself: not with the moving background off, nor without effects.
    fn moving(&self) -> bool {
        self.state["settings"]["motion"] != "off" && self.finish() != Finish::Plain
    }

    /// How the player wants the window dressed.
    fn finish(&self) -> Finish {
        theme::finish_named(self.state["settings"]["finish"].as_str().unwrap_or(""))
    }

    /// The time the lights that drift go by, asking for their next frame. It stands
    /// still with the moving background turned off; behind other windows they wait.
    fn drift(&self, ctx: &egui::Context) -> f64 {
        if !self.moving() {
            return 0.0;
        }
        let clock = Clock::of(ctx);
        clock.again(ctx, DRIFT_FRAME);
        clock.time
    }

    /// The same window, the logo coming first: not with the moving background off.
    pub fn with_opening(mut self) -> Self {
        // A probe shows one moment of it, standing still: ATELIER_PROBE_OPENING=1.4.
        let moment = std::env::var("ATELIER_PROBE_OPENING").ok().and_then(|at| at.parse().ok());
        self.opening = if self.probe.is_some() { moment } else { (self.moving()).then_some(0.0) };
        self
    }

    /// Whether the logo is still in front of the window.
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    fn play_opening(&mut self, ctx: &egui::Context) {
        let Some(seconds) = self.opening else { return };
        let window = ctx.content_rect();
        let layer = egui::LayerId::new(egui::Order::Debug, egui::Id::new("opening"));
        opening::draw(&ctx.layer_painter(layer), window, seconds);
        // What is behind it is not clicked by mistake: a click only skips it.
        egui::Area::new(egui::Id::new("opening-guard")).order(egui::Order::Debug).fixed_pos(window.min).fade_in(false).show(ctx, |ui| {
            ui.allocate_response(window.size(), Sense::click_and_drag());
        });
        if self.probe.is_some() {
            return;
        }
        // A frame that takes long at the start does not make it jump.
        let next = seconds + ctx.input(|i| i.unstable_dt).min(1.0 / 30.0);
        let skipped = ctx.input(|i| i.pointer.any_released() || i.key_pressed(egui::Key::Escape));
        self.opening = (next < opening::LONG && !skipped).then_some(next);
        ctx.request_repaint();
    }

    /// One frame of the window.
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.bar_to = None;
        self.answer_after_menu(&ctx);
        // Folding and unfolding slide: the panel grows or shrinks for a fifth of a
        // second, empty on the way; what it holds shows once it is there.
        let open = self.state["settings"]["side"] != "closed";
        let glass = theme::is_glass();
        let shown = if glass {
            // As soft at both ends, whichever way it goes.
            ctx.animate_bool_with_time_and_easing(egui::Id::new("side-open"), open, SHRINK, |t| t * t * (3.0 - 2.0 * t))
        } else {
            ctx.animate_bool_with_time_and_easing(egui::Id::new("side-open"), open, theme::lasts(SLIDE), egui::emath::easing::cubic_out)
        };
        if glass {
            // One background under it all: the side bar floats over it.
            let window = ctx.content_rect();
            ui.painter().rect_filled(window, 0.0, theme::DEEP());
            theme::aurora(ui.painter(), window, self.drift(&ctx));
            glass::ground(ui.painter(), window);
        }
        // A probe shows one moment of it folding: ATELIER_PROBE_FOLD=0.6.
        let moment = std::env::var("ATELIER_PROBE_FOLD").ok().filter(|_| self.probe.is_some()).and_then(|at| at.parse().ok());
        let shown = moment.unwrap_or(shown);
        // Glass keeps a little room around it.
        let off = if glass { 8.0 } else { 0.0 };
        let margin = (6.0 + (6.0 + off) * shown).round() as i8;
        let frame = egui::Frame::new().fill(if glass { Color32::TRANSPARENT } else { theme::SIDE() }).inner_margin(margin);
        egui::Panel::left("side").exact_size(RAIL + (SIDE + off - RAIL) * shown).resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| {
            // Dark, with a thin line of light moving down its right side.
            let place = ui.max_rect().expand(margin as f32);
            if glass {
                if shown > 0.0 {
                    // Folding, it goes to its bubble in a diagonal, what is in it fading on the way.
                    let window = ctx.content_rect();
                    let (whole, bubble) = (egui::Rect::from_min_max(window.min + vec2(off, off), egui::pos2(window.left() + SIDE + off, window.bottom() - off)), self.rail_place(&ctx));
                    let place = egui::Rect::from_min_max(bubble.min.lerp(whole.min, shown), bubble.max.lerp(whole.max, shown));
                    // Its shadow goes on past the side bar.
                    let mut painter = ui.painter().clone();
                    painter.set_clip_rect(window);
                    glass::pane(&painter, place, egui::lerp(18.0..=22.0, shown), theme::SIDE(), egui::lerp(0.5..=0.76, shown));
                    let clear = ((shown - 0.45) / 0.55).clamp(0.0, 1.0);
                    if shown < 1.0 && clear > 0.0 {
                        // Laid out as when it is open: only its picture shrinks with the glass, and fades.
                        let room = whole.expand(off).shrink(6.0 + 6.0 + off);
                        let mut inside = ui.new_child(egui::UiBuilder::new().id_salt("side-folding").max_rect(room).layout(Layout::top_down(Align::Min)));
                        inside.set_clip_rect(whole);
                        inside.set_opacity(clear * clear);
                        let scale = (place.width() / whole.width()).min(place.height() / whole.height());
                        let shrunk = egui::emath::TSTransform::new(place.min.to_vec2() - whole.min.to_vec2() * scale, scale);
                        inside.with_visual_transform(shrunk, |ui| self.side(ui));
                    }
                }
            } else {
                let time = self.drift(&ctx);
                theme::light_line(&ui.painter().with_clip_rect(place), place.with_min_x(place.right() - 1.5), time);
            }
            if shown >= 1.0 {
                self.side(ui);
            } else if shown <= 0.0 {
                self.rail(ui);
            }
        });
        self.keys(&ctx);
        // A page scrolls down to the window's edge: its fade, where more is below, ends there too.
        let margin = if self.tab == Tab::Work { egui::Margin::same(8) } else { egui::Margin { left: 8, right: 8, top: 8, bottom: 0 } };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(if glass { Color32::TRANSPARENT } else { theme::PANEL() }).inner_margin(margin)).show(ui, |ui| {
            let sessions = !self.atelier.terminals().is_empty() || !self.atelier.agents().is_empty() || self.atelier.blender_pane();
            if !glass && (self.tab != Tab::Work || !sessions) && self.moving() {
                let place = ui.max_rect().expand(8.0);
                theme::aurora(ui.painter(), place, self.drift(&ctx));
            }
            let shown = if theme::is_plain() { 1.0 } else { (self.page_since.elapsed().as_secs_f32() / PAGE_FADE).min(1.0) };
            let eased = egui::emath::easing::cubic_out(shown);
            let mut rise = 0.0;
            if shown < 1.0 {
                ui.set_opacity(0.1 + 0.9 * eased);
                if self.moving() {
                    rise = PAGE_RISE * (1.0 - eased);
                }
                ctx.request_repaint();
            }
            // Only its picture moves: what is clicked is already in its place.
            ui.with_visual_transform(egui::emath::TSTransform::from_translation(vec2(0.0, rise)), |ui| match self.tab {
                Tab::Home => self.welcome(ui),
                Tab::Work => self.panels(ui),
                Tab::Settings => self.settings_page(ui),
                Tab::Projects => self.projects_page(ui),
                Tab::Models => self.models_page(ui),
                _ => self.column_page(ui),
            });
        });
        if !self.notice.is_empty() && matches!(self.dialog, Dialog::None) {
            self.notice_bubble(&ctx);
        }
        self.dialogs(&ctx);
        self.linking_card(&ctx);
        self.signing_card(&ctx);
        self.play_opening(&ctx);
        self.blender_card(&ctx);
        glass::glaze_overlays(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_stops_behind_another_window_and_never_jumps() {
        let ctx = egui::Context::default();
        let at = |time: f64, front: bool| {
            let _ = ctx.run_ui(egui::RawInput { time: Some(time), ..Default::default() }, |ui| Clock::tick(ui.ctx(), front));
            Clock::of(&ctx).time
        };
        assert_eq!(at(100.0, true), 0.0);
        assert!((at(100.1, true) - 0.1).abs() < 1e-9);
        for seconds in 1..60 {
            assert!((at(100.1 + seconds as f64, false) - 0.1).abs() < 1e-9, "still while behind");
        }
        assert!((at(170.0, true) - 0.1).abs() < 1e-9, "no jump on the way back");
        assert!((at(170.1, true) - 0.2).abs() < 1e-9);
        assert!((at(300.0, true) - 0.45).abs() < 1e-9, "nor after a rest");
    }

    #[test]
    fn the_session_says_when_it_starts_again() {
        assert_eq!(session_reset("28 nov. 22:30", 28).as_deref(), Some("Repart à 22:30"));
        assert_eq!(session_reset("29 nov. 1:00", 28).as_deref(), Some("Repart demain à 1:00"));
        assert_eq!(session_reset("1 déc. 0:00", 30).as_deref(), Some("Repart demain à 0:00"), "across a month");
        assert_eq!(session_reset("25 déc.", 25), None, "no time, nothing to say");
        assert_eq!(session_reset("", 25), None);
        assert_eq!(session_reset("soon", 25), None, "what could not be read");

        assert_eq!(utc_parts("2026-11-07 03:55:33 UTC"), Some([2026, 11, 7, 3, 55, 33]));
        for odd in ["", "soon", "2026-11-07 03:55:33", "2026-13-07 03:55:33 UTC", "2026-11-07 03:55 UTC", "2026-11-07 03:55:33:01 UTC"] {
            assert_eq!(utc_parts(odd), None, "{odd:?}");
        }
        // On this PC's clock: what Windows says the same moment is here.
        let here = crate::system::utc_to_local([2026, 7, 14, 12, 5, 0]).unwrap();
        assert_eq!(here.2, 5, "whole hours apart, here");
        assert_eq!(utc_reset("2026-07-14 12:05:00 UTC", here.0).as_deref(), Some(format!("Repart à {}:05", here.1).as_str()));
        assert!(utc_reset("2026-07-14 12:05:00 UTC", here.0 + 1).unwrap().starts_with("Repart demain à"));
        assert_eq!(utc_reset("2026-07-14 12:05:00", 14), None);
        assert_eq!(utc_week_reset("2026-07-14 12:05:00 UTC", here.0).as_deref(), Some(format!("Repart à {}:05", here.1).as_str()));
        assert_eq!(utc_week_reset("2026-07-14 12:05:00 UTC", here.0 - 5).as_deref(), Some(format!("Repart le {} à {}:05", here.0, here.1).as_str()));
        assert_eq!(utc_week_reset("", 14), None);
    }

    #[test]
    fn a_chief_and_a_mission_are_told_apart_by_their_marks() {
        assert_eq!(Mark::of(&serde_json::json!({"super": true})), Mark::Mission);
        assert_eq!(Mark::of(&serde_json::json!({"subagent": true})), Mark::Dot);
        assert_eq!(Mark::of(&serde_json::json!({"title": "A task"})), Mark::Chief);
        let centre = egui::pos2(10.0, 20.0);
        let within = |shapes: &[egui::Shape]| shapes.iter().map(|s| s.visual_bounding_rect()).reduce(|a, b| a.union(b)).unwrap();
        // A chief: a ring, open in the middle, round a filled dot.
        let chief = Mark::Chief.shapes(centre, 6.0, Color32::RED);
        let [egui::Shape::Circle(ring), egui::Shape::Circle(inner)] = chief.as_slice() else { panic!("{chief:?}") };
        assert!(ring.fill == Color32::TRANSPARENT && ring.stroke.color == Color32::RED && inner.fill == Color32::RED);
        assert!(inner.radius + 1.0 < ring.radius - ring.stroke.width / 2.0, "a gap between the dot and its ring");
        // A mission: a diamond, points up and to the sides, round a filled one.
        let mission = Mark::Mission.shapes(centre, 6.0, Color32::RED);
        let [egui::Shape::Path(outline), egui::Shape::Path(core)] = mission.as_slice() else { panic!("{mission:?}") };
        assert!(outline.closed && outline.fill == Color32::TRANSPARENT && core.fill == Color32::RED);
        assert_eq!(outline.points[0], centre - vec2(0.0, outline.points[1].x - centre.x), "a point straight up");
        assert!(core.points[1].x - centre.x + 1.0 < outline.points[1].x - centre.x, "a gap between the two");
        // Both about the same size, and the dot smaller.
        let (a, b, d) = (within(&chief), within(&mission), within(&Mark::Dot.shapes(centre, 6.0, Color32::RED)));
        assert!((a.width() - b.width()).abs() < 2.5, "{a:?} {b:?}");
        assert!(d.width() < a.width());
        for rect in [a, b, d] {
            assert!((rect.center() - centre).length() < 0.01, "centred: {rect:?}");
        }
    }

    #[test]
    fn durations_read_like_the_old_page() {
        assert_eq!(duration(45), "45 s");
        assert_eq!(duration(200), "3 min 20");
        assert_eq!(duration(720), "12 min");
        assert_eq!(duration(3900), "1 h 05");
        assert_eq!(duration(-3), "0 s");
    }

    #[test]
    fn model_names_are_short() {
        assert_eq!(short_model("hf.co/ornith-ai/Ornith-1.5-9B-GGUF:Q5_K_M"), "Ornith-1.5-9B · Q5_K_M");
        assert_eq!(short_model("Ternary-Bonsai-2-27B-PTQ1_0"), "Ternary-Bonsai-2-27B-PTQ1_0");
    }

    #[test]
    fn a_folder_offers_its_name() {
        assert_eq!(folder_name(r#""C:\Dev\MonProjet\""#), "MonProjet");
        assert_eq!(folder_name("C:/Dev/Jeu"), "Jeu");
    }

    #[test]
    fn the_window_place_is_read_back_as_it_was_written() {
        let place = WindowPlace { position: [-1910.0, 40.0], size: [1400.0, 860.0], maximized: true };
        assert_eq!(saved_window(&window_setting(place)), Some(place));
        assert_eq!(saved_window("10,10,200,100,0"), None, "too small to be the window");
        assert_eq!(saved_window("10,10,1400,860"), None);
        assert_eq!(saved_window("a,10,1400,860,0"), None);
    }

    #[test]
    fn labels_for_every_status() {
        for (status, label) in [("queued", "en attente"), ("running", "en cours"), ("done", "fini"), ("failed", "échec"), ("stopped", "arrêté")] {
            assert_eq!(status_label(status), label);
        }
    }
}
