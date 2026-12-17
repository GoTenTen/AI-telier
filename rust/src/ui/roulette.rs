//! The roulette: the session in use in the middle, the others behind it on an
//! arc, smaller and darker, and a row of medallions under them to turn it.
//! The one in the middle is the real session; those behind are drawings of
//! theirs, which answer to nothing but a click that brings them to the front.

use egui::emath::TSTransform;
use egui::{FontId, Pos2, Rect, Stroke, pos2};

use super::*;
use crate::chat::{Item, Piece};

/// Behind the middle, by how far along: how big, how low (a share of the
/// height), how dark. One step further, a session is out of sight.
const SCALE: [f32; 4] = [1.0, 0.74, 0.5, 0.36];
const DROP: [f32; 4] = [0.0, 0.2, 0.48, 0.64];
const DIM: [f32; 4] = [0.0, 0.35, 0.6, 1.0];
/// The narrowest the middle gets, as long as there is room: a session needs its columns.
const MIDDLE_MIN: f32 = 640.0;
const HEAD: f32 = 40.0;
const MEDALS: f32 = 78.0;
const MEDAL_STEP: f32 = 74.0;
const BAR_WIDTH: f32 = 780.0;
/// The last things said shown in a session behind.
const PREVIEW_ITEMS: usize = 10;
/// How often the conversation of a session behind is read again, in seconds.
const PREVIEW_EVERY: f32 = 2.0;

/// Where the roulette is, kept between frames.
#[derive(Default)]
pub(super) struct Roulette {
    /// The session in the middle, and its place in the row when last drawn.
    at: Option<Pane>,
    index: usize,
    /// How far the row still is from its place: it slides back to 0.
    offset: f32,
    /// The player writes to the agent in the middle rather than to its chief.
    direct: bool,
    /// How tall the bar to write in was drawn last time.
    bar: f32,
    /// The whole middle card, as the tests see it.
    middle: Option<Rect>,
}

impl Roulette {
    /// The first session in the middle; a probe can ask for another: ATELIER_PROBE_MIDDLE=2.
    pub(super) fn starting() -> Self {
        Self { index: std::env::var("ATELIER_PROBE_MIDDLE").ok().and_then(|at| at.parse().ok()).unwrap_or(0), ..Default::default() }
    }
}

/// How far session `index` is from the middle, going the shortest way round.
/// Two sessions are side by side: there is no way round.
fn distance(index: usize, middle: usize, offset: f32, count: usize) -> f32 {
    let far = index as f32 - middle as f32 - offset;
    if count <= 2 {
        return far;
    }
    let half = count as f32 / 2.0;
    let turned = (far + half).rem_euclid(count as f32) - half;
    // Right across, at rest, is on the right.
    if turned <= -half + 0.001 { half } else { turned }
}

/// How visible a session is: it fades where it goes from one end to the other.
fn seen(distance: f32, count: usize) -> f32 {
    let far = distance.abs();
    let edge = (3.0 - far).clamp(0.0, 1.0);
    if count <= 2 || (distance > 0.0 && count.is_multiple_of(2)) {
        return edge;
    }
    edge.min(((count as f32 / 2.0 - far) * 2.0).clamp(0.0, 1.0))
}

/// One of the tables above, between two steps.
fn between(table: &[f32; 4], far: f32) -> f32 {
    let far = far.clamp(0.0, 3.0);
    let step = (far as usize).min(2);
    egui::lerp(table[step]..=table[step + 1], far - step as f32)
}

/// Where the middle card goes in the stage.
fn middle_place(stage: Rect) -> Rect {
    let width = (stage.width() * 0.5).max(MIDDLE_MIN.min(stage.width() * 0.86));
    Rect::from_center_size(stage.center(), vec2(width, stage.height()))
}

/// What carries a card drawn in the middle to its place, `distance` away.
fn carried(middle: Rect, stage: Rect, distance: f32) -> TSTransform {
    let far = distance.abs();
    let scale = between(&SCALE, far);
    let room = (stage.width() - middle.width()) / 2.0;
    // The first shows two thirds of the room beside the middle, the second ends by the stage's edge.
    let edge = |share: f32, scale: f32| middle.width() / 2.0 + room * share - middle.width() * scale / 2.0;
    let sideways = between(&[0.0, edge(0.66, SCALE[1]), edge(0.98, SCALE[2]), edge(1.0, SCALE[3])], far) * distance.signum();
    let place = pos2(middle.center().x + sideways - middle.width() * scale / 2.0, middle.top() + middle.height() * between(&DROP, far));
    TSTransform::new(place.to_vec2() - middle.min.to_vec2() * scale, scale)
}

/// The colours of the sub agents' edge, soft, from one side to the other.
fn rainbow(share: f32) -> Color32 {
    const LIGHTS: [(u8, u8, u8); 6] = [(196, 98, 106), (200, 150, 84), (134, 168, 98), (82, 162, 172), (110, 128, 202), (166, 106, 182)];
    let at = share.clamp(0.0, 1.0) * (LIGHTS.len() - 1) as f32;
    let step = (at as usize).min(LIGHTS.len() - 2);
    let light = |n: usize| egui::Rgba::from(Color32::from_rgb(LIGHTS[n].0, LIGHTS[n].1, LIGHTS[n].2));
    Color32::from(egui::lerp(light(step)..=light(step + 1), at - step as f32))
}

/// The program behind a session, as a small drawing: Claude's burst,
/// Antigravity's arch, a chip for the local model, a prompt for a console.
fn logo(painter: &egui::Painter, centre: Pos2, size: f32, kind: &str) {
    let half = size / 2.0;
    let line = |colour| Stroke::new(size * 0.1, colour);
    match kind {
        "claude" => {
            for ray in 0..6 {
                let out = egui::Vec2::angled(ray as f32 * std::f32::consts::PI / 6.0 + 0.1) * half * 0.92;
                painter.line_segment([centre - out, centre + out], line(Color32::from_rgb(217, 119, 87)));
            }
        }
        "antigravity" => {
            let lights = [(76, 141, 246), (88, 184, 120), (239, 182, 67), (230, 95, 80)];
            let point = |t: f32| {
                let t = t.min(1.0);
                centre + vec2((t * 2.0 - 1.0) * half * 0.85, half * 0.75 - (t * std::f32::consts::PI).sin().max(0.0).powf(1.6) * size * 0.8)
            };
            for step in 0..24 {
                let (r, g, b) = lights[step * lights.len() / 24];
                painter.line_segment([point(step as f32 / 24.0), point((step as f32 + 1.2) / 24.0)], Stroke::new(size * 0.15, Color32::from_rgb(r, g, b)));
            }
        }
        "agent" => {
            let green = line(Color32::from_rgb(143, 191, 127));
            painter.rect_stroke(Rect::from_center_size(centre, vec2(size * 0.54, size * 0.54)), size * 0.1, green, egui::StrokeKind::Middle);
            for (along, side) in [(-0.14, -1.0), (0.14, -1.0), (-0.14, 1.0), (0.14, 1.0)] {
                let (near, far) = (side * size * 0.3, side * size * 0.46);
                painter.line_segment([centre + vec2(along * size, near), centre + vec2(along * size, far)], green);
                painter.line_segment([centre + vec2(near, along * size), centre + vec2(far, along * size)], green);
            }
        }
        "blender" => {
            painter.circle_stroke(centre, half * 0.62, Stroke::new(size * 0.16, Color32::from_rgb(234, 146, 62)));
            painter.circle_filled(centre, half * 0.24, Color32::from_rgb(90, 150, 220));
        }
        _ => {
            let ink = line(theme::TEXT());
            painter.line_segment([centre + vec2(-half * 0.6, -half * 0.5), centre + vec2(-half * 0.1, 0.0)], ink);
            painter.line_segment([centre + vec2(-half * 0.1, 0.0), centre + vec2(-half * 0.6, half * 0.5)], ink);
            painter.line_segment([centre + vec2(half * 0.05, half * 0.55), centre + vec2(half * 0.7, half * 0.55)], ink);
        }
    }
}

/// What a card and a medallion say of their session.
struct Face {
    pane: Pane,
    name: String,
    kind: String,
    model: String,
    mark: Mark,
    colour: Color32,
    state: String,
    /// It waits for the player's answer.
    asking: bool,
    /// It answers to a chief: a mission, a sub agent, a local agent.
    led: bool,
}

/// What is open, as the window reads it for one frame.
pub(super) struct Open<'a> {
    pub terminals: &'a [Arc<Terminal>],
    pub agents: &'a [Arc<Agent>],
    pub blender: bool,
}

impl Open<'_> {
    fn terminal(&self, pane: &Pane) -> Option<&Arc<Terminal>> {
        let Pane::Terminal(id) = pane else { return None };
        self.terminals.iter().find(|t| t.id == *id)
    }

    fn agent(&self, pane: &Pane) -> Option<&Arc<Agent>> {
        let Pane::Agent(id) = pane else { return None };
        self.agents.iter().find(|a| a.setup.ident == *id)
    }
}

impl App {
    /// Whether the sessions are shown as a roulette, or side by side.
    pub(super) fn shows_roulette(&self) -> bool {
        self.state["settings"]["layout"] != "grid"
    }

    /// The choice between the two, at the right of the sessions' title.
    pub(super) fn layout_switch(&mut self, ui: &mut egui::Ui, row: Rect) {
        let roulette = self.shows_roulette();
        let mut right = row.right() - 4.0;
        for (label, value, on) in [("Grille", "grid", !roulette), ("Roulette", "roulette", roulette)] {
            let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(12.0), Color32::PLACEHOLDER);
            let place = Rect::from_min_size(pos2(right - galley.size().x - 12.0, row.top()), vec2(galley.size().x + 12.0, row.height()));
            let response = ui.interact(place, egui::Id::new(("layout", value)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, format!("Affichage : {label}")));
            if on {
                ui.painter().rect_filled(place, 6.0, theme::IDLE());
            }
            let ink = if on || response.hovered() { theme::STRONG() } else { theme::WEAK() };
            ui.painter().galley(place.center() - galley.size() / 2.0, galley, ink);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
                self.setting("layout", value);
            }
            right = place.left() - 2.0;
        }
    }

    /// How tall what is written in takes at the bottom: the roulette's bar, or the
    /// tallest of the chats side by side.
    pub(super) fn writing_height(&self) -> f32 {
        if self.bar_to.is_some() {
            return self.roulette.bar;
        }
        let terminals = self.atelier.terminals();
        let chats = terminals.iter().filter(|t| self.shows_chat(t)).filter_map(|t| self.chats.get(&t.id));
        chats.map(|chat| chat.bottom + 10.0).fold(0.0, f32::max)
    }

    /// The card in the middle and its session, as the tests see it.
    pub(super) fn middle_card(&self) -> Option<(Pane, Rect)> {
        Some((self.roulette.at.clone()?, self.roulette.middle?))
    }

    /// Brings a session to the middle, sliding.
    fn turn_to(&mut self, faces: &[Face], index: usize) {
        let Some(face) = faces.get(index) else { return };
        if self.roulette.at.as_ref() != Some(&face.pane) {
            self.roulette.offset = -distance(index, self.roulette.index, self.roulette.offset, faces.len());
            self.roulette.direct = false;
        }
        self.roulette.at = Some(face.pane.clone());
        self.roulette.index = index;
        self.focused = None;
        if let Pane::Terminal(id) = &face.pane {
            self.focused = Some(id.clone());
            if let Some(terminal) = self.atelier.terminals().iter().find(|t| t.id == *id) {
                terminal.acknowledge();
            }
        }
    }

    /// One further, or one back.
    fn turn_by(&mut self, faces: &[Face], by: i32) {
        let count = faces.len() as i32;
        let wanted = self.roulette.index as i32 + by;
        let wanted = if count <= 2 { wanted.clamp(0, count - 1) } else { wanted.rem_euclid(count) };
        self.turn_to(faces, wanted as usize);
    }

    /// Every session, in an order that stays: the free ones, the tasks, the local agents, Blender.
    fn faces(&self, open: &Open) -> Vec<Face> {
        let tasks = self.state["tasks"].as_array().cloned().unwrap_or_default();
        let mut ordered: Vec<&Arc<Terminal>> = open.terminals.iter().collect();
        ordered.sort_by_key(|t| t.spec.task.is_some());
        let name = |pane: &Pane| self.pane_name(pane, open.terminals, open.agents);
        let mut faces: Vec<Face> = ordered.into_iter().map(|terminal| {
            let view = terminal.view();
            let task = terminal.spec.task.as_deref().and_then(|id| tasks.iter().find(|t| t["id"] == id));
            let worked = task.map(|t| &t["worked"]).unwrap_or(&view["worked"]).as_i64().unwrap_or(0);
            let state = if view["alive"] != true {
                "Fermée".to_owned()
            } else if view["asking"] == true {
                "Attend ta réponse".to_owned()
            } else if view["waiting"] == true {
                "A fini".to_owned()
            } else if view["working"] == true {
                format!("Travaille · {}", duration(worked))
            } else {
                "Prête".to_owned()
            };
            let pane = Pane::Terminal(terminal.id.clone());
            Face { name: name(&pane), pane, kind: terminal.spec.kind.clone(), model: view["live_model"].as_str().unwrap_or("").to_owned(),
                   mark: task.map(Mark::of).unwrap_or(Mark::Dot), colour: session_colour(&view), state, asking: view["asking"] == true,
                   led: task.is_some_and(|t| t["super"] == true || t["subagent"] == true) }
        }).collect();
        for agent in open.agents {
            let view = agent.view();
            let status = view["status"].as_str().unwrap_or("");
            let pane = Pane::Agent(agent.setup.ident.clone());
            faces.push(Face { name: name(&pane), pane, kind: "agent".to_owned(), model: "Modèle local".to_owned(), mark: Mark::Dot,
                              colour: status_colour(status), state: capitalised(status_label(status)), asking: false, led: true });
        }
        if open.blender {
            faces.push(Face { pane: Pane::Blender, name: "Blender".to_owned(), kind: "blender".to_owned(), model: String::new(), mark: Mark::Dot,
                              colour: OK, state: String::new(), asking: false, led: true });
        }
        faces
    }

    /// The whole work area as a roulette.
    pub(super) fn show_roulette(&mut self, ui: &mut egui::Ui, open: &Open) {
        let faces = self.faces(open);
        let count = faces.len();
        // Follow the session in the middle wherever it is now; if it closed, the next one takes its place.
        let known = self.roulette.at.as_ref().and_then(|at| faces.iter().position(|f| f.pane == *at));
        if let Some(index) = known {
            self.roulette.index = index;
        } else {
            let focused = self.focused.as_ref().and_then(|id| faces.iter().position(|f| f.pane == Pane::Terminal(id.clone())));
            self.roulette.index = focused.unwrap_or(self.roulette.index).min(count - 1);
            self.roulette.at = Some(faces[self.roulette.index].pane.clone());
            self.roulette.offset = 0.0;
            self.roulette.direct = false;
        }
        if let Some(wanted) = self.reveal.take() {
            let wanted = if let Some(id) = wanted.strip_prefix("t-") { Pane::Terminal(id.to_owned()) } else { Pane::Agent(wanted[2..].to_owned()) };
            if let Some(index) = faces.iter().position(|f| f.pane == wanted) {
                self.turn_to(&faces, index);
            }
        }

        let whole = ui.available_rect_before_wrap();
        ui.allocate_rect(whole, Sense::hover());
        ui.painter().rect_filled(whole.expand(8.0), 0.0, theme::DEEP());
        let medals = if count > 1 && whole.height() > 420.0 { MEDALS } else { 0.0 };
        self.turning(ui, &faces, open, Rect::from_min_max(pos2(whole.left(), whole.bottom() - self.roulette.bar - medals), whole.right_bottom() - vec2(0.0, self.roulette.bar)));
        let to = self.writes_to(&faces, open);
        self.bar_to = to.as_ref().map(|t| t.id.clone());
        let bar = if to.is_some() { self.roulette.bar.clamp(84.0, whole.height() * 0.5) } else { 0.0 };
        let row = Rect::from_min_max(pos2(whole.left(), whole.bottom() - bar - medals), pos2(whole.right(), whole.bottom() - bar));
        let stage = whole.with_max_y(row.top() - 6.0);

        if self.roulette.offset != 0.0 {
            let step = ui.input(|i| i.stable_dt).min(0.05);
            self.roulette.offset *= (-step * 11.0).exp();
            if self.roulette.offset.abs() < 0.004 {
                self.roulette.offset = 0.0;
            }
            ui.ctx().request_repaint();
        }
        let (index, offset) = (self.roulette.index, self.roulette.offset);
        let middle = middle_place(stage);
        self.roulette.middle = Some(middle);

        // The furthest first: each covers those behind it.
        let mut behind: Vec<(usize, f32)> = (0..count).filter(|at| *at != index).map(|at| (at, distance(at, index, offset, count)))
            .filter(|(_, far)| far.abs() < 2.95 && seen(*far, count) > 0.01).collect();
        behind.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        let mut chosen = None;
        for (at, far) in behind {
            if self.behind(ui, &faces[at], open, (middle, stage), (far, seen(far, count))) {
                chosen = Some(at);
            }
        }
        self.middle(ui, &faces[index], open, (middle, stage), -offset);
        if let Some(to) = &to
            && faces[index].pane != Pane::Terminal(to.id.clone()) {
            // Dictated in the bar for another session: the bubble shows over the middle all the same.
            self.voice_bubble(ui, to, middle);
        }
        for (by, label, x) in [(-1, "Session précédente", stage.left() + 22.0), (1, "Session suivante", stage.right() - 22.0)] {
            // Two sessions do not go round; one has nowhere to go.
            let wanted = index as i32 + by;
            let goes = count > 2 || (wanted >= 0 && wanted < count as i32);
            if goes && arrow(ui, pos2(x, stage.center().y), by, label) {
                chosen = Some(wanted.rem_euclid(count as i32) as usize);
            }
        }
        if medals > 0.0 && let Some(at) = self.medals(ui, &faces, row) {
            chosen = Some(at);
        }
        if let Some(to) = to {
            let width = BAR_WIDTH.min(whole.width());
            let place = Rect::from_min_size(pos2(whole.center().x - width / 2.0, whole.bottom() - bar + 2.0), vec2(width, whole.height()));
            if let Some(at) = self.bar(ui, &faces, &to, place) {
                chosen = Some(at);
            }
        }
        if let Some(at) = chosen {
            self.turn_to(&faces, at);
            ui.ctx().request_repaint();
        }
    }

    /// Who the bar writes to: the chief, for an agent who answers to it; else
    /// the session in the middle. None when that one shows its own line.
    fn writes_to(&self, faces: &[Face], open: &Open) -> Option<Arc<Terminal>> {
        if self.state["settings"]["aesthetic"] != "on" {
            return None;
        }
        let face = &faces[self.roulette.index];
        let itself = || open.terminal(&face.pane).filter(|t| t.alive() && self.shows_chat(t)).cloned();
        if face.led && !(self.roulette.direct && itself().is_some()) {
            return self.atelier.chief().or_else(itself);
        }
        itself()
    }

    /// The keys and the wheel that turn it: Ctrl+Tab anywhere, the arrows
    /// alone when nothing is being written, the wheel over the medallions.
    fn turning(&mut self, ui: &mut egui::Ui, faces: &[Face], open: &Open, row: Rect) {
        if !matches!(self.dialog, Dialog::None) || faces.len() < 2 {
            return;
        }
        let drawn = self.writes_to(faces, open).is_some();
        let idle = drawn && ui.memory(|m| m.focused().is_none());
        let over = ui.rect_contains_pointer(row);
        let by = ui.input_mut(|i| {
            // Shift first: without it, the other would take both.
            if i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Tab) {
                return -1;
            }
            if i.consume_key(egui::Modifiers::CTRL, egui::Key::Tab) {
                return 1;
            }
            if idle && i.modifiers.is_none() {
                let by = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) as i32 - i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) as i32;
                if by != 0 {
                    return by;
                }
            }
            if !over {
                return 0;
            }
            i.events.iter().map(|event| match event {
                egui::Event::MouseWheel { delta, .. } if delta.x + delta.y != 0.0 => -(delta.x + delta.y).signum() as i32,
                _ => 0,
            }).sum::<i32>().signum()
        });
        if by != 0 {
            self.turn_by(faces, by);
        }
    }

    /// A session behind: a drawing of it, darker the further it is. True when clicked.
    fn behind(&mut self, ui: &mut egui::Ui, face: &Face, open: &Open, (middle, stage): (Rect, Rect), (far, seen): (f32, f32)) -> bool {
        let carry = carried(middle, stage, far);
        let place = carry.mul_rect(middle).intersect(stage);
        let response = ui.interact(place, egui::Id::new(("behind", format!("{:?}", face.pane))), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Voir {}", face.name)));
        let layer = ui.layer_id();
        let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
        let mut painter = ui.painter().with_clip_rect(carry.inverse().mul_rect(stage).intersect(middle));
        painter.multiply_opacity(seen);
        painter.rect_filled(middle, 12.0, theme::PANEL());
        head(&painter, middle, face, far > 0.0);
        let body = Rect::from_min_max(pos2(middle.left() + 16.0, middle.top() + HEAD + 12.0), middle.max - vec2(16.0, 12.0));
        let inside = painter.with_clip_rect(painter.clip_rect().intersect(body.expand2(vec2(4.0, 11.0))));
        if let Some(terminal) = open.terminal(&face.pane) {
            if self.shows_chat(terminal) {
                self.refresh_chat(ui, terminal, PREVIEW_EVERY);
                let items = self.chats.get(&terminal.id).map(|chat| chat.said()).unwrap_or_default();
                conversation(&inside, body, &items);
            } else {
                let text = inside.layout_no_wrap(terminal.screen_text(), FontId::monospace(13.0), theme::TEXT());
                inside.galley(body.min, text, theme::TEXT());
            }
        } else if let Some(agent) = open.agent(&face.pane) {
            let events = agent.events();
            let lines: Vec<String> = events[events.len().saturating_sub(30)..].iter().map(|e| crate::system::head(&e.text, 200).to_owned()).collect();
            let text = inside.layout(lines.join("\n"), FontId::proportional(12.5), theme::WEAK(), body.width());
            let top = body.top().min(body.bottom() - text.size().y);
            inside.galley(pos2(body.left(), top), text, theme::WEAK());
        } else {
            logo(&inside, body.center(), 90.0, &face.kind);
        }
        let dim = between(&DIM, far.abs()) * if response.hovered() { 0.55 } else { 1.0 };
        painter.rect_filled(middle, 12.0, theme::DEEP().gamma_multiply(dim));
        let edge = if face.asking { WAIT } else if response.hovered() { theme::WEAK() } else { theme::HELD() };
        painter.rect_stroke(middle, 12.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(layer);
            let end = list.next_idx();
            list.transform_range(start, end, carry);
        });
        response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    /// The session in the middle, the real one. While it slides there, only its
    /// picture moves: its size stays, for the program behind to be left alone.
    fn middle(&mut self, ui: &mut egui::Ui, face: &Face, open: &Open, (middle, stage): (Rect, Rect), far: f32) {
        let layer = ui.layer_id();
        let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
        // Nothing behind answers through it.
        ui.interact(middle, egui::Id::new("roulette-middle"), Sense::click_and_drag());
        ui.painter().rect_filled(middle, 12.0, theme::PANEL());
        head(ui.painter(), middle, face, false);
        let title = Rect::from_min_size(middle.min, vec2(middle.width(), HEAD));
        ui.interact(title, egui::Id::new("roulette-title"), Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &face.name));
        let body = Rect::from_min_max(pos2(middle.left() + 8.0, middle.top() + HEAD + 6.0), middle.max - vec2(8.0, 8.0));
        ui.scope_builder(egui::UiBuilder::new().id_salt(("middle", format!("{:?}", face.pane))).max_rect(body), |ui| {
            if let Some(terminal) = open.terminal(&face.pane) {
                self.terminal_panel(ui, terminal);
            } else if let Some(agent) = open.agent(&face.pane) {
                self.agent_panel(ui, agent);
            } else {
                self.blender_panel(ui);
            }
        });
        let edge = if face.asking { WAIT } else { theme::HELD() };
        ui.painter().rect_stroke(middle, 12.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        if far != 0.0 {
            let carry = carried(middle, stage, far);
            ui.ctx().graphics_mut(|g| {
                let list = g.entry(layer);
                let end = list.next_idx();
                list.transform_range(start, end, carry);
            });
        }
    }

    /// The row of medallions: each session's logo and its state, the one in the
    /// middle ringed. The one clicked, if any.
    fn medals(&mut self, ui: &mut egui::Ui, faces: &[Face], row: Rect) -> Option<usize> {
        let (index, offset, count) = (self.roulette.index, self.roulette.offset, faces.len());
        // Closer together when there are many.
        let step = MEDAL_STEP.min((row.width() - 80.0) / count as f32);
        let mut chosen = None;
        let mut order: Vec<(usize, f32)> = (0..count).map(|at| (at, distance(at, index, offset, count))).collect();
        order.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        for (at, far) in order {
            let face = &faces[at];
            let near = (1.0 - far.abs() / 3.0).max(0.0);
            let radius = (16.0 + 13.0 * near).min(step * 0.5 + 6.0);
            let centre = pos2(row.center().x + far * step, row.top() + 34.0 + 16.0 * (1.0 - near));
            let response = ui.interact(Rect::from_center_size(centre, vec2(radius, radius) * 2.0), egui::Id::new(("medal", format!("{:?}", face.pane))), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, at == index, format!("Aller à {}", face.name)));
            let mut painter = ui.painter().with_clip_rect(row.expand(6.0));
            painter.multiply_opacity(if response.hovered() { 1.0 } else { 0.55 + 0.45 * near });
            painter.circle_filled(centre, radius, if response.hovered() { theme::HOVER() } else { theme::CARD() });
            let ring = if face.asking { WAIT } else if at == index { theme::ACCENT() } else { theme::HELD() };
            painter.circle_stroke(centre, radius - 1.0, Stroke::new(if at == index || face.asking { 2.0 } else { 1.0 }, ring));
            logo(&painter, centre, radius * 0.95, &face.kind);
            let dot = centre + vec2(radius, radius) * 0.7;
            painter.circle_filled(dot, 7.5, theme::DEEP());
            painter.extend(face.mark.shapes(dot, 5.0, face.colour));
            let words = if face.state.is_empty() { face.name.clone() } else { format!("{}\n{}", face.name, face.state) };
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(words).clicked() {
                chosen = Some(at);
            }
        }
        chosen
    }

    /// The bar to write in, under it all: the line, then the + for images, who
    /// it goes to, the model, the microphone and the button to send. Once sent,
    /// the session it went to, to bring to the middle and see the answer come.
    fn bar(&mut self, ui: &mut egui::Ui, faces: &[Face], to: &Arc<Terminal>, place: Rect) -> Option<usize> {
        let here = &faces[self.roulette.index];
        let target = faces.iter().position(|f| f.pane == Pane::Terminal(to.id.clone()))?;
        let (own, led, name) = (target == self.roulette.index, faces[target].led, faces[target].name.clone());
        let aim = if own { name.clone() } else { format!("{name} (chef)") };
        let chief = self.atelier.chief();
        // An agent shown as a chat can be written to directly, from its card.
        let chat = self.atelier.terminals().into_iter().find(|t| here.pane == Pane::Terminal(t.id.clone())).filter(|t| self.shows_chat(t));
        let other = if !here.led { None } else if own { chief.as_ref().map(|t| t.id.clone()) } else { chat.map(|t| t.id.clone()) };
        let (mut send, mut turn) = (false, false);
        let drawn = ui.scope_builder(egui::UiBuilder::new().id_salt("roulette-bar").max_rect(place), |ui| {
            egui::Frame::new().fill(theme::CARD()).corner_radius(16.0).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                let room = ui.available_width();
                ui.set_width(room);
                let (shown, cut) = elide_plain(&name, 40);
                let shown = if cut { shown } else { format!("{shown}…") };
                self.waiting_pictures(ui, to);
                let (asked, _) = self.draft_field(ui, to, room, &format!("Écris à {shown}  (Maj+Entrée : à la ligne)"), false);
                send = asked;
                ui.allocate_ui_with_layout(vec2(room, 34.0), Layout::right_to_left(Align::Center), |ui| {
                    send |= self.send_button(ui, to);
                    let (mic, _) = ui.allocate_exact_size(vec2(TOOLS.y, TOOLS.y), Sense::hover());
                    ui.scope_builder(egui::UiBuilder::new().max_rect(mic), |ui| self.microphone_button(ui, to));
                    model_chip(ui, to, &faces[target].model);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let (plus, _) = ui.allocate_exact_size(vec2(TOOLS.y, TOOLS.y), Sense::hover());
                        ui.scope_builder(egui::UiBuilder::new().max_rect(plus), |ui| self.bar_images_menu(ui, to));
                        let (shown, _) = elide_plain(&aim, 34);
                        let text = RichText::new(format!("À : {shown}")).color(theme::TEXT());
                        if other.is_some() {
                            let chip = ui.add(egui::Button::new(text));
                            chip.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Destinataire : {aim}")));
                            turn = chip.on_hover_text(if own { "Écrire plutôt au chef" } else { "Écrire directement à cet agent" }).clicked();
                        } else {
                            let chip = ui.add(egui::Label::new(text).selectable(false));
                            chip.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("Destinataire : {aim}")));
                        }
                    });
                });
            }).response.rect
        }).inner;
        // Writing to an agent is told by a light rainbow round the bar.
        if led {
            theme::ring(ui.painter(), drawn, 16.0, 1.3, |at| rainbow((at.x - drawn.left()) / drawn.width()));
        } else {
            ui.painter().rect_stroke(drawn, 16.0, Stroke::new(1.0, theme::HELD()), egui::StrokeKind::Inside);
        }
        let tall = drawn.height() + 4.0;
        if (self.roulette.bar - tall).abs() > 0.5 {
            self.roulette.bar = tall;
            ui.ctx().request_repaint();
        }
        if turn && let Some(other) = other {
            self.roulette.direct = !own;
            // What is being written goes along.
            self.move_draft(&to.id, &other);
        }
        if !send {
            return None;
        }
        self.send_draft(to);
        (!own).then_some(target)
    }
}

/// A card's head: logo, name and model on one side, what it is doing on the
/// other. Turned round on the right, where the left side is hidden.
fn head(painter: &egui::Painter, card: Rect, face: &Face, turned: bool) {
    let y = card.top() + HEAD / 2.0;
    let (start, end, way) = if turned { (card.right(), card.left(), -1.0) } else { (card.left(), card.right(), 1.0) };
    let (near, far) = if turned { (egui::Align2::RIGHT_CENTER, egui::Align2::LEFT_CENTER) } else { (egui::Align2::LEFT_CENTER, egui::Align2::RIGHT_CENTER) };
    logo(painter, pos2(start + way * 24.0, y), 16.0, &face.kind);
    let (name, _) = elide_plain(&face.name, ((card.width() - 300.0) / 8.0).max(12.0) as usize);
    let named = painter.text(pos2(start + way * 42.0, y), near, name, theme::bold(14.0), theme::STRONG());
    if !face.model.is_empty() {
        let x = if turned { named.left() } else { named.right() };
        painter.text(pos2(x + way * 10.0, y), near, &face.model, FontId::proportional(12.0), theme::WEAK());
    }
    if !face.state.is_empty() {
        let state = painter.text(pos2(end - way * 16.0, y), far, &face.state, FontId::proportional(12.5), face.colour);
        let x = if turned { state.right() } else { state.left() };
        painter.extend(face.mark.shapes(pos2(x - way * 11.0, y), 4.5, face.colour));
    }
    painter.hline(card.x_range(), card.top() + HEAD, Stroke::new(1.0, theme::EDGE()));
}

/// The last things said in a session behind, as its chat shows them, simpler.
fn conversation(painter: &egui::Painter, body: Rect, items: &[Item]) {
    let most = body.width() * 0.8;
    let mut blocks = Vec::new();
    let mut tall = 0.0;
    for item in items.iter().rev().take(PREVIEW_ITEMS) {
        let (text, ink, mine, boxed) = match item {
            Item::Asked(text) => {
                let words: Vec<String> = crate::chat::pieces(text).into_iter().map(|piece| match piece {
                    Piece::Typed(typed) => typed,
                    Piece::Pasted(_) => "Texte collé".to_owned(),
                }).collect();
                (words.join("\n"), theme::TEXT(), true, true)
            }
            Item::Pictures(pictures) => (if pictures.len() > 1 { format!("{} images", pictures.len()) } else { "Image".to_owned() }, theme::WEAK(), true, true),
            Item::Said(text) => (text.replace("**", "").replace('`', ""), theme::TEXT(), false, true),
            Item::Tools(tools) => (tools.summary(), theme::WEAK(), false, false),
            Item::Note(text) => (text.clone(), theme::WEAK(), false, false),
        };
        let galley = painter.layout(crate::system::head(&text, 700).to_owned(), FontId::proportional(14.0), ink, most - 28.0);
        let height = galley.size().y + if boxed { 20.0 } else { 6.0 };
        tall += height + 8.0;
        blocks.push((galley, ink, mine, boxed, height));
        if tall > body.height() {
            break;
        }
    }
    let mut y = body.top().min(body.bottom() - tall);
    for (galley, ink, mine, boxed, height) in blocks.into_iter().rev() {
        let width = galley.size().x + 28.0;
        let left = if mine { body.right() - width } else { body.left() };
        if boxed {
            let fill = if mine { theme::ACCENT().gamma_multiply(0.28) } else { theme::CARD() };
            painter.rect_filled(Rect::from_min_size(pos2(left, y), vec2(width, height)), 14.0, fill);
        }
        painter.galley(pos2(left + if boxed { 14.0 } else { 4.0 }, y + if boxed { 10.0 } else { 3.0 }), galley, ink);
        y += height + 8.0;
    }
}

/// A round button at a side of the stage. True when clicked.
fn arrow(ui: &mut egui::Ui, centre: Pos2, by: i32, label: &str) -> bool {
    let response = ui.interact(Rect::from_center_size(centre, vec2(36.0, 36.0)), egui::Id::new(("turn", by)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    ui.painter().circle(centre, 18.0, if response.hovered() { theme::HOVER() } else { theme::IDLE() }, Stroke::new(1.0, theme::EDGE()));
    let way = by as f32;
    let tip = centre + vec2(3.0 * way, 0.0);
    let ink = Stroke::new(1.8, theme::TEXT());
    ui.painter().line_segment([tip + vec2(-6.0 * way, -6.0), tip], ink);
    ui.painter().line_segment([tip, tip + vec2(-6.0 * way, 6.0)], ink);
    let keys = if by < 0 { "Ctrl+Maj+Tab" } else { "Ctrl+Tab" };
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{label} ({keys})")).clicked()
}

/// The model of the session written to, with its logo. Claude's is a menu: its
/// own commands are typed into it.
fn model_chip(ui: &mut egui::Ui, to: &Arc<Terminal>, model: &str) {
    if to.spec.kind == "claude" {
        let menu = ui.menu_button(RichText::new(if model.is_empty() { "Modèle" } else { model }).color(theme::TEXT()), |ui| {
            for (title, command, options) in [("Modèle", "/model", &CLAUDE_MODELS[1..]), ("Réflexion", "/effort", &CLAUDE_EFFORTS[1..])] {
                ui.label(RichText::new(title).small().color(theme::WEAK()));
                for (value, label) in options {
                    if ui.button(capitalised(label)).clicked() {
                        to.write(format!("{command} {value}\r").into_bytes());
                        ui.close();
                    }
                }
            }
        });
        menu.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Modèle et réflexion"));
    } else {
        ui.label(RichText::new(if model.is_empty() { "Antigravity" } else { model }).color(theme::WEAK()));
    }
    let (place, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    logo(ui.painter(), place.center(), 15.0, &to.spec.kind);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortest_way_round() {
        assert_eq!(distance(0, 0, 0.0, 5), 0.0);
        assert_eq!((1..5).map(|at| distance(at, 0, 0.0, 5)).collect::<Vec<_>>(), [1.0, 2.0, -2.0, -1.0]);
        assert_eq!(distance(0, 4, 0.0, 5), 1.0, "after the last, the first");
        assert_eq!((1..4).map(|at| distance(at, 0, 0.0, 4)).collect::<Vec<_>>(), [1.0, 2.0, -1.0], "right across is on the right");
        assert_eq!(distance(0, 1, 0.0, 2), -1.0, "two are side by side");
        assert_eq!(distance(0, 0, 0.0, 1), 0.0);
    }

    #[test]
    fn every_session_shows_at_rest_up_to_five() {
        for count in 1..=5 {
            for at in 0..count {
                assert_eq!(seen(distance(at, 0, 0.0, count), count), 1.0, "{at} of {count}");
            }
        }
        assert!(seen(2.49, 5) < 0.1, "gone by the time it changes ends");
        assert_eq!(seen(3.0, 9), 0.0);
    }

    #[test]
    fn cards_behind_show_on_their_side_and_stay_in_the_stage() {
        for width in [700.0, 1100.0, 1800.0] {
            let stage = Rect::from_min_size(pos2(250.0, 10.0), vec2(width, 600.0));
            let middle = middle_place(stage);
            assert!(stage.expand(0.1).contains_rect(middle));
            let place = |far: f32| carried(middle, stage, far).mul_rect(middle);
            assert!((place(0.0).min - middle.min).length() < 0.01 && (place(0.0).max - middle.max).length() < 0.01, "in the middle, as it is");
            for side in [-1.0, 1.0] {
                let (first, second) = (place(side), place(2.0 * side));
                let out = |card: Rect| if side > 0.0 { card.right() } else { -card.left() };
                assert!(out(first) > out(middle) + 10.0, "{width}: the first shows");
                assert!(out(second) > out(first) + 5.0, "{width}: the second beyond it");
                assert!(stage.expand(0.1).contains_rect(first) && stage.expand(0.1).contains_rect(second), "{width}: {first:?} {second:?} in {stage:?}");
            }
        }
    }
}
