//! The window: the side panel, the panels of terminals and agents, the dialogs.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui;
use egui::{Align, Color32, Layout, RichText, Sense, vec2};
use serde_json::Value;

use crate::atelier::{AGENT_EFFORTS, Account, Atelier, CLAUDE_EFFORTS, CLAUDE_MODELS, IMAGE_COUNT, Problem, SUPER_LIMITS, image_kind};
use crate::opencode::Agent;
use crate::sounds::{self, Sound};
use crate::terminal::Terminal;
use crate::view;

const PANE_MIN: f32 = 160.0;
const SIDE: f32 = 280.0;
const OK: Color32 = Color32::from_rgb(106, 190, 120);
const RUN: Color32 = Color32::from_rgb(110, 140, 255);
const WAIT: Color32 = Color32::from_rgb(229, 180, 84);
const BAD: Color32 = Color32::from_rgb(230, 110, 100);
const OFF: Color32 = Color32::from_gray(90);
const REQUEST: Color32 = Color32::from_rgb(86, 190, 205);
const BAR_ROWS: usize = 6;
const BAR_GAP: f32 = 6.0;
const BAR_BELOW: f32 = 5.0;
const BOX_GRACE: std::time::Duration = std::time::Duration::from_millis(600);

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

/// Ctrl+C with nothing selected on the screen, seen from the bar: words being written
/// are not to be lost by a slip, and the text field copies them if selected.
fn copying_interrupts(draft: &str) -> bool {
    draft.is_empty()
}

/// What the player is writing in a session's bar.
#[derive(Default)]
struct Draft {
    text: String,
    rows: usize,
}

/// A microphone, in lines.
fn paint_microphone(painter: &egui::Painter, centre: egui::Pos2, colour: Color32) {
    let stroke = egui::Stroke::new(1.6, colour);
    let capsule = egui::Rect::from_center_size(centre - vec2(0.0, 3.0), vec2(7.0, 11.0));
    painter.rect_filled(capsule, 3.5, colour);
    let arc: Vec<egui::Pos2> = (0..=12).map(|step| {
        let angle = std::f32::consts::PI * step as f32 / 12.0;
        centre + vec2(6.5 * angle.cos(), 6.5 * angle.sin() - 2.0)
    }).collect();
    painter.add(egui::Shape::line(arc, stroke));
    painter.line_segment([centre + vec2(0.0, 4.5), centre + vec2(0.0, 8.0)], stroke);
    painter.line_segment([centre + vec2(-3.5, 8.0), centre + vec2(3.5, 8.0)], stroke);
}

/// What one tile of the work area shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Pane {
    Terminal(String),
    Agent(String),
}

/// Lets the tiles draw what the window knows how to draw.
struct Panes<'a> {
    app: &'a mut App,
    terminals: Vec<Arc<Terminal>>,
    agents: Vec<Arc<Agent>>,
}

impl Panes<'_> {
    fn title(&self, pane: &Pane) -> String {
        match pane {
            Pane::Terminal(id) => self.terminals.iter().find(|t| t.id == *id).map(|t| t.spec.title.clone()),
            Pane::Agent(id) => self.agents.iter().find(|a| a.setup.ident == *id)
                .map(|a| if a.setup.title.is_empty() { "Agent local".to_owned() } else { a.setup.title.clone() }),
        }.unwrap_or_default()
    }
}

impl egui_tiles::Behavior<Pane> for Panes<'_> {
    fn pane_ui(&mut self, ui: &mut egui::Ui, _tile: egui_tiles::TileId, pane: &mut Pane) -> egui_tiles::UiResponse {
        // The tab paints its title without naming it for screen readers.
        let title = self.title(pane);
        ui.allocate_response(egui::Vec2::ZERO, Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &title));
        egui::Frame::new().inner_margin(4.0).show(ui, |ui| {
            match pane {
                Pane::Terminal(id) => {
                    if let Some(terminal) = self.terminals.iter().find(|t| t.id == *id).cloned() {
                        self.app.terminal_panel(ui, &terminal);
                    }
                }
                Pane::Agent(id) => {
                    if let Some(agent) = self.agents.iter().find(|a| a.setup.ident == *id).cloned() {
                        self.app.agent_panel(ui, &agent);
                    }
                }
            }
        });
        egui_tiles::UiResponse::None
    }

    fn tab_title_for_pane(&mut self, pane: &Pane) -> egui::WidgetText {
        self.title(pane).into()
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

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Work,
    Projects,
    Model,
    Settings,
}

enum Dialog {
    None,
    NewAgent { project: String, title: String, task: String },
    NewTask { project: String, account: String, task: String, images: Vec<(String, Vec<u8>)> },
    NewMission { project: String, from: String, branches: Vec<(String, String)>, mission: String },
    AddProject { path: String, name: String, named: bool, test: String, roblox: bool },
    OfferGit { path: String, name: String, test: String, roblox: bool },
    AddAccount { name: String, provider: String },
    Text { title: String, text: String },
    Confirm { text: String, yes: Box<dyn FnOnce(&Arc<Atelier>) -> Result<(), String> + Send> },
}

pub struct App {
    atelier: Arc<Atelier>,
    state: Value,
    read_at: Instant,
    tab: Tab,
    dialog: Dialog,
    notice: String,
    focused: Option<String>,
    reveal: Option<String>,
    tree: egui_tiles::Tree<Pane>,
    drafts: std::collections::HashMap<String, Draft>,
    box_seen: std::collections::HashMap<String, Instant>,
    project_view: Value,
    logins_read_at: Option<Instant>,
    watch: sounds::Watch,
    playing: Arc<std::sync::Mutex<Option<Sound>>>,
    dialog_notice: String,
    project_read: Instant,
    waiting: Vec<String>,
    probe: Option<Probe>,
    done_tx: Sender<Result<(), String>>,
    done_rx: Receiver<Result<(), String>>,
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

fn dot(ui: &mut egui::Ui, colour: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, colour);
}

fn bar(ui: &mut egui::Ui, share: f32, colour: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
    ui.painter().rect_filled(rect, 2.0, Color32::from_gray(50));
    let mut filled = rect;
    filled.set_width(rect.width() * share.clamp(0.0, 1.0));
    ui.painter().rect_filled(filled, 2.0, colour);
}

fn meter_title(ui: &mut egui::Ui, title: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(title).small().strong());
}

/// One figure on one line: its name, a bar, its percentage. The bar turns when it gets short.
fn meter(ui: &mut egui::Ui, name: &str, percent: f64, colour: Option<Color32>, hover: &str) {
    let colour = colour.unwrap_or(if percent >= 90.0 { BAD } else if percent >= 70.0 { WAIT } else { OK });
    let response = ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(86.0, 13.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(86.0);
            ui.add(egui::Label::new(RichText::new(name).small()).truncate());
        });
        let width = (ui.available_width() - 38.0).max(10.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, 13.0), Sense::hover());
        let track = egui::Rect::from_center_size(rect.center(), vec2(width, 5.0));
        ui.painter().rect_filled(track, 2.0, Color32::from_gray(50));
        let mut filled = track;
        filled.set_width(track.width() * (percent / 100.0).clamp(0.0, 1.0) as f32);
        ui.painter().rect_filled(filled, 2.0, colour);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(format!("{percent} %")).small()));
    }).response;
    if !hover.is_empty() {
        response.on_hover_text(hover);
    }
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    ui.add_space(6.0);
}

fn wide(ui: &mut egui::Ui, label: &str) -> bool {
    ui.add_sized([ui.available_width(), 26.0], egui::Button::new(label)).clicked()
}

fn pick(ui: &mut egui::Ui, id: &str, value: &str, options: &[(String, String)]) -> Option<String> {
    let shown = options.iter().find(|o| o.0 == value).map(|o| o.1.clone()).unwrap_or_else(|| value.to_owned());
    let mut chosen = None;
    egui::ComboBox::from_id_salt(id).selected_text(shown).width(ui.available_width().min(170.0)).show_ui(ui, |ui| {
        for (key, label) in options {
            if ui.selectable_label(key == value, label).clicked() {
                chosen = Some(key.clone());
            }
        }
    });
    chosen
}

fn owned(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

impl App {
    pub fn new(atelier: Arc<Atelier>, probe: Option<Probe>) -> Self {
        let (done_tx, done_rx) = channel();
        let state = atelier.state();
        let tab = match probe.as_ref().and_then(|p| p.tab.as_deref()) {
            Some("projects") => Tab::Projects,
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
        if probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("shell") {
            let _ = atelier.open_shell();
            let _ = atelier.open_shell();
        }
        Self { atelier, state, read_at: Instant::now(), tab, dialog: Dialog::None, notice: String::new(), focused: None, reveal: None, tree: egui_tiles::Tree::empty("panes"), drafts: Default::default(), box_seen: Default::default(), logins_read_at: None, watch: sounds::Watch::default(), playing: Default::default(), dialog_notice: String::new(),
               project_view: Value::Null, project_read: Instant::now() - std::time::Duration::from_secs(60), waiting: Vec::new(),
               probe, done_tx, done_rx }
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

    /// The branch open in a project's folder, and them all for a list.
    fn branches_of(&self, project: &str) -> (String, Vec<(String, String)>) {
        let Ok(view) = self.atelier.project_branches(Some(project)) else { return (String::new(), Vec::new()) };
        let names = view["branches"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str()).map(|name| (name.to_owned(), name.to_owned())).collect();
        (view["open"].as_str().unwrap_or("").to_owned(), names)
    }

    fn current_project(&self) -> String {
        self.state["project"].as_str().unwrap_or("").to_owned()
    }

    fn side(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("side-footer").show(ui, |ui| self.footer(ui));
        let mut logins_read_at = self.logins_read_at;
        let kind = self.state["model"]["kind"].as_str().unwrap_or("off").to_owned();
        ui.horizontal(|ui| {
            ui.heading("Ai-telier");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                dot(ui, match kind.as_str() { "none" => BAD, "starting" => WAIT, "off" => OFF, _ => OK });
            });
        });
        let current = self.current_project();
        let path = self.state["project_list"].as_array().into_iter().flatten()
            .find(|p| p["name"] == current.as_str()).and_then(|p| p["path"].as_str()).unwrap_or("Ajoute un dossier dans Projets").to_owned();
        let label = if current.is_empty() { "Aucun projet".to_owned() } else { current.clone() };
        if ui.add_sized([ui.available_width(), 26.0], egui::Button::new(RichText::new(label).strong())).clicked() {
            self.tab = Tab::Projects;
        }
        ui.add(egui::Label::new(RichText::new(path).small().weak()).truncate());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let waiting = self.waiting.len();
            let work = if waiting > 0 { format!("Travail ({waiting})") } else { "Travail".to_owned() };
            for (tab, label) in [(Tab::Work, work), (Tab::Projects, "Projets".to_owned()), (Tab::Model, "Modèle".to_owned()), (Tab::Settings, "Paramètres".to_owned())] {
                if ui.selectable_label(self.tab == tab, label).clicked() {
                    self.tab = tab;
                    logins_read_at = None;
                }
            }
        });
        self.logins_read_at = logins_read_at;
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            match self.tab {
                Tab::Work => self.work_tab(ui),
                Tab::Projects => self.projects_tab(ui),
                Tab::Model => self.model_tab(ui),
                Tab::Settings => self.settings_tab(ui),
            }
        });
    }

    fn work_tab(&mut self, ui: &mut egui::Ui) {
        let settings = self.state["settings"].clone();
        let ctx = ui.ctx().clone();
        card(ui, |ui| {
            ui.strong("Sessions d'IA");
            let accounts = self.account_options();
            let chosen = settings["account"].as_str().unwrap_or("claude").to_owned();
            ui.horizontal(|ui| {
                ui.label("Compte");
                if let Some(value) = pick(ui, "account", &chosen, &accounts) {
                    self.setting("account", &value);
                }
            });
            if chosen.starts_with("claude") {
                ui.horizontal(|ui| {
                    ui.label("Modèle");
                    if let Some(value) = pick(ui, "claude_model", settings["claude_model"].as_str().unwrap_or(""), &owned(&CLAUDE_MODELS)) {
                        self.setting("claude_model", &value);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Effort");
                    if let Some(value) = pick(ui, "claude_effort", settings["claude_effort"].as_str().unwrap_or(""), &owned(&CLAUDE_EFFORTS)) {
                        self.setting("claude_effort", &value);
                    }
                });
            }
            if chosen == "antigravity" {
                self.agy_pickers(ui, &settings, "session");
            }
            if wide(ui, "Nouvelle tâche") {
                self.dialog = Dialog::NewTask { project: self.current_project(), account: chosen.clone(), task: String::new(), images: Vec::new() };
            }
            if wide(ui, "Session libre") {
                match self.atelier.open_free_session(&chosen) {
                    Ok(terminal) => self.reveal_terminal(&terminal.id),
                    Err(problem) => self.notice = problem.to_string(),
                }
            }
            if wide(ui, "Ajouter un compte") {
                self.dialog = Dialog::AddAccount { name: String::new(), provider: "claude".to_owned() };
            }
            let selected = self.atelier.accounts().into_iter().find(|a| a.id == chosen && a.home.is_some());
            if let Some(account) = selected {
                let name = account.name.clone();
                if wide(ui, &format!("Retirer le compte {name}")) {
                    let ident = account.id.clone();
                    self.dialog = Dialog::Confirm {
                        text: format!("Retirer le compte « {name} » et son dossier de connexion ?"),
                        yes: Box::new(move |atelier| atelier.remove_account(&ident).map_err(|p| p.to_string())),
                    };
                }
            }
        });
        card(ui, |ui| {
            ui.strong("Super agents");
            ui.weak("Antigravity sur une mission, dans sa propre branche. Le calcul se fait chez Google.");
            self.agy_pickers(ui, &settings, "super");
            let limits: Vec<(String, String)> = SUPER_LIMITS.iter().map(|limit| (limit.to_string(), limit.to_string())).collect();
            ui.horizontal(|ui| {
                ui.label("À la fois, au plus");
                if let Some(value) = pick(ui, "super_limit", settings["super_limit"].as_str().unwrap_or("2"), &limits) {
                    self.setting("super_limit", &value);
                }
            });
            ui.weak(format!("En cours : {} / {}", self.atelier.supers_running(), self.atelier.super_limit()));
            let chiefs: Vec<(String, String)> = self.atelier.chief_candidates().iter().map(|t| (t.id.clone(), t.spec.title.clone())).collect();
            if chiefs.is_empty() {
                ui.colored_label(WAIT, "Pas de chef : ouvre une session Claude");
            } else {
                let current = self.state["chief_id"].as_str().unwrap_or("").to_owned();
                ui.horizontal(|ui| {
                    ui.label("Chef");
                    if let Some(id) = pick(ui, "chief", &current, &chiefs) {
                        self.atelier.choose_chief(&id);
                        self.read_state();
                    }
                });
            }
            let requests = self.state["requests"].as_u64().unwrap_or(0);
            if requests > 0 {
                ui.colored_label(sound_colour(Sound::Request), format!("{requests} demande(s) en attente du chef"));
            }
            if wide(ui, "Nouvelle mission") {
                let project = self.current_project();
                let (from, branches) = self.branches_of(&project);
                self.dialog = Dialog::NewMission { project, from, branches, mission: String::new() };
            }
        });
        card(ui, |ui| {
            ui.strong("Agents locaux");
            ui.weak("Gratuits, sur ta carte graphique. Les tâches s'en servent d'elles-mêmes.");
            let efforts: Vec<(String, String)> = AGENT_EFFORTS.iter().map(|(k, l, m)| ((*k).to_owned(), format!("{l} ({m} min)"))).collect();
            ui.horizontal(|ui| {
                ui.label("Effort");
                if let Some(value) = pick(ui, "agent_effort", settings["agent_effort"].as_str().unwrap_or("medium"), &efforts) {
                    self.setting("agent_effort", &value);
                }
            });
            if wide(ui, "Nouvel agent") {
                self.dialog = Dialog::NewAgent { project: self.current_project(), title: String::new(), task: String::new() };
            }
        });
        card(ui, |ui| self.sessions(ui, &ctx));
    }

    fn sessions(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.strong("En cours");
        let terminals = self.state["terminals"].as_array().cloned().unwrap_or_default();
        let by_id = |id: &Value| terminals.iter().find(|t| t["id"] == *id);
        let mut empty = true;
        for task in self.state["tasks"].as_array().cloned().unwrap_or_default() {
            empty = false;
            let terminal = by_id(&task["terminal"]);
            let (colour, tag) = match terminal {
                Some(t) if t["asking"] == true => (sound_colour(Sound::Blocked), "t'attend".to_owned()),
                Some(t) if t["waiting"] == true => (sound_colour(Sound::Done), "a fini".to_owned()),
                Some(t) if t["working"] == true => (RUN, "travaille".to_owned()),
                Some(_) => (OK, match task["commits"].as_i64().unwrap_or(0) {
                    0 => "ouverte".to_owned(),
                    1 => "1 commit".to_owned(),
                    n => format!("{n} commits"),
                }),
                None => (OFF, "en pause".to_owned()),
            };
            let tag = format!("{tag} · {}", duration(task["worked"].as_i64().unwrap_or(0)));
            let name = format!("{}{}", if task["super"] == true { "★ " } else { "" }, task["title"].as_str().unwrap_or(""));
            if self.row(ui, colour, &name, &tag) {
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
        }
        for terminal in terminals.iter().filter(|t| t["task"].is_null()) {
            empty = false;
            let colour = session_colour(&terminal);
            let tag = duration(terminal["worked"].as_i64().unwrap_or(0));
            if self.row(ui, colour, terminal["title"].as_str().unwrap_or(""), &tag) {
                self.reveal_terminal(terminal["id"].as_str().unwrap_or(""));
            }
        }
        for agent in self.state["agents"].as_array().cloned().unwrap_or_default() {
            empty = false;
            let status = agent["status"].as_str().unwrap_or("");
            let name = format!("{}{}", if agent["parent"].is_null() { "" } else { "↳ " }, agent["title"].as_str().unwrap_or(""));
            let tag = format!("{} · {}", status_label(status), duration(agent["elapsed"].as_i64().unwrap_or(0)));
            if self.row(ui, status_colour(status), &name, &tag) {
                self.reveal = Some(format!("a-{}", agent["id"].as_str().unwrap_or("")));
            }
        }
        if empty {
            ui.weak("Rien pour l'instant.");
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
    }

    fn row(&self, ui: &mut egui::Ui, colour: Color32, name: &str, tag: &str) -> bool {
        let response = ui.horizontal(|ui| {
            dot(ui, colour);
            ui.add(egui::Label::new(name).truncate().sense(Sense::click())).clicked()
                | ui.add(egui::Label::new(RichText::new(tag).small().weak()).sense(Sense::click())).clicked()
        });
        response.inner
    }

    pub fn show_terminal(&mut self, id: &str) {
        self.reveal_terminal(id);
    }

    fn reveal_terminal(&mut self, id: &str) {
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
        if !current.is_empty() && self.project_read.elapsed().as_secs() >= 3 {
            self.project_read = Instant::now();
            if let Ok(view) = self.atelier.project_view(&current) {
                self.project_view = view;
            }
        }
        let view = self.project_view.clone();
        let test = self.state["project_list"].as_array().into_iter().flatten()
            .find(|p| p["name"] == current.as_str()).and_then(|p| p["test"].as_str()).unwrap_or("").to_owned();
        let ctx = ui.ctx().clone();
        if !current.is_empty() {
            card(ui, |ui| {
                ui.strong(&current);
                ui.add(egui::Label::new(RichText::new(view["path"].as_str().unwrap_or("")).small().weak()).truncate());
                let changes = view["changes"].as_i64().unwrap_or(0);
                let branch = view["branch"].as_str().unwrap_or("…");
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
                if !test.is_empty() && ui.add_enabled(tests["state"] != "running", egui::Button::new("Tester")).clicked() {
                    if let Err(problem) = self.atelier.run_project_tests(&current) {
                        self.notice = problem.to_string();
                    }
                    self.project_read = Instant::now() - std::time::Duration::from_secs(60);
                }
                let mut trusted = self.atelier.config()["projects"][current.as_str()]["trust_missions"] == true;
                let hint = "Chaque super agent travaille dans sa propre copie du projet, sur sa branche. Sans cette case, Antigravity demande s'il peut faire confiance à cette copie. Ses règles ne changent pas : push, merge et les autres commandes passent toujours par le chef.";
                if ui.checkbox(&mut trusted, "Super agents : faire confiance à leur copie").on_hover_text(hint).changed()
                    && let Err(problem) = self.atelier.set_project_trust(&current, trusted) {
                    self.notice = problem.to_string();
                }
                if view["roblox"] == true {
                    let rojo = &view["rojo"];
                    let (running, ours) = (rojo["running"] == true, rojo["ours"] == true);
                    ui.horizontal(|ui| {
                        dot(ui, if running { OK } else { OFF });
                        ui.label(format!("Rojo : {}", if !running { "arrêté" } else if ours { "en marche" } else { "lancé ailleurs" }));
                        if (!running || ours) && ui.button(if running { "Arrêter" } else { "Lancer" }).clicked() {
                            if running {
                                self.atelier.projects.stop_rojo(&current);
                            } else if let Err(problem) = self.atelier.start_rojo(&current) {
                                self.notice = problem.to_string();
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
        card(ui, |ui| {
            ui.strong("Tous les projets");
            for project in self.state["project_list"].as_array().cloned().unwrap_or_default() {
                let name = project["name"].as_str().unwrap_or("").to_owned();
                ui.horizontal(|ui| {
                    if ui.selectable_label(name == current, &name).clicked() && name != current {
                        self.setting("project", &name);
                        self.project_read = Instant::now() - std::time::Duration::from_secs(60);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Retirer").clicked() {
                            let target = name.clone();
                            self.dialog = Dialog::Confirm {
                                text: format!("Retirer « {name} » de l'Ai-telier ? Son dossier n'est pas touché."),
                                yes: Box::new(move |atelier| atelier.remove_project(&target).map_err(|p| p.to_string())),
                            };
                        }
                    });
                });
            }
            if wide(ui, "Ajouter un dossier") {
                self.dialog = Dialog::AddProject { path: String::new(), name: String::new(), named: false, test: String::new(), roblox: false };
            }
        });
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
        ui.horizontal(|ui| {
            ui.label("Modèle");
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
            ui.horizontal(|ui| {
                ui.label("Effort");
                if let Some(id) = pick(ui, &format!("{place}-agy-effort"), &current, &efforts) {
                    self.setting("agy_model", &id);
                }
            });
        }
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui) {
        // While the tab is open, a login finished in a panel shows by itself.
        if self.logins_read_at.is_none_or(|at| at.elapsed().as_secs() >= 15) {
            self.logins_read_at = Some(Instant::now());
            let atelier = self.atelier.clone();
            std::thread::spawn(move || atelier.refresh_logins());
        }
        card(ui, |ui| {
            ui.strong("Comptes");
            ui.weak("La connexion se fait sur la page du service : l'Ai-telier ne voit jamais ton mot de passe.");
        });
        for (account, login) in self.atelier.logins() {
            card(ui, |ui| {
                ui.strong(&account.name);
                if account.provider == "antigravity" {
                    ui.weak("Un seul compte Google à la fois sur ce PC. Pour en changer : déconnecte-toi, puis reconnecte-toi avec l'autre.");
                    let update = self.atelier.agy_update_state();
                    if update["running"] == true {
                        ui.add_enabled(false, egui::Button::new("Mise à jour d'Antigravity…").min_size(egui::vec2(ui.available_width(), 0.0)));
                    } else {
                        if wide(ui, "Mettre à jour Antigravity") {
                            self.atelier.update_antigravity();
                        }
                        if let Some(said) = update["said"].as_str().filter(|s| !s.is_empty()) {
                            let said = if said.contains("already on the latest") { "Antigravity est déjà à jour." } else { said };
                            let colour = if update["ok"] == true { OK } else { egui::Color32::from_rgb(230, 120, 100) };
                            ui.add(egui::Label::new(RichText::new(said).color(colour).small()).wrap());
                        }
                    }
                } else if account.home.is_some() {
                    ui.weak("Compte Claude");
                }
                match login["connected"].as_bool() {
                    None => { ui.weak("Vérification…"); }
                    Some(false) => { ui.weak("Pas connecté"); }
                    Some(true) => {
                        let email = login["email"].as_str().unwrap_or("");
                        ui.add(egui::Label::new(RichText::new(if email.is_empty() { "Connecté".to_owned() } else { format!("Connecté : {email}") }).color(OK)).truncate());
                    }
                }
                if login["connected"] == true {
                    if wide(ui, &format!("Se déconnecter de {}", account.name)) {
                        let warning = if account.home.is_some() { String::new() } else if account.provider == "claude" {
                            " Claude Code sera déconnecté partout sur ce PC, aussi hors de l'Ai-telier.".to_owned()
                        } else {
                            " Antigravity sera déconnecté partout sur ce PC, aussi hors de l'Ai-telier.".to_owned()
                        };
                        let ident = account.id.clone();
                        self.dialog = Dialog::Confirm {
                            text: format!("Te déconnecter de {} ?{warning}", account.name),
                            yes: Box::new(move |atelier| atelier.logout(&ident).map_err(|p| p.to_string())),
                        };
                    }
                } else if login["connected"] == false && wide(ui, &format!("Se connecter à {}", account.name)) {
                    match self.atelier.open_login(&account.id) {
                        Ok(terminal) => self.reveal_terminal(&terminal.id),
                        Err(problem) => self.notice = problem.to_string(),
                    }
                }
                if account.home.is_some() && wide(ui, &format!("Retirer {}", account.name)) {
                    let (ident, name) = (account.id.clone(), account.name.clone());
                    self.dialog = Dialog::Confirm {
                        text: format!("Retirer le compte « {name} » et son dossier de connexion ?"),
                        yes: Box::new(move |atelier| atelier.remove_account(&ident).map_err(|p| p.to_string())),
                    };
                }
            });
        }
        if wide(ui, "Ajouter un compte") {
            self.dialog = Dialog::AddAccount { name: String::new(), provider: "claude".to_owned() };
        }
        ui.add_space(6.0);
        card(ui, |ui| {
            ui.strong("Sons");
            let playing = *self.playing.lock().unwrap();
            for (number, sound) in sounds::ORDER.iter().enumerate() {
                let name = RichText::new(format!("{}. {}", number + 1, sound.name())).strong();
                ui.horizontal(|ui| {
                    dot(ui, sound_colour(*sound));
                    ui.label(if playing == Some(*sound) { name.color(RUN) } else { name });
                });
                ui.weak(sound.meaning());
            }
            let mut volume: f32 = self.state["settings"]["sound_volume"].as_str().and_then(|v| v.parse().ok()).unwrap_or(100.0);
            ui.add_space(4.0);
            let slider = ui.horizontal(|ui| {
                ui.label("Volume");
                ui.add(egui::Slider::new(&mut volume, 0.0..=100.0).step_by(5.0).suffix(" %"))
            }).inner;
            if slider.changed() {
                let value = (volume.round() as u8).to_string();
                self.setting("sound_volume", &value);
                self.state["settings"]["sound_volume"] = Value::String(value);
            }
            // Hear it when letting go, not at each step of the way.
            if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                self.atelier.play_sound(Sound::Done);
            }
            if ui.add_enabled(playing.is_none(), egui::Button::new("Écouter les sons").min_size(vec2(ui.available_width(), 26.0))).clicked() {
                self.play_all_sounds(ui.ctx());
            }
        });
    }

    fn model_tab(&mut self, ui: &mut egui::Ui) {
        let model = self.state["model"].clone();
        let kind = model["kind"].as_str().unwrap_or("off").to_owned();
        card(ui, |ui| {
            ui.strong("Modèle local");
            ui.label(short_model(model["model"].as_str().unwrap_or("…")));
            ui.weak(model["note"].as_str().unwrap_or(""));
            let running = kind == "llama.cpp" || kind == "ollama";
            let label = if running { "Arrêter le modèle" } else if kind == "starting" { "Démarrage…" } else { "Lancer le modèle" };
            if ui.add_enabled(kind != "starting", egui::Button::new(label).min_size(vec2(ui.available_width(), 26.0))).clicked() {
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
        ui.add_space(4.0);
        egui::CollapsingHeader::new(RichText::new("Consommation").small().strong()).default_open(true).show(ui, |ui| self.meters(ui));
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            if ui.button("Terminal").clicked() {
                match self.atelier.open_shell() {
                    Ok(terminal) => self.reveal_terminal(&terminal.id),
                    Err(problem) => self.notice = problem.to_string(),
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(RichText::new("Arrêter").color(BAD)).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
        ui.add_space(4.0);
    }

    /// What is used, by whom: the plans first, then this PC.
    fn meters(&mut self, ui: &mut egui::Ui) {
        if let Some(limits) = self.state["usage"]["limits"].as_array().cloned() {
            let plan = self.state["account"]["plan"].as_str().unwrap_or("").to_owned();
            meter_title(ui, &format!("Claude {plan}"));
            for limit in &limits {
                let resets = limit["resets"].as_str().unwrap_or("");
                let hover = if resets.is_empty() { String::new() } else { format!("Repart {resets}") };
                meter(ui, limit["name"].as_str().unwrap_or(""), limit["percent"].as_f64().unwrap_or(0.0), None, &hover);
            }
        }
        let usage = self.state["agy_usage"].as_array().cloned().unwrap_or_default();
        // Claude and GPT through Antigravity: nothing to say until they are used.
        let shown: Vec<&Value> = usage.iter().filter(|l| l["group"] != "Claude/GPT" || l["used"].as_f64().unwrap_or(0.0) > 0.0).collect();
        if !shown.is_empty() {
            meter_title(ui, "Antigravity");
            // The short window first, in each group.
            let mut groups: Vec<&str> = Vec::new();
            for limit in &shown {
                let group = limit["group"].as_str().unwrap_or("");
                if !groups.contains(&group) {
                    groups.push(group);
                }
            }
            for group in groups {
                for wanted in [true, false] {
                    for limit in shown.iter().filter(|l| l["group"] == group && (l["window"] == "5 h") == wanted) {
                        let name = format!("{group} {}", limit["window"].as_str().unwrap_or(""));
                        let hover = format!("Repart le {}", limit["resets"].as_str().unwrap_or(""));
                        meter(ui, &name, limit["used"].as_f64().unwrap_or(0.0), None, &hover);
                    }
                }
            }
        }
        let load = self.state["processor"].as_f64();
        let gpu = self.state["gpu"].clone();
        if load.is_some() || !gpu.is_null() {
            meter_title(ui, "Ce PC");
        }
        if let Some(load) = load {
            meter(ui, "Processeur", load, Some(RUN), "");
        }
        if !gpu.is_null() {
            let (used, total) = (gpu["used"].as_f64().unwrap_or(0.0), gpu["total"].as_f64().unwrap_or(1.0));
            meter(ui, "Carte", (100.0 * used / total).round(), Some(RUN), &format!("{:.1} / {:.0} Go", used / 1024.0, total / 1024.0));
        }
        if !usage.is_empty() || !self.state["usage"].is_null() {
            ui.add_space(2.0);
            if ui.small_button("Actualiser").clicked() {
                self.atelier.refresh_usage();
            }
        }
    }

    fn panels(&mut self, ui: &mut egui::Ui) {
        let terminals = self.atelier.terminals();
        let agents = self.atelier.agents();
        self.sync_panes(&terminals, &agents);
        let count = terminals.len() + agents.len();
        if count == 0 {
            ui.centered_and_justified(|ui| {
                ui.weak("Rien d'ouvert pour l'instant.\n\n« Nouvelle tâche » : une IA sur une tâche, dans sa copie et sa branche.\n« Session libre » : une IA chef d'orchestre.\n« Nouvelle mission » : un super agent Antigravity, sur une mission.
« Nouvel agent » : un agent local, gratuit, pour une petite tâche.");
            });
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

    /// Takes away the tiles of what closed, and finds a place for what opened,
    /// leaving the layout the player made as it is.
    fn sync_panes(&mut self, terminals: &[Arc<Terminal>], agents: &[Arc<Agent>]) {
        let open: Vec<Pane> = terminals.iter().map(|t| Pane::Terminal(t.id.clone()))
            .chain(agents.iter().map(|a| Pane::Agent(a.setup.ident.clone()))).collect();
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

    /// Where each session on show sits, as the tests see it.
    pub fn pane_places(&self) -> Vec<(Pane, egui::Rect)> {
        self.tree.active_tiles().into_iter().filter_map(|tile| {
            Some((self.tree.tiles.get_pane(&tile)?.clone(), self.tree.tiles.rect(tile)?))
        }).collect()
    }

    fn terminal_panel(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        let view = terminal.view();
        let colour = session_colour(&view);
        let task_id = terminal.spec.task.clone();
        let task = task_id.as_ref().and_then(|id| self.state["tasks"].as_array().and_then(|tasks| tasks.iter().find(|t| t["id"] == id.as_str())).cloned());
        ui.horizontal_wrapped(|ui| {
            dot(ui, colour);
            let worked = task.as_ref().map(|t| t["worked"].as_i64().unwrap_or(0)).unwrap_or_else(|| view["worked"].as_i64().unwrap_or(0));
            ui.small(duration(worked));
            let live = view["live_model"].as_str().unwrap_or("");
            if !live.is_empty() {
                ui.small(live);
            }
            if terminal.spec.kind == "claude" {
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
            if let Some(task) = &task {
                let ident = task["id"].as_str().unwrap_or("").to_owned();
                ui.small(task["branch"].as_str().unwrap_or(""));
                if ui.small_button("Changements").clicked() {
                    let tx_text = self.atelier.task_diff(&ident).unwrap_or_else(|p| p.to_string());
                    self.dialog = Dialog::Text { title: "Changements de la tâche".to_owned(), text: tx_text };
                }
                let tests = &task["tests"];
                let state = tests["state"].as_str().unwrap_or("");
                if ui.add_enabled(state != "running", egui::Button::new("Tester").small()).clicked() {
                    if let Err(problem) = self.atelier.run_task_tests(&ident) {
                        self.notice = problem.to_string();
                    }
                    self.read_state();
                }
                if !state.is_empty() {
                    let summary = tests["summary"].as_str().unwrap_or("");
                    let (text, colour) = match state {
                        "running" => ("tests en cours…", RUN),
                        "passed" => (if summary.is_empty() { "tests ok" } else { summary }, OK),
                        _ => (if summary.is_empty() { "tests en échec" } else { summary }, BAD),
                    };
                    if ui.add(egui::Label::new(RichText::new(text).small().color(colour)).sense(Sense::click())).clicked() {
                        let text = self.atelier.task_tests_output(&ident).unwrap_or_default();
                        self.dialog = Dialog::Text { title: "Tests de la tâche".to_owned(), text };
                    }
                }
                if ui.small_button("Pause").clicked() {
                    self.atelier.close_terminal(&terminal.id);
                    self.read_state();
                    return;
                }
                if ui.add(egui::Button::new(RichText::new("Supprimer").color(BAD)).small()).clicked() {
                    let target = ident.clone();
                    self.dialog = Dialog::Confirm {
                        text: "Supprimer cette tâche, sa copie et sa branche ? Son travail est perdu s'il n'a pas été fusionné.".to_owned(),
                        yes: Box::new(move |atelier| atelier.discard_task(&target).map_err(|p| p.to_string())),
                    };
                }
            } else if ui.small_button("Fermer").clicked() {
                self.atelier.close_terminal(&terminal.id);
                self.read_state();
            }
        });
        // Claude Code and Antigravity draw their own input line: when they show it, it
        // gives way to the bar. When they show a menu instead, or cannot be read, the
        // screen is whole and the keyboard goes to it: no words can go anywhere but there.
        let reads_a_box = view["alive"] == true && matches!(terminal.spec.kind.as_str(), "claude" | "antigravity");
        if reads_a_box && terminal.prompt_box().is_some() {
            self.box_seen.insert(terminal.id.clone(), Instant::now());
        }
        // A program repainting has no box for an instant.
        let with_bar = reads_a_box && self.box_seen.get(&terminal.id).is_some_and(|seen| seen.elapsed() < BOX_GRACE);
        let bar_id = egui::Id::new(("bar", &terminal.id));
        let rows = self.drafts.get(&terminal.id).map_or(1, |draft| draft.rows).clamp(1, BAR_ROWS);
        let row_height = ui.text_style_height(&egui::TextStyle::Body);
        let bar_height = rows as f32 * row_height + 18.0;
        let reserved = if with_bar { bar_height + BAR_GAP + BAR_BELOW } else { 0.0 };
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let drawn = egui::Rect::from_min_max(rect.min, rect.max - vec2(0.0, reserved));
        ui.painter().rect_filled(drawn, 4.0, view::BACKGROUND);
        let in_use = self.focused.as_deref() == Some(&terminal.id) && matches!(self.dialog, Dialog::None);
        let edge = if in_use { RUN } else { Color32::from_gray(60) };
        ui.painter().rect_stroke(drawn, 4.0, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        if view::screen(ui, terminal, rect, reserved, in_use && !with_bar) {
            self.focused = Some(terminal.id.clone());
            terminal.acknowledge();
        }
        if with_bar {
            // With its input line hidden, the session has only this one to write in.
            if in_use && !ui.memory(|memory| memory.has_focus(bar_id)) {
                ui.memory_mut(|memory| memory.request_focus(bar_id));
            }
            let place = egui::Rect::from_min_size(egui::pos2(rect.left(), rect.bottom() - bar_height - BAR_BELOW), vec2(rect.width(), bar_height));
            self.input_bar(ui, terminal, bar_id, place);
        }
        if view["alive"] == false {
            ui.painter().text(rect.right_bottom() - vec2(8.0, 8.0), egui::Align2::RIGHT_BOTTOM, "[terminal fermé]",
                              egui::FontId::proportional(12.0), Color32::GRAY);
        }
    }

    /// What the player writes to a session: the + for images, the text, the microphone.
    fn input_bar(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>, id: egui::Id, place: egui::Rect) {
        let writing = ui.memory(|memory| memory.has_focus(id));
        // All of it says it takes text, not only the words: a click anywhere writes there.
        let area = ui.interact(place, id.with("area"), Sense::click()).on_hover_cursor(egui::CursorIcon::Text);
        if area.clicked() {
            ui.memory_mut(|memory| memory.request_focus(id));
            self.focused = Some(terminal.id.clone());
        }
        let edge = if writing { RUN } else if area.hovered() { Color32::from_gray(120) } else { Color32::from_gray(70) };
        let fill = if area.hovered() && !writing { Color32::from_gray(50) } else { Color32::from_gray(44) };
        ui.painter().rect(place, 16.0, fill, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        // Taken before the text field sees it: there, Enter alone would start a new line.
        let dictating = self.atelier.dictation_stage(&terminal.id).is_some();
        if writing && !dictating && ui.input_mut(|input| input.modifiers.is_none() && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            let draft = self.drafts.remove(&terminal.id).unwrap_or_default();
            self.atelier.send_text(terminal, &draft.text);
        }
        if writing {
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
            self.keys_for_the_session(ui, terminal);
        }
        // Placed by hand: a centred row would let the growing text push the buttons down.
        let middle = place.center().y;
        let plus = egui::Rect::from_center_size(egui::pos2(place.left() + 22.0, middle), vec2(28.0, 28.0));
        let microphone = egui::Rect::from_center_size(egui::pos2(place.right() - 22.0, middle), vec2(28.0, 28.0));
        let text = egui::Rect::from_min_max(egui::pos2(plus.right() + 6.0, place.top() + 7.0), egui::pos2(microphone.left() - 6.0, place.bottom() - 7.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(plus), |ui| self.bar_images_menu(ui, terminal));
        let preview = self.atelier.dictation_preview(&terminal.id);
        let draft = self.drafts.entry(terminal.id.clone()).or_default();
        // The words as they come: only the final text is the player's to send. Same
        // field all along, or the keyboard would lose its place when they appear.
        let mut seen = if preview.is_empty() {
            None
        } else if draft.text.is_empty() {
            Some(preview)
        } else {
            Some(format!("{} {preview}", draft.text))
        };
        let colour = seen.as_ref().map(|_| Color32::from_gray(170));
        let shown = ui.scope_builder(egui::UiBuilder::new().max_rect(text), |ui| {
            egui::ScrollArea::vertical().id_salt(("bar-scroll", &terminal.id)).auto_shrink([false, false]).show(ui, |ui| {
                let mut field = egui::TextEdit::multiline(seen.as_mut().unwrap_or(&mut draft.text));
                if let Some(colour) = colour {
                    field = field.text_color(colour);
                }
                field
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .desired_width(ui.available_width())
                    .desired_rows(1)
                    .lock_focus(true)
                    .return_key(Some(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter)))
                    .hint_text("Écris ou dicte ici. Entrée envoie, Maj+Entrée va à la ligne.")
                    .show(ui)
            }).inner
        }).inner;
        draft.rows = shown.galley.rows.len();
        if shown.response.has_focus() {
            self.focused = Some(terminal.id.clone());
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(microphone), |ui| self.microphone_button(ui, terminal));
    }

    fn bar_images_menu(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        ui.spacing_mut().button_padding = egui::Vec2::ZERO;
        ui.style_mut().visuals.button_frame = false;
        ui.centered_and_justified(|ui| self.bar_plus(ui, terminal));
    }

    fn bar_plus(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        let plus = RichText::new("+").size(22.0).color(Color32::from_gray(220));
        let menu = ui.menu_button(plus, |ui| {
            ui.style_mut().visuals.button_frame = true;
            ui.spacing_mut().button_padding = vec2(6.0, 3.0);
            if ui.button("Coller une image").clicked() {
                match (self.atelier.clipboard)().image {
                    Some(image) => self.attach_image(terminal, &image),
                    None => self.notice = NO_IMAGE.to_owned(),
                }
                self.focused = Some(terminal.id.clone());
                ui.close();
            }
            if ui.button("Choisir une image…").clicked() {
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
        let (place, response) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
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
                ui.painter().circle_filled(place.center(), 14.0, BAD);
                // The voice, in five bars.
                for (band, level) in self.atelier.dictation_spectrum(&terminal.id).iter().enumerate() {
                    let x = place.center().x + (band as f32 - 2.0) * 4.0;
                    let half = 1.5 + level * 7.5;
                    ui.painter().line_segment([egui::pos2(x, place.center().y - half), egui::pos2(x, place.center().y + half)], egui::Stroke::new(2.4, Color32::WHITE));
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
            }
            None if blocked.is_some() => {
                let grey = Color32::from_gray(110);
                paint_microphone(ui.painter(), place.center(), grey);
                ui.painter().line_segment([place.center() + vec2(-9.0, -9.0), place.center() + vec2(9.0, 9.0)], egui::Stroke::new(2.0, BAD));
            }
            None => {
                if hovered {
                    ui.painter().circle_filled(place.center(), 14.0, Color32::from_gray(70));
                }
                paint_microphone(ui.painter(), place.center(), Color32::from_gray(220));
            }
        }
        let hint = blocked.clone().unwrap_or_else(|| "Clique, parle, puis reclique : le texte arrive ici, à toi de le relire et de l'envoyer.".to_owned());
        let clicked = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked();
        if clicked && stage != Some("writing") && blocked.is_none() {
            if let Err(problem) = self.atelier.toggle_dictation(terminal) {
                self.notice = problem.to_string();
            }
            self.focused = Some(terminal.id.clone());
        }
    }

    /// With its input line hidden, what still only makes sense in the session itself.
    fn keys_for_the_session(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) {
        // Escape stops what it is doing, Shift+Tab changes its mode, as at its own line.
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            terminal.write(b"\x1b".to_vec());
        }
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab)) {
            terminal.write(b"\x1b[Z".to_vec());
        }
        // Ctrl+C: what is selected on the screen is copied, or with nothing to copy anywhere, it interrupts.
        if ui.input(|input| input.events.iter().any(|event| matches!(event, egui::Event::Copy))) {
            let selected = {
                let mut term = terminal.term.lock();
                let text = term.selection_to_string().filter(|text| !text.is_empty());
                if text.is_some() {
                    term.selection = None;
                }
                text
            };
            match selected {
                Some(text) => ui.ctx().copy_text(text),
                None if copying_interrupts(&self.draft(&terminal.id)) => terminal.write(vec![0x03]),
                None => {}
            }
        }
    }

    /// What Whisper wrote, into the bar of the session it was meant for.
    fn take_dictated(&mut self, ctx: &egui::Context) {
        let Some((id, text)) = self.atelier.take_dictated() else { return };
        let draft = self.drafts.entry(id.clone()).or_default();
        if !draft.text.is_empty() && !draft.text.ends_with([' ', '\n']) {
            draft.text.push(' ');
        }
        draft.text.push_str(&text);
        if self.focused.as_deref() == Some(&id) && matches!(self.dialog, Dialog::None) {
            ctx.memory_mut(|memory| memory.request_focus(egui::Id::new(("bar", &id))));
        }
    }

    /// What is written in a session's bar, as the tests see it.
    pub fn draft(&self, terminal: &str) -> String {
        self.drafts.get(terminal).map(|draft| draft.text.clone()).unwrap_or_default()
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
            if ui.small_button("Changements").clicked() {
                let text = self.atelier.agent_diff(&ident).unwrap_or_else(|p| p.to_string());
                self.dialog = Dialog::Text { title: "Changements".to_owned(), text };
            }
            if ui.small_button("Arrêter").clicked() {
                let working = agent.clone();
                std::thread::spawn(move || working.stop());
            }
            if ui.add(egui::Button::new(RichText::new("Supprimer").color(BAD)).small()).clicked() {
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
                    "tool" => ("→ ", Color32::from_rgb(150, 180, 255)),
                    "result" => ("  ", Color32::GRAY),
                    "help" => ("", WAIT),
                    "status" => ("", Color32::WHITE),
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
        egui::Modal::new(egui::Id::new("dialog")).show(ctx, |ui| {
            ui.set_width(620.0);
            match &mut dialog {
                Dialog::None => {}
                Dialog::NewAgent { project, title, task } => {
                    ui.heading("Nouvel agent");
                    ui.weak("Une tâche précise et petite marche mieux qu'une grande tâche floue.");
                    if let Some(value) = pick(ui, "agent-project", project, &projects) {
                        *project = value;
                    }
                    ui.add(egui::TextEdit::singleline(title).char_limit(60).hint_text("Titre (facultatif) : ce qu'on verra sur sa colonne").desired_width(f32::INFINITY));
                    ui.add(egui::TextEdit::multiline(task).desired_rows(9).desired_width(f32::INFINITY).hint_text("Ce que l'agent doit faire, les fichiers concernés, comment savoir que c'est réussi…"));
                    ui.horizontal(|ui| {
                        if ui.button("Annuler").clicked() {
                            keep = false;
                        }
                        if ui.button("Lancer").clicked() {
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
                    ui.label("Images (facultatif) : glisse-les dans la fenêtre, ou :");
                    ui.horizontal(|ui| {
                        if ui.button("Choisir…").clicked()
                            && let Some(files) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_files() {
                            add_images(images, &files, &mut self.notice);
                        }
                        if ui.button("Coller").clicked() {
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
                            if ui.small_button("×").clicked() {
                                gone = Some(index);
                            }
                        });
                    }
                    if let Some(index) = gone {
                        images.remove(index);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Annuler").clicked() {
                            keep = false;
                        }
                        if ui.button("Lancer").clicked() {
                            let (task, project, account) = (task.clone(), project.clone(), account.clone());
                            let raw: Vec<Vec<u8>> = images.iter().map(|i| i.1.clone()).collect();
                            self.in_background(ctx, move |atelier| {
                                atelier.start_task(&task, Some(&project), raw, Some(&account)).map(|_| ()).map_err(|p| p.to_string())
                            });
                            keep = false;
                        }
                    });
                }
                Dialog::NewMission { project, from, branches, mission } => {
                    ui.heading("Nouvelle mission");
                    ui.weak("Un super agent s'en charge dans sa propre copie du projet, sur sa propre branche, et te rend un seul compte rendu. Il modifie sa copie et lance les tests seul ; pour le reste, il demande au chef.");
                    if let Some(value) = pick(ui, "mission-project", project, &projects) {
                        *project = value;
                        (*from, *branches) = self.branches_of(project);
                    }
                    ui.horizontal(|ui| {
                        ui.label("Partir de la branche");
                        if let Some(value) = pick(ui, "mission-branch", from, branches) {
                            *from = value;
                        }
                    });
                    ui.weak("Il ne verra que cette branche, et ne pourra pas en changer.");
                    ui.add(egui::TextEdit::multiline(mission).desired_rows(9).desired_width(f32::INFINITY).hint_text("La fiche de mission : le but, les fichiers, ce qu'il ne faut pas toucher."));
                    ui.horizontal(|ui| {
                        if ui.button("Annuler").clicked() {
                            keep = false;
                        }
                        if ui.button("Lancer").clicked() {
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
                    ui.horizontal(|ui| {
                        ui.label("Dossier");
                        let edited = ui.add(egui::TextEdit::singleline(path).hint_text(r"C:\Dev\MonProjet").desired_width(440.0)).changed();
                        let mut picked = false;
                        if ui.button("Choisir…").clicked()
                            && let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            *path = folder.to_string_lossy().into_owned();
                            picked = true;
                        }
                        if (edited || picked) && !*named {
                            *name = folder_name(path);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Nom");
                        if ui.add(egui::TextEdit::singleline(name).char_limit(40)).changed() {
                            *named = !name.is_empty();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Commande de test (facultatif)");
                        ui.add(egui::TextEdit::singleline(test).hint_text("bash ./tools/test.sh"));
                    });
                    ui.checkbox(roblox, "Projet Roblox (Rojo et Studio)");
                    let mut next = None;
                    ui.horizontal(|ui| {
                        if ui.button("Annuler").clicked() {
                            keep = false;
                        }
                        if ui.button("Ajouter").clicked() {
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
                        if ui.button("Non").clicked() {
                            keep = false;
                        }
                        if ui.button("Oui, le préparer").clicked() {
                            if let Err(problem) = self.atelier.add_project(name, path, test, *roblox, true) {
                                self.notice = problem.to_string();
                            }
                            keep = false;
                        }
                    });
                }
                Dialog::AddAccount { name, provider } => {
                    ui.heading("Ajouter un compte");
                    ui.horizontal(|ui| {
                        ui.label("Quel compte ?");
                        for (value, label) in [("claude", "Claude"), ("antigravity", "Google (Antigravity)")] {
                            if ui.selectable_label(provider == value, label).clicked() {
                                *provider = value.to_owned();
                            }
                        }
                    });
                    if provider == "claude" {
                        ui.label("Ceci crée un compte Claude. Tu t'y connecteras sur le site de Claude, depuis l'onglet Paramètres : l'Ai-telier ne voit jamais ton mot de passe.");
                        ui.horizontal(|ui| {
                            ui.label("Nom");
                            ui.text_edit_singleline(name);
                        });
                    } else {
                        ui.label("Antigravity ne connaît qu'un seul compte Google à la fois sur une même session Windows : il n'y a rien à créer ici.");
                        ui.label("Pour changer de compte : Paramètres, Se déconnecter, puis Se connecter avec l'autre.");
                        ui.label("Pour deux comptes en même temps : un sur ce PC, l'autre sur ton laptop.");
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Annuler").clicked() {
                            keep = false;
                        }
                        if provider == "claude" && ui.button("Créer le compte Claude").clicked() {
                            match self.atelier.add_account(name, provider) {
                                Ok(_) => keep = false,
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
                    if ui.button("Fermer").clicked() {
                        keep = false;
                    }
                }
                Dialog::Confirm { text, .. } => {
                    ui.label(text.as_str());
                    ui.horizontal(|ui| {
                        if ui.button("Annuler").clicked() {
                            keep = false;
                        }
                        if ui.button("Oui").clicked() {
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
        if keep {
            self.dialog = dialog;
        } else {
            self.notice.clear();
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
            if fresh {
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

    fn attach_image(&mut self, terminal: &Terminal, raw: &[u8]) {
        if let Err(problem) = self.atelier.attach_image(terminal, raw) {
            self.notice = problem.to_string();
        }
    }

    /// Ctrl+V or a right click. Any text was already pasted, as in any terminal.
    fn paste_image(&mut self) {
        if !view::take_paste() {
            return;
        }
        if let Some(terminal) = self.focused_terminal() {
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
        let target = self.focused_terminal().or(if terminals.len() == 1 { terminals.first().cloned() } else { None });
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
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.atelier.shutdown();
    }
}

impl App {
    /// What happens between frames: news from the background, the title, the probe's picture.
    pub fn tick(&mut self, ctx: &egui::Context) {
        self.take_picture(ctx);
        self.paste_image();
        self.drop_images(ctx);
        self.take_dictated(ctx);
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
    }

    /// One frame of the window.
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::left("side").exact_size(SIDE).show(ui, |ui| self.side(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            if !self.notice.is_empty() && matches!(self.dialog, Dialog::None) {
                ui.horizontal(|ui| {
                    ui.colored_label(BAD, &self.notice);
                    if ui.small_button("×").clicked() {
                        self.notice.clear();
                    }
                });
            }
            self.panels(ui);
        });
        self.dialogs(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn ctrl_c_interrupts_only_with_nothing_being_written() {
        assert!(copying_interrupts(""));
        assert!(!copying_interrupts("des mots"));
    }

    #[test]
    fn labels_for_every_status() {
        for (status, label) in [("queued", "en attente"), ("running", "en cours"), ("done", "fini"), ("failed", "échec"), ("stopped", "arrêté")] {
            assert_eq!(status_label(status), label);
        }
    }
}
