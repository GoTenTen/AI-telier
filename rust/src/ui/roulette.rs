//! The roulette: the session in use in the middle, the others behind it on an
//! arc, smaller and darker, and a row of medallions under them to turn it.
//! The one in the middle is the real session; those behind are drawings of
//! theirs, which answer to nothing but a click that brings them to the front.

use egui::emath::TSTransform;
use egui::{FontId, Pos2, Rect, Stroke, pos2};

use super::progress::progress_line;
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
/// The same as a band of glass: two lines.
const BAND: f32 = 56.0;
const MEDALS: f32 = 78.0;
const MEDAL_STEP: f32 = 74.0;
const BAR_WIDTH: f32 = 780.0;
/// Between two cards side by side, and the narrowest one gets when there is room.
const GAP: f32 = 12.0;
const SIDE_MIN: f32 = 320.0;
/// The last things said shown in a session behind.
const PREVIEW_ITEMS: usize = 10;
/// How often the conversation of a session behind is read again, in seconds.
const PREVIEW_EVERY: f32 = 2.0;

/// Where the roulette is, kept between frames.
#[derive(Default)]
pub(super) struct Roulette {
    /// The height of the glass a chat being drawn goes under, 0 without.
    pub band: f32,
    /// The session in the middle, and its place in the row when last drawn.
    at: Option<Pane>,
    index: usize,
    /// How far the row still is from its place: it slides back to 0.
    offset: f32,
    /// The player chose to write to the chief of the agent in the middle, rather
    /// than to the agent itself.
    to_chief: bool,
    /// Whether a bar to write in was drawn last time, and how tall.
    bar_drawn: bool,
    bar: f32,
    /// The whole middle card, as the tests see it.
    middle: Option<Rect>,
    /// A session kept beside the middle one while the others turn, and its card.
    aside: Option<Pane>,
    aside_card: Option<Rect>,
    /// The player works in the one beside: the bar writes there.
    on_aside: bool,
    /// The middle one's share of the width, when there are two.
    share: f32,
    /// The chat that goes on under the controls, and how much of it they cover.
    covered: Option<(String, f32)>,
    /// A probe's session to put beside, by its place.
    probe_aside: Option<usize>,
}

impl Roulette {
    /// The first session in the middle; a probe can ask for another: ATELIER_PROBE_MIDDLE=2.
    pub(super) fn starting() -> Self {
        let asked = |name: &str| std::env::var(name).ok().and_then(|at| at.parse().ok());
        Self { index: asked("ATELIER_PROBE_MIDDLE").unwrap_or(0), probe_aside: asked("ATELIER_PROBE_ASIDE"), share: 0.5, ..Default::default() }
    }
}

impl Roulette {
    /// Puts a session in the middle, at once.
    pub(super) fn go_to(&mut self, pane: Pane) {
        (self.at, self.offset) = (Some(pane), 0.0);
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

/// Two cards side by side in the stage, the first with its share of the width.
fn side_by_side(stage: Rect, share: f32) -> (Rect, Rect) {
    let room = (stage.width() - GAP).max(2.0);
    let least = SIDE_MIN.min(room / 2.0);
    let first = (room * share).clamp(least, room - least);
    (stage.with_max_x(stage.left() + first), stage.with_min_x(stage.left() + first + GAP))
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

/// The program behind a session, as a small drawing: Claude's burst,
/// Antigravity's arch, a chip for the local model, a prompt for a console.
pub(super) fn logo(painter: &egui::Painter, centre: Pos2, size: f32, kind: &str) {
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
pub(super) struct Face {
    pub pane: Pane,
    pub name: String,
    pub kind: String,
    pub model: String,
    pub mark: Mark,
    pub sign: Sign,
    pub colour: Color32,
    pub state: String,
    /// It waits for the player's answer.
    pub asking: bool,
    /// It answers to a chief: a mission, a sub agent, a local agent.
    pub led: bool,
    /// How its edge shows its state.
    pub life: Life,
    /// How far it is, and whether it goes on now.
    pub steps: Option<crate::steps::Steps>,
    pub worked: i64,
    pub working: bool,
}

/// What a session's edge shows: nothing, its work, a wait for the player, or its end.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Life {
    Calm,
    Working,
    Asking,
    /// Just finished: how far the flash has gone, from 0 to 1.
    Done(f32),
}

/// One slow breath of a session that works, and the flash of one that finishes, in seconds.
const BREATH: f64 = 3.2;
const FLASH: f64 = 1.6;

/// A session's edge: it breathes while it works, stays lit while it waits for the
/// player, and flashes once when it finishes. `time` is 0 with nothing moving.
pub(super) fn living_state(painter: &egui::Painter, rect: Rect, radius: f32, life: Life, time: f64) {
    let (colour, lit) = match life {
        Life::Calm => return,
        Life::Working if time == 0.0 => (theme::ACCENT(), 0.45),
        Life::Working => (theme::ACCENT(), 0.12 + 0.88 * (0.5 - 0.5 * (time / BREATH * std::f64::consts::TAU).cos()) as f32),
        Life::Asking => (WAIT, 0.85),
        Life::Done(along) => (OK, (along / 0.2).min(1.0) * (1.0 - ((along - 0.2) / 0.8).max(0.0)).powf(1.5)),
    };
    painter.rect_stroke(rect, radius, Stroke::new(1.6, colour.gamma_multiply(lit)), egui::StrokeKind::Inside);
    if theme::is_plain() {
        return;
    }
    // A glow around it, lighter and lighter.
    const RINGS: i32 = 7;
    for ring in 0..RINGS {
        let far = (ring as f32 + 0.5) / RINGS as f32;
        let out = 1.4 * ring as f32;
        painter.rect_stroke(rect.expand(out), radius + out, Stroke::new(1.5, colour.gamma_multiply(lit * 0.34 * (1.0 - far) * (1.0 - far))), egui::StrokeKind::Outside);
    }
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
    /// What a session's edge shows now, from its state as the window reads it.
    pub(super) fn life_of(&mut self, ctx: &egui::Context, id: &str, view: &Value) -> Life {
        // To see each in a probe's picture, one for each session: ATELIER_PROBE_LIFE=working,asking,done.
        let asked = self.probe.as_ref().and_then(|_| std::env::var("ATELIER_PROBE_LIFE").ok());
        let at = self.atelier.terminals().iter().position(|t| t.id == id).unwrap_or(0);
        let life = match asked.as_deref().and_then(|all| all.split(',').nth(at)) {
            Some("working") => Life::Working,
            Some("asking") => Life::Asking,
            Some("done") => Life::Done(0.3),
            _ => self.life_now(ctx, id, view),
        };
        self.lives.insert(id.to_owned(), life);
        life
    }

    fn life_now(&mut self, ctx: &egui::Context, id: &str, view: &Value) -> Life {
        let finished = view["alive"] == true && view["asking"] != true && view["waiting"] == true;
        let moving = self.moving();
        let clock = Clock::of(ctx);
        let now = clock.time;
        if !finished {
            self.finished_at.remove(id);
        } else if !self.finished_at.contains_key(id) {
            // Behind another window it stays at its brightest, to be seen on the way back.
            self.finished_at.insert(id.to_owned(), if clock.front { now } else { now - 0.2 * FLASH });
        }
        if view["alive"] != true {
            return Life::Calm;
        }
        if view["asking"] == true {
            return Life::Asking;
        }
        if let Some(at) = self.finished_at.get(id) {
            let along = ((now - at) / FLASH) as f32;
            if !moving || along >= 1.0 {
                return Life::Calm;
            }
            clock.again(ctx, std::time::Duration::ZERO);
            return Life::Done(along);
        }
        if view["working"] == true { Life::Working } else { Life::Calm }
    }

    /// Whether the sessions are shown as a roulette, or side by side.
    pub(super) fn shows_roulette(&self) -> bool {
        self.state["settings"]["layout"] != "grid"
    }

    /// One session at a time: a grid has no room beside a mock-up.
    pub(super) fn one_by_one(&self) -> bool {
        self.shows_roulette() || self.mockup.is_some()
    }

    /// The choice between the team and the two ways to show its sessions, over the sessions, at the right.
    pub(super) fn layout_switch(&mut self, ui: &mut egui::Ui, row: Rect) {
        const SIZE: f32 = 13.5;
        let roulette = self.shows_roulette();
        let mut right = row.right() - 2.0;
        let mut places = Rect::NOTHING;
        let under = ui.painter().add(egui::Shape::Noop);
        for (label, value, on) in [("Grille", "grid", !self.team && !roulette), ("Roulette", "roulette", !self.team && roulette), ("Équipe", "team", self.team)] {
            let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(SIZE), Color32::PLACEHOLDER);
            let place = Rect::from_min_size(pos2(right - galley.size().x - SIZE, row.top()), vec2(galley.size().x + SIZE, row.height()));
            let response = ui.interact(place, egui::Id::new(("layout", value)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, format!("Affichage : {label}")));
            places = places.union(place);
            if on {
                ui.painter().rect_filled(place.shrink2(vec2(0.0, 1.0)), if theme::is_glass() { 14.0 } else { 5.0 }, if theme::is_glass() { theme::STRONG().gamma_multiply(0.16) } else { theme::HELD() });
            }
            let ink = if on || response.hovered() { theme::STRONG() } else { theme::WEAK() };
            ui.painter().galley(place.center() - galley.size() / 2.0, galley, ink);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
                self.team = value == "team";
                if !self.team {
                    self.setting("layout", value);
                }
            }
            right = place.left() - 2.0;
        }
        // One box round both: one choice of them.
        let places = places.expand2(vec2(2.0, 1.0));
        ui.painter().set(under, if theme::is_glass() { glass::shape(places, 16.0, theme::CARD(), 0.4, 1.0) } else { egui::Shape::rect_filled(places, 7.0, theme::IDLE()) });
    }

    /// How tall what is written in takes at the bottom: the roulette's bar, or the
    /// tallest of the chats side by side.
    pub(super) fn writing_height(&self) -> f32 {
        if self.bar_to.is_some() {
            let asked = self.bar_to.as_ref().and_then(|id| self.chats.get(id)).filter(|chat| chat.asked.waits);
            return self.roulette.bar + asked.map_or(0.0, |chat| chat.asked.tall);
        }
        let terminals = self.atelier.terminals();
        let chats = terminals.iter().filter(|t| self.shows_chat(t)).filter_map(|t| self.chats.get(&t.id));
        chats.map(|chat| chat.bottom + 10.0).fold(0.0, f32::max)
    }

    /// The card in the middle and its session, as the tests see it.
    pub(super) fn middle_card(&self) -> Option<(Pane, Rect)> {
        Some((self.roulette.at.clone()?, self.roulette.middle?))
    }

    /// The card beside it, when there is one.
    pub(super) fn aside_card(&self) -> Option<(Pane, Rect)> {
        Some((self.roulette.aside.clone()?, self.roulette.aside_card?))
    }

    /// The player goes to one of the two cards side by side.
    fn work_in(&mut self, pane: &Pane, on_aside: bool) {
        if self.roulette.on_aside != on_aside {
            self.roulette.on_aside = on_aside;
            self.roulette.to_chief = false;
        }
        self.focused = None;
        if let Pane::Terminal(id) = pane {
            self.focused = Some(id.clone());
            if let Some(terminal) = self.atelier.terminals().iter().find(|t| t.id == *id) {
                terminal.acknowledge();
            }
        }
    }

    /// Brings a session to the middle, sliding.
    fn turn_to(&mut self, faces: &[Face], index: usize) {
        let Some(face) = faces.get(index) else { return };
        if self.roulette.at.as_ref() != Some(&face.pane) {
            self.roulette.offset = -distance(index, self.roulette.index, self.roulette.offset, faces.len());
            self.roulette.to_chief = false;
        }
        self.roulette.at = Some(face.pane.clone());
        self.roulette.index = index;
        self.work_in(&face.pane, false);
    }

    /// One further, or one back.
    fn turn_by(&mut self, faces: &[Face], by: i32) {
        let count = faces.len() as i32;
        let wanted = self.roulette.index as i32 + by;
        let wanted = if count <= 2 { wanted.clamp(0, count - 1) } else { wanted.rem_euclid(count) };
        self.turn_to(faces, wanted as usize);
    }

    /// Every session, in an order that stays: the free ones, the tasks, the local agents, Blender.
    pub(super) fn faces(&mut self, ctx: &egui::Context, open: &Open) -> Vec<Face> {
        let tasks = self.state["tasks"].as_array().cloned().unwrap_or_default();
        let mut ordered: Vec<&Arc<Terminal>> = open.terminals.iter().collect();
        ordered.sort_by_key(|t| t.spec.task.is_some());
        let lives: Vec<Life> = ordered.iter().map(|t| self.life_of(ctx, &t.id, &t.view())).collect();
        let name = |pane: &Pane| self.pane_name(pane, open.terminals, open.agents);
        let mut faces: Vec<Face> = ordered.into_iter().zip(lives).map(|(terminal, life)| {
            let view = terminal.view();
            let task = terminal.spec.task.as_deref().and_then(|id| tasks.iter().find(|t| t["id"] == id));
            let worked = task.map(|t| &t["worked"]).unwrap_or(&view["worked"]).as_i64().unwrap_or(0);
            let sign = self.session_sign(&view);
            let state = if view["alive"] != true {
                "Fermée".to_owned()
            } else if sign == Sign::Asks {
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
                   mark: task.map(Mark::of).unwrap_or(Mark::Dot), sign, colour: if sign == Sign::Asks { WAIT } else { session_colour(&view) }, state, asking: view["asking"] == true,
                   led: task.is_some_and(|t| t["super"] == true || t["subagent"] == true), life,
                   steps: self.steps_of(&view), worked, working: life == Life::Working }
        }).collect();
        for agent in open.agents {
            let view = agent.view();
            let status = view["status"].as_str().unwrap_or("");
            let pane = Pane::Agent(agent.setup.ident.clone());
            faces.push(Face { name: name(&pane), pane, kind: "agent".to_owned(), model: "Modèle local".to_owned(), mark: Mark::Dot, sign: status_sign(status),
                              colour: status_colour(status), state: capitalised(status_label(status)), asking: false, led: true,
                              life: if status == "running" { Life::Working } else { Life::Calm }, steps: None, worked: 0, working: false });
        }
        if open.blender {
            faces.push(Face { pane: Pane::Blender, name: "Blender".to_owned(), kind: "blender".to_owned(), model: String::new(), mark: Mark::Dot, sign: Sign::Ready,
                              colour: OK, state: String::new(), asking: false, led: true, life: Life::Calm, steps: None, worked: 0, working: false });
        }
        faces
    }

    /// The whole work area as a roulette.
    pub(super) fn show_roulette(&mut self, ui: &mut egui::Ui, open: &Open) {
        let mut faces = self.faces(ui.ctx(), open);
        if let Some(at) = self.roulette.probe_aside
            && let Some(face) = faces.get(at) {
            self.roulette.aside = Some(face.pane.clone());
            self.roulette.probe_aside = None;
        }
        // The one kept beside is out of the row; gone, or alone, there is no one beside.
        let beside = self.roulette.aside.as_ref().and_then(|aside| faces.iter().position(|f| f.pane == *aside)).filter(|_| faces.len() > 1);
        let aside = beside.map(|at| faces.remove(at));
        if aside.is_none() {
            (self.roulette.aside, self.roulette.aside_card, self.roulette.on_aside) = (None, None, false);
        }
        let aside = aside.as_ref();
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
            self.roulette.to_chief = false;
        }
        if let Some(wanted) = self.reveal.take() {
            let wanted = if let Some(id) = wanted.strip_prefix("t-") { Pane::Terminal(id.to_owned()) } else { Pane::Agent(wanted[2..].to_owned()) };
            if let Some(index) = faces.iter().position(|f| f.pane == wanted) {
                self.turn_to(&faces, index);
            } else if aside.is_some_and(|f| f.pane == wanted) {
                self.work_in(&wanted, true);
            }
        }

        let whole = ui.available_rect_before_wrap();
        ui.allocate_rect(whole, Sense::hover());
        let glass = self.finish() == Finish::Glass;
        // How far the middle card goes under the controls, sliding from one to the other.
        let over = glass && aside.is_none() && self.goes_under(&faces[self.roulette.index], open);
        let under = theme::spring(ui.ctx(), egui::Id::new("roulette-under"), over, theme::lasts(0.25));
        let floor = whole.bottom();
        let whole = whole.with_max_y(floor - 12.0 * under);
        // Even one session has its icon; with glass, the button that puts it under or above is beside it.
        let medals = if whole.height() > 420.0 { MEDALS } else { 0.0 };
        self.turning(ui, &faces, under, Rect::from_min_max(pos2(whole.left(), whole.bottom() - self.roulette.bar - medals), whole.right_bottom() - vec2(0.0, self.roulette.bar)));
        // Blender is looked at, not written to: beside it, the bar is for the other.
        let here = match aside {
            Some(aside) if aside.pane != Pane::Blender && (self.roulette.on_aside || faces[self.roulette.index].pane == Pane::Blender) => aside,
            _ => &faces[self.roulette.index],
        };
        let to = self.writes_to(here, open);
        self.bar_to = to.as_ref().map(|t| t.id.clone());
        self.roulette.bar_drawn = to.is_some();
        let bar = if to.is_some() { self.roulette.bar.clamp(84.0, whole.height() * 0.5) } else { 0.0 };
        let row = Rect::from_min_max(pos2(whole.left(), whole.bottom() - bar - medals), pos2(whole.right(), whole.bottom() - bar));
        let stage = whole.with_max_y(egui::lerp(row.top() - 6.0..=floor, under));
        self.roulette.covered = match &faces[self.roulette.index].pane {
            Pane::Terminal(id) if under > 0.0 => Some((id.clone(), stage.bottom() - row.top() + 6.0)),
            _ => None,
        };

        if self.roulette.offset != 0.0 {
            let step = ui.input(|i| i.stable_dt).min(0.05);
            self.roulette.offset *= (-step * 11.0).exp();
            if self.roulette.offset.abs() < 0.004 || theme::is_plain() {
                self.roulette.offset = 0.0;
            }
            ui.ctx().request_repaint();
        }
        let (index, offset) = (self.roulette.index, self.roulette.offset);
        let (stage, second) = match aside {
            Some(_) => {
                let (first, second) = side_by_side(stage, self.roulette.share);
                (first, Some(second))
            }
            None => (stage, None),
        };
        // Beside a mock-up there is no room for the others either.
        let alone = second.is_some() || self.mockup.is_some();
        let middle = if alone { stage } else { middle_place(stage) };
        self.roulette.middle = Some(middle);

        // The furthest first: each covers those behind it.
        // Side by side, the two cards take all the room: the others are only medallions.
        let mut behind: Vec<(usize, f32)> = (0..count).filter(|at| *at != index && !alone).map(|at| (at, distance(at, index, offset, count)))
            .filter(|(_, far)| far.abs() < 2.95 && seen(*far, count) > 0.01).collect();
        behind.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        let mut chosen = None;
        for (at, far) in behind {
            if self.behind(ui, &faces[at], open, (middle, stage), (far, seen(far, count))) {
                chosen = Some(at);
            }
        }
        let others: Vec<&Face> = faces.iter().enumerate().filter(|(at, _)| *at != index).map(|(_, face)| face).collect();
        self.middle(ui, &faces[index], open, (middle, stage), -offset, (&others, aside));
        if let (Some(aside), Some(second)) = (aside, second) {
            self.roulette.aside_card = Some(second);
            self.card(ui, aside, open, second, "aside", HEAD);
            self.part(ui, (middle, second), here, &faces[index], aside);
        }
        let shown = |id: &str| [Some(&faces[index]), aside].into_iter().flatten().any(|f| f.pane == Pane::Terminal(id.to_owned()));
        if let Some(to) = &to
            && !shown(&to.id) {
            // Dictated in the bar for another session: the bubble shows over the middle all the same.
            self.voice_bubble(ui, to, middle);
        }
        // Side by side, the arrows go at both ends of the medallions.
        let (arrows, y) = match alone {
            true => {
                let out = ((count as f32 + 1.0) * MEDAL_STEP / 2.0 + 24.0).min(row.width() / 2.0 - 22.0);
                (vec2(row.center().x - out, row.center().x + out), row.top() + 38.0)
            }
            false => (vec2(stage.left() + 22.0, stage.right() - 22.0), stage.center().y),
        };
        for (by, label, x) in [(-1, "Session précédente", arrows.x), (1, "Session suivante", arrows.y)] {
            // Two sessions do not go round; one has nowhere to go.
            let wanted = index as i32 + by;
            let goes = (count > 2 || (wanted >= 0 && wanted < count as i32)) && (!alone || (second.is_some() && medals > 0.0));
            if goes && arrow(ui, pos2(x, y), by, label) {
                chosen = Some(wanted.rem_euclid(count as i32) as usize);
            }
        }
        if medals > 0.0 && let Some(at) = self.medals(ui, &faces, row) {
            chosen = Some(at);
        }
        if let Some(to) = to {
            // Over the card, it stays inside it.
            let width = BAR_WIDTH.min(whole.width());
            let width = egui::lerp(width..=width.min(middle.width() - 32.0), under);
            if glass && medals > 0.0 && aside.is_none() && self.chats.get(&to.id).is_some() {
                self.under_button(ui, row, width, count);
            }
            let place = Rect::from_min_size(pos2(whole.center().x - width / 2.0, whole.bottom() - bar + 2.0), vec2(width, whole.height()));
            let every: Vec<&Face> = faces.iter().chain(aside).collect();
            if let Some(went) = self.bar(ui, &every, here, &to, place)
                && let Some(at) = faces.iter().position(|f| f.pane == went) {
                chosen = Some(at);
            }
        }
        if let Some(at) = chosen {
            self.turn_to(&faces, at);
            ui.ctx().request_repaint();
        }
    }

    /// Whether the medallions are in one bar, or free as they always were.
    pub(super) fn medals_in_bar(&self) -> bool {
        self.state["settings"]["medals"] == "bar"
    }

    /// Whether the player wants the discussion to go on under the controls: until
    /// they say, only with the bar.
    pub(super) fn wants_overlap(&self) -> bool {
        match self.state["settings"]["overlap"].as_str() {
            Some(said) => said == "on",
            None => self.medals_in_bar(),
        }
    }

    /// Whether this session goes under the controls: a chat only, and not while it asks
    /// something to answer in its terminal. Any other question opens over the bar.
    fn goes_under(&self, face: &Face, open: &Open) -> bool {
        self.wants_overlap() && self.writes_to(face, open).is_some()
            && open.terminal(&face.pane).is_some_and(|t| t.alive() && self.shows_chat(t) && !self.chats.get(&t.id).is_some_and(|chat| chat.asks))
    }

    /// How much of the bottom of this chat is under the controls.
    pub(super) fn covered(&self, id: &str) -> f32 {
        self.roulette.covered.as_ref().filter(|(covered, _)| covered == id).map_or(0.0, |(_, tall)| *tall)
    }

    /// The round button at the right of the medallions: the discussion goes on
    /// under the controls, or stops above them.
    fn under_button(&mut self, ui: &mut egui::Ui, row: Rect, width: f32, count: usize) {
        let step = MEDAL_STEP.min((row.width() - 80.0) / count as f32);
        let past = row.center().x + (count / 2) as f32 * step + 52.0;
        let centre = pos2((row.center().x + width / 2.0 - 21.0).max(past).min(row.right() - 21.0), row.top() + 38.0);
        let over = self.wants_overlap();
        let label = if over { "Arrêter la discussion au-dessus des commandes" } else { "Laisser la discussion passer derrière les commandes" };
        let place = Rect::from_center_size(centre, vec2(40.0, 40.0));
        let response = ui.interact(place, egui::Id::new("roulette-under-button"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, over, label));
        glass::pane(ui.painter(), place, 20.0, if response.hovered() { theme::HOVER() } else { theme::CARD() }, 0.45);
        // A window, and the controls: on it, or under it.
        let ink = Stroke::new(1.5, if response.hovered() { theme::STRONG() } else { theme::TEXT() });
        let (tall, line) = if over { (15.0, 3.5) } else { (10.0, 7.5) };
        let card = Rect::from_min_size(centre - vec2(6.5, 7.5), vec2(13.0, tall));
        ui.painter().rect_stroke(card, 3.0, ink, egui::StrokeKind::Middle);
        ui.painter().hline((centre.x - 3.5)..=(centre.x + 3.5), centre.y + line, ink);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label).clicked() {
            self.setting("overlap", if over { "off" } else { "on" });
        }
    }

    /// Who the bar writes to: the session the player looks at, an agent too: passing
    /// through its chief would spend the chief's quota to repeat the words. The chief
    /// when the player chose it, or when that agent has no chat to write in. None
    /// when that session shows its own line.
    fn writes_to(&self, face: &Face, open: &Open) -> Option<Arc<Terminal>> {
        if self.state["settings"]["aesthetic"] != "on" {
            return None;
        }
        let itself = || open.terminal(&face.pane).filter(|t| t.alive() && self.shows_chat(t)).cloned();
        // What it asks is answered to it, not to its chief.
        let asks = open.terminal(&face.pane).and_then(|t| self.chats.get(&t.id)).is_some_and(|chat| chat.asked.waits);
        if face.led && ((self.roulette.to_chief && !asks) || itself().is_none()) {
            return self.atelier.chief().or_else(itself);
        }
        itself()
    }

    /// The keys and the wheel that turn it: Ctrl+Tab anywhere, the arrows
    /// alone when nothing is being written, the wheel over the medallions.
    fn turning(&mut self, ui: &mut egui::Ui, faces: &[Face], under: f32, row: Rect) {
        if !matches!(self.dialog, Dialog::None) || faces.len() < 2 {
            return;
        }
        let idle = self.roulette.bar_drawn && ui.memory(|m| m.focused().is_none());
        // Over a discussion, only the medallions themselves turn it: beside them, it scrolls.
        let row = if under > 0.0 { Rect::from_center_size(row.center(), vec2((faces.len() as f32 * MEDAL_STEP).min(row.width()), row.height())) } else { row };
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
            if under > 0.0 {
                i.smooth_scroll_delta = egui::Vec2::ZERO;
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
        painter.rect_filled(middle, theme::round(12.0), theme::PANEL());
        let time = self.progress_time(ui.ctx(), face.steps.is_some() && face.working);
        head(self, &painter, middle, face, far > 0.0, 0.0, time);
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
        painter.rect_filled(middle, theme::round(12.0), theme::DEEP().gamma_multiply(dim));
        let edge = if face.asking { WAIT } else if response.hovered() { theme::WEAK() } else { theme::HELD() };
        painter.rect_stroke(middle, theme::round(12.0), Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        // Fainter the further it is; its glow goes past the card, not past the stage.
        let mut around = ui.painter().with_clip_rect(carry.inverse().mul_rect(stage.expand(8.0)));
        around.multiply_opacity(seen * (1.0 - 0.7 * dim));
        living_state(&around, middle, theme::round(12.0), face.life, self.drift(ui.ctx()));
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(layer);
            let end = list.next_idx();
            list.transform_range(start, end, carry);
        });
        response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    /// The session in the middle, the real one. While it slides there, only its
    /// picture moves: its size stays, for the program behind to be left alone.
    fn middle(&mut self, ui: &mut egui::Ui, face: &Face, open: &Open, (middle, stage): (Rect, Rect), far: f32, (others, aside): (&[&Face], Option<&Face>)) {
        let layer = ui.layer_id();
        let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
        let tools = if others.is_empty() && aside.is_none() { 0.0 } else { HEAD };
        self.card(ui, face, open, middle, "middle", tools);
        if tools > 0.0 {
            let tall = if open.terminal(&face.pane).is_some_and(|terminal| self.has_band(terminal)) { BAND } else { HEAD };
            self.beside_menu(ui, face, middle.with_max_y(middle.top() + tall), others, aside);
        }
        if far != 0.0 {
            let carry = carried(middle, stage, far);
            ui.ctx().graphics_mut(|g| {
                let list = g.entry(layer);
                let end = list.next_idx();
                list.transform_range(start, end, carry);
            });
        }
    }

    /// The button at the right of the middle card's head: which session to keep beside it.
    fn beside_menu(&mut self, ui: &mut egui::Ui, face: &Face, head: Rect, others: &[&Face], aside: Option<&Face>) {
        let place = corner(head);
        let hovered = ui.rect_contains_pointer(place);
        if hovered {
            ui.painter().rect_filled(place, 6.0, theme::HOVER());
        }
        // Two cards side by side, the second one full while there is one.
        let ink = if hovered || aside.is_some() { theme::STRONG() } else { theme::WEAK() };
        for (side, full) in [(-1.0, false), (1.0, aside.is_some())] {
            let half = Rect::from_center_size(place.center() + vec2(side * 4.5, 0.0), vec2(7.0, 13.0));
            ui.painter().rect(half, 1.5, if full { ink } else { Color32::TRANSPARENT }, Stroke::new(1.3, ink), egui::StrokeKind::Middle);
        }
        let mut chosen = None;
        ui.scope_builder(egui::UiBuilder::new().id_salt("beside").max_rect(place), |ui| {
            ui.spacing_mut().button_padding = egui::Vec2::ZERO;
            ui.style_mut().visuals.button_frame = false;
            let menu = ui.centered_and_justified(|ui| ui.menu_button(RichText::new(" "), |ui| {
                ui.style_mut().visuals.button_frame = true;
                ui.spacing_mut().button_padding = vec2(6.0, 3.0);
                if let Some(aside) = aside {
                    if push(ui, "Échanger les deux places").clicked() {
                        self.roulette.at = Some(aside.pane.clone());
                        self.roulette.offset = 0.0;
                        self.roulette.on_aside = false;
                        chosen = Some(Some(face.pane.clone()));
                        ui.close();
                    }
                    if push(ui, "Revenir à une seule").clicked() {
                        chosen = Some(None);
                        ui.close();
                    }
                    if !others.is_empty() {
                        ui.separator();
                    }
                }
                if !others.is_empty() {
                    ui.label(RichText::new("Mettre à côté").small().color(theme::WEAK()));
                }
                for other in others {
                    let (name, _) = elide_plain(&other.name, 40);
                    let button = push(ui, name);
                    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Mettre à côté : {}", other.name)));
                    if button.clicked() {
                        chosen = Some(Some(other.pane.clone()));
                        ui.close();
                    }
                }
            })).inner;
            menu.response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Côte à côte"));
            menu.response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Deux fenêtres côte à côte");
        });
        if let Some(chosen) = chosen {
            self.roulette.aside = chosen;
            ui.ctx().request_repaint();
        }
    }

    /// What the two cards side by side have between and around them: the edge to drag,
    /// the cross to go back to one, and which of the two the player works in.
    fn part(&mut self, ui: &mut egui::Ui, (first, second): (Rect, Rect), here: &Face, middle: &Face, aside: &Face) {
        let cross = corner(second);
        let response = ui.interact(cross, egui::Id::new("aside-close"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Ne plus mettre à côté"));
        if response.hovered() {
            ui.painter().rect_filled(cross, 6.0, theme::HOVER());
        }
        for way in [vec2(4.5, 4.5), vec2(4.5, -4.5)] {
            ui.painter().line_segment([cross.center() - way, cross.center() + way], Stroke::new(1.4, theme::TEXT()));
        }
        // It goes back behind; nothing is closed.
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Revenir à une seule fenêtre (rien n'est fermé)").clicked() {
            self.roulette.aside = None;
            ui.ctx().request_repaint();
        }

        let gap = Rect::from_min_max(pos2(first.right(), first.top()), pos2(second.left(), second.bottom()));
        let edge = ui.interact(gap, egui::Id::new("roulette-split"), Sense::drag());
        edge.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ResizeHandle, true, "Largeur des deux fenêtres"));
        if edge.hovered() || edge.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            ui.painter().vline(gap.center().x, gap.y_range().shrink(12.0), Stroke::new(2.0, theme::ACCENT()));
        }
        if edge.dragged() && let Some(pointer) = ui.ctx().pointer_interact_pos() {
            let room = (second.right() - first.left() - GAP).max(1.0);
            self.roulette.share = ((pointer.x - GAP / 2.0 - first.left()) / room).clamp(0.1, 0.9);
        }

        let lit = if here.pane == aside.pane { second } else { first };
        // A finishing one keeps its flash.
        if !matches!(here.life, Life::Done(_)) {
            ui.painter().rect_stroke(lit, theme::round(12.0), Stroke::new(1.5, if here.asking { WAIT } else { theme::ACCENT() }), egui::StrokeKind::Inside);
        }
        if ui.input(|i| i.pointer.any_pressed()) {
            if ui.rect_contains_pointer(second) && aside.pane != Pane::Blender {
                self.work_in(&aside.pane, true);
            } else if ui.rect_contains_pointer(first) && middle.pane != Pane::Blender {
                self.work_in(&middle.pane, false);
            }
        }
    }

    /// A real session in its card. `tools` is the room kept at the right of its head.
    fn card(&mut self, ui: &mut egui::Ui, face: &Face, open: &Open, card: Rect, salt: &str, tools: f32) {
        // Nothing behind answers through it.
        ui.interact(card, egui::Id::new(("roulette", salt)), Sense::click_and_drag());
        ui.painter().rect_filled(card, theme::round(12.0), theme::PANEL());
        if let Some(terminal) = open.terminal(&face.pane).filter(|terminal| self.has_band(terminal)) {
            self.banded(ui, face, terminal, card, tools);
            return;
        }
        let time = self.progress_time(ui.ctx(), face.steps.is_some() && face.working);
        head(self, ui.painter(), card, face, false, tools, time);
        let title = Rect::from_min_size(card.min, vec2(card.width(), HEAD));
        ui.interact(title, egui::Id::new(("roulette-title", salt)), Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &face.name));
        let body = Rect::from_min_max(pos2(card.left() + 8.0, card.top() + HEAD + 6.0), card.max - vec2(8.0, 8.0));
        ui.scope_builder(egui::UiBuilder::new().id_salt(("card", format!("{:?}", face.pane))).max_rect(body), |ui| {
            if let Some(terminal) = open.terminal(&face.pane) {
                self.terminal_panel(ui, terminal);
            } else if let Some(agent) = open.agent(&face.pane) {
                self.agent_panel(ui, agent);
            } else {
                self.blender_panel(ui);
            }
        });
        self.card_edge(ui, face, card);
    }

    fn card_edge(&self, ui: &egui::Ui, face: &Face, card: Rect) {
        let edge = if face.asking { WAIT } else { theme::HELD() };
        ui.painter().rect_stroke(card, theme::round(12.0), Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        living_state(ui.painter(), card, theme::round(12.0), face.life, self.drift(ui.ctx()));
    }

    /// Whether a session's head is a band of glass its conversation scrolls under.
    pub(super) fn has_band(&self, terminal: &Terminal) -> bool {
        glass::worn() && self.shows_chat(terminal)
    }

    /// A chat in glass: the conversation takes the whole card, then its head over it.
    fn banded(&mut self, ui: &mut egui::Ui, face: &Face, terminal: &Arc<Terminal>, card: Rect, tools: f32) {
        let body = Rect::from_min_max(pos2(card.left() + 8.0, card.top()), card.max - vec2(8.0, 8.0));
        self.roulette.band = BAND;
        ui.scope_builder(egui::UiBuilder::new().id_salt(("card", format!("{:?}", face.pane))).max_rect(body), |ui| self.chat_view(ui, terminal, body));
        self.roulette.band = 0.0;

        let place = card.with_max_y(card.top() + BAND);
        // What is under it does not answer through it.
        ui.interact(place, egui::Id::new(("roulette-title", format!("{:?}", face.pane))), Sense::click_and_drag())
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &face.name));
        glass::band(ui.painter(), place, theme::round(12.0));
        // On the right: how far it is or its state, its actions, and the button of the two cards.
        let right = place.shrink2(vec2(10.0, 8.0)).with_max_x(place.right() - tools.max(10.0));
        let left = ui.scope_builder(egui::UiBuilder::new().id_salt(("band", format!("{:?}", face.pane))).max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            self.session_menu(ui, terminal);
            match face.steps.as_ref().filter(|_| !face.asking) {
                Some(steps) => { ui.label(RichText::new(steps.count()).size(13.5).color(super::progress::ink(steps))).on_hover_text("Les étapes que l'agent coche lui-même"); }
                None => { ui.label(RichText::new(face.state.split(" · ").next().unwrap_or("")).size(13.0).color(face.colour)); }
            }
            ui.min_rect().left()
        }).inner;
        let painter = ui.painter();
        let (x, room) = (place.left() + 46.0, left - place.left() - 58.0);
        logo(painter, pos2(place.left() + 26.0, place.center().y), 18.0, &face.kind);
        let name = super::team::line(painter, &face.name, theme::bold(14.5), theme::STRONG(), room);
        painter.galley(pos2(x, place.top() + 9.0), name, theme::STRONG());
        // What it does, and for how long.
        let doing = face.steps.as_ref().map(|steps| steps.title.as_str()).filter(|title| !title.is_empty()).unwrap_or(&face.model);
        let words = [doing, &duration(face.worked)].into_iter().filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" · ");
        let under = super::team::line(painter, &words, FontId::proportional(12.5), theme::WEAK(), room);
        painter.galley(pos2(x, place.top() + 30.0), under, theme::WEAK());
        match &face.steps {
            Some(steps) => {
                let time = self.progress_time(ui.ctx(), face.working);
                progress_line(ui.painter(), card.x_range().shrink(1.0), place.bottom(), steps, face.working, time);
            }
            None => { ui.painter().hline(card.x_range(), place.bottom(), Stroke::new(1.0, theme::EDGE())); }
        }
        self.card_edge(ui, face, card);
    }

    /// The row of medallions: each session's logo and its state, the one in the
    /// middle ringed. The one clicked, if any.
    fn medals(&mut self, ui: &mut egui::Ui, faces: &[Face], row: Rect) -> Option<usize> {
        let (index, offset, count) = (self.roulette.index, self.roulette.offset, faces.len());
        let glass = self.finish() == Finish::Glass;
        let in_bar = self.medals_in_bar();
        // Closer together when there are many.
        let step = if in_bar { 52.0_f32 } else { MEDAL_STEP }.min((row.width() - 80.0) / count as f32);
        if in_bar {
            // From the first to the last: two sessions do not go round, their bar moves with them.
            let (first, last) = if count <= 2 { (distance(0, index, offset, count), distance(count - 1, index, offset, count)) } else { (-((count as f32 - 1.0) / 2.0).floor(), (count / 2) as f32) };
            let middle = row.center().x;
            let place = Rect::from_min_max(pos2(middle + first * step - 32.0, row.top() + 8.0), pos2(middle + last * step + 32.0, row.top() + 68.0));
            ui.interact(place, egui::Id::new("medals-bar"), Sense::click());
            if glass {
                glass::pane(ui.painter(), place, 30.0, theme::CARD(), 0.4);
            } else {
                ui.painter().rect(place, 30.0, theme::CARD(), Stroke::new(1.0, theme::EDGE()), egui::StrokeKind::Inside);
            }
        }
        let mut chosen = None;
        let mut order: Vec<(usize, f32)> = (0..count).map(|at| (at, distance(at, index, offset, count))).collect();
        order.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        for (at, far) in order {
            let face = &faces[at];
            let near = (1.0 - far.abs() / 3.0).max(0.0);
            let radius = if in_bar { 19.0 + 4.5 * (1.0 - far.abs()).max(0.0) } else { 16.0 + 13.0 * near }.min(step * 0.5 + 6.0);
            let centre = pos2(row.center().x + far * step, row.top() + if in_bar { 38.0 } else { 34.0 + 16.0 * (1.0 - near) });
            let response = ui.interact(Rect::from_center_size(centre, vec2(radius, radius) * 2.0), egui::Id::new(("medal", format!("{:?}", face.pane))), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, at == index, format!("Aller à {}", face.name)));
            let mut painter = ui.painter().with_clip_rect(row.expand(6.0));
            painter.multiply_opacity(if response.hovered() { 1.0 } else { 0.55 + 0.45 * near });
            let fill = if response.hovered() { theme::HOVER() } else { theme::CARD() };
            if in_bar {
                painter.circle_filled(centre, radius, theme::STRONG().gamma_multiply(if response.hovered() { 0.18 } else { 0.09 }));
            } else if glass {
                glass::pane(&ui.painter().with_clip_rect(ui.clip_rect()), Rect::from_center_size(centre, vec2(radius, radius) * 2.0), radius, fill, 0.4);
            } else {
                painter.circle_filled(centre, radius, fill);
            }
            let ring = if face.asking { WAIT } else if at == index { theme::ACCENT() } else { theme::HELD() };
            // Glass has its own rim.
            if !glass || at == index || face.asking {
                painter.circle_stroke(centre, radius - 1.0, Stroke::new(if at == index || face.asking { 2.0 } else { 1.0 }, ring));
            }
            logo(&painter, centre, radius * 0.95, &face.kind);
            let dot = centre + vec2(radius, radius) * 0.7;
            painter.circle_filled(dot, 10.0, theme::DEEP());
            self.sign(&painter, egui::Id::new(("medal sign", format!("{:?}", face.pane))), dot, 15.0, face.sign);
            let words = [face.name.as_str(), face.mark.said(), &face.state].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join("\n");
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(words).clicked() {
                chosen = Some(at);
            }
        }
        chosen
    }

    /// The bar to write in, under it all: the line, then the + for images, who
    /// it goes to, the model, the microphone and the button to send. Once sent,
    /// the session it went to, to bring to the middle and see the answer come.
    fn bar(&mut self, ui: &mut egui::Ui, faces: &[&Face], here: &Face, to: &Arc<Terminal>, place: Rect) -> Option<Pane> {
        let target = faces.iter().position(|f| f.pane == Pane::Terminal(to.id.clone()))?;
        let (own, led, name) = (faces[target].pane == here.pane, faces[target].led, faces[target].name.clone());
        let aim = if own { name.clone() } else { format!("{name} (chef)") };
        let chief = self.atelier.chief();
        // An agent shown as a chat can be written to directly, from its card.
        let chat = self.atelier.terminals().into_iter().find(|t| here.pane == Pane::Terminal(t.id.clone())).filter(|t| self.shows_chat(t));
        let other = if !here.led { None } else if own { chief.as_ref().map(|t| t.id.clone()) } else { chat.map(|t| t.id.clone()) };
        let (mut send, mut turn) = (false, false);
        let glass = self.finish() == Finish::Glass;
        // Its question opens the bar upwards, over the card: the line stays where it is.
        let menu = crate::chat::menu(&to.screen_text());
        let asked = &mut self.chats.entry(to.id.clone()).or_default().asked;
        asked.waits = menu.is_some();
        let tall = if menu.is_some() { asked.tall } else { 0.0 };
        let open = theme::spring(ui.ctx(), egui::Id::new(("asked", &to.id)), menu.is_some(), theme::lasts(0.3));
        let line_top = place.top();
        let place = place.with_min_y(line_top - tall);
        let mut now_tall = 0.0;
        let under = ui.painter().add(egui::Shape::Noop);
        if glass {
            // A discussion may be under it: nothing of it answers through the bar.
            ui.interact(place.with_max_y(line_top + self.roulette.bar - 4.0), egui::Id::new("roulette-bar-ground"), Sense::click());
        }
        let drawn = ui.scope_builder(egui::UiBuilder::new().id_salt("roulette-bar").max_rect(place), |ui| {
            egui::Frame::new().corner_radius(16.0).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                let room = ui.available_width();
                ui.set_width(room);
                let (shown, cut) = elide_plain(&name, 40);
                let shown = if cut { shown } else { format!("{shown}…") };
                if let Some(menu) = &menu {
                    let from = ui.cursor().top();
                    ui.scope(|ui| {
                        ui.set_clip_rect(ui.clip_rect().intersect(Rect::everything_below(line_top - tall * open)));
                        self.question(ui, to, menu, place.height() * 0.5, true);
                        ui.add_space(4.0);
                    });
                    now_tall = ui.cursor().top() - from;
                }
                self.waiting_pictures(ui, to);
                let hint = menu.as_ref().map_or_else(|| format!("Écris à {shown}  (Maj+Entrée : à la ligne)"), |menu| asked::hint(menu).to_owned());
                let (asked, _) = self.draft_field(ui, to, room, &hint, false);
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
                        let text = format!("À : {shown}");
                        if other.is_some() {
                            let chip = push(ui, text);
                            chip.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Destinataire : {aim}")));
                            turn = chip.on_hover_text(if own { "Écrire plutôt au chef" } else { "Écrire directement à cet agent" }).clicked();
                        } else {
                            let chip = ui.add(egui::Label::new(RichText::new(text).color(theme::TEXT())).selectable(false));
                            chip.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("Destinataire : {aim}")));
                        }
                    });
                });
            }).response.rect
        }).inner;
        // Writing to an agent is told by a light rainbow round the bar.
        let time = self.drift(ui.ctx());
        let round = if glass { 24.0 } else { 16.0 };
        let shown = drawn.with_min_y(egui::lerp((drawn.top() + now_tall)..=drawn.top(), open));
        let tint = if menu.is_some() { asked::ground(theme::CARD()) } else { theme::CARD() };
        // More of its colour under a question: a conversation is behind it.
        let amount = if menu.is_some() { 0.86 } else { 0.45 };
        ui.painter().set(under, if glass { glass::shape(shown, round, tint, amount, 1.0) } else { egui::Shape::rect_filled(shown, round, tint) });
        if menu.is_some() {
            ui.painter().rect_stroke(shown, round, asked::edge(), egui::StrokeKind::Inside);
            self.chats.entry(to.id.clone()).or_default().asked.set_tall(ui.ctx(), now_tall);
        } else {
            theme::living_edge(ui.painter(), shown, round, time, led);
        }
        let tall = drawn.height() - now_tall + 4.0;
        if (self.roulette.bar - tall).abs() > 0.5 {
            self.roulette.bar = tall;
            ui.ctx().request_repaint();
        }
        if turn && let Some(other) = other {
            self.roulette.to_chief = own;
            // What is being written goes along.
            self.move_draft(&to.id, &other);
        }
        if !send {
            return None;
        }
        self.answer_draft(to, menu.as_ref());
        (!own).then(|| faces[target].pane.clone())
    }
}

/// The place of the button at the right of a card's head.
fn corner(head: Rect) -> Rect {
    Rect::from_center_size(pos2(head.right() - HEAD / 2.0 - 2.0, head.center().y), vec2(26.0, 26.0))
}

/// A card's head: logo, name and model on one side, what it is doing on the
/// other. Turned round on the right, where the left side is hidden.
/// `tools` is the room kept at its far end for a button.
fn head(app: &App, painter: &egui::Painter, card: Rect, face: &Face, turned: bool, tools: f32, time: f64) {
    let y = card.top() + HEAD / 2.0;
    let (start, end, way) = if turned { (card.right(), card.left(), -1.0) } else { (card.left(), card.right(), 1.0) };
    let (near, far) = if turned { (egui::Align2::RIGHT_CENTER, egui::Align2::LEFT_CENTER) } else { (egui::Align2::LEFT_CENTER, egui::Align2::RIGHT_CENTER) };
    logo(painter, pos2(start + way * 24.0, y), 16.0, &face.kind);
    let (name, _) = elide_plain(&face.name, ((card.width() - 300.0) / 8.0).max(12.0) as usize);
    let named = painter.text(pos2(start + way * 42.0, y), near, name, theme::bold(14.0), theme::STRONG());
    let mut x = if turned { named.left() } else { named.right() };
    if face.mark != Mark::Dot {
        painter.extend(face.mark.shapes(pos2(x + way * 11.0, y), 5.0, theme::WEAK()));
        x += way * 16.0;
    }
    if !face.model.is_empty() {
        painter.text(pos2(x + way * 10.0, y), near, &face.model, FontId::proportional(12.0), theme::WEAK());
    }
    if !face.state.is_empty() {
        let state = painter.text(pos2(end - way * 16.0_f32.max(tools), y), far, &face.state, FontId::proportional(12.5), face.colour);
        let x = if turned { state.right() } else { state.left() };
        app.sign(painter, egui::Id::new(("head sign", format!("{:?}", face.pane))), pos2(x - way * 13.0, y), 15.0, face.sign);
    }
    match &face.steps {
        Some(steps) => progress_line(painter, card.x_range().shrink(1.0), card.top() + HEAD, steps, face.working, time),
        None => { painter.hline(card.x_range(), card.top() + HEAD, Stroke::new(1.0, theme::EDGE())); }
    }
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
            Item::Said(text) => (super::written::bare(text), theme::TEXT(), false, true),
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

/// The dark ground behind the sessions and the choice of how to look at them, which is
/// drawn after it. Glass has the window's background instead.
pub(super) fn ground(ui: &egui::Ui) {
    if theme::is_glass() {
        return;
    }
    let mut painter = ui.painter().clone();
    painter.set_clip_rect(ui.ctx().content_rect());
    painter.rect_filled(ui.available_rect_before_wrap().expand(8.0), 0.0, theme::DEEP());
}

/// A round button at a side of the stage. True when clicked.
fn arrow(ui: &mut egui::Ui, centre: Pos2, by: i32, label: &str) -> bool {
    let response = ui.interact(Rect::from_center_size(centre, vec2(36.0, 36.0)), egui::Id::new(("turn", by)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let fill = if response.hovered() { theme::HOVER() } else { theme::IDLE() };
    if theme::is_glass() {
        glass::pane(ui.painter(), Rect::from_center_size(centre, vec2(36.0, 36.0)), 18.0, fill, 0.45);
    } else {
        ui.painter().circle(centre, 18.0, fill, Stroke::new(1.0, theme::EDGE()));
    }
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
                    if push(ui, capitalised(label)).clicked() {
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
    fn two_cards_share_the_stage_and_neither_vanishes() {
        let stage = Rect::from_min_size(pos2(250.0, 10.0), vec2(1112.0, 600.0));
        for share in [0.0, 0.5, 0.7, 1.0] {
            let (first, second) = side_by_side(stage, share);
            assert_eq!((first.left(), second.right()), (stage.left(), stage.right()));
            assert!((second.left() - first.right() - GAP).abs() < 0.01);
            assert!(first.width() >= SIDE_MIN && second.width() >= SIDE_MIN, "{share}: {first:?} {second:?}");
        }
        let (first, second) = side_by_side(stage.with_max_x(650.0), 0.9);
        assert!((first.width() - second.width()).abs() < 0.01, "no room to choose: half each");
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
