//! The team view: the chief at the top, the agents it leads below, each tied to
//! whoever started it, and what goes from one to the other as lights on the ties.

use egui::epaint::CubicBezierShape;
use egui::{FontId, Pos2, Rect, Stroke, pos2};

use super::progress::progress_line;
use super::roulette::{Face, Life, Open, ground, living_state, logo};
use super::sign::Sign;
use super::*;

const CARD: egui::Vec2 = vec2(212.0, 130.0);
/// Between two cards side by side, and between two rows.
const APART: egui::Vec2 = vec2(26.0, 74.0);
/// Cards in a row at most: more go below, shifted.
const ROW: usize = 4;
/// A light on its way: its size, how far it shines, and how long it takes, in seconds.
const BALL: f32 = 4.0;
const WORK_LIGHT: f32 = 46.0;
const RESULT_LIGHT: f32 = 64.0;
const WORK_TRIP: f64 = 3.6;
const RESULT_TRIP: f64 = 2.3;
const REST_BETWEEN: f64 = 0.5;
/// One slow breath of a tie where the player is awaited.
const WAIT_BREATH: f64 = 3.2;
/// The three dots of a question: one round of them, and how late each is on the one before, in seconds.
const DOTS_ROUND: f64 = 1.5;
const DOTS_LATE: f64 = 0.18;
/// A session apart from the team, on its line, with the room after it.
const LINE: egui::Vec2 = vec2(236.0, 46.0);

const CHIEF: &str = "Chef d'orchestre";
const SUPER: &str = "Super agent";
const SUB: &str = "Sub agent";
const LOCAL: &str = "Agent local";

/// One session or local agent, as the view shows it.
pub(super) struct Member {
    pub face: Face,
    /// What it is in the team, nothing for a session apart.
    pub role: &'static str,
    pub doing: String,
    pub finished: bool,
    pub worked: i64,
    /// Tokens read and written, and read again from the cache.
    pub spent: Option<(u64, u64, u64)>,
    lines: Option<(u64, u64)>,
    /// Its leader, by its place in the list.
    leader: Option<usize>,
}

impl Member {
    pub fn tokens(&self) -> u64 {
        self.spent.map_or(0, |(read, written, _)| read + written)
    }

    /// Who may start whom, and who is asked before a command not allowed.
    fn rules(&self) -> &'static str {
        match self.role {
            CHIEF => "peut lancer des super agents et des sub agents.",
            SUPER => "peut lancer des sub agents. Il demande au chef avant une commande non autorisée.",
            SUB => "ne lance ni super agent ni sub agent. Il te demande à toi avant une commande non autorisée.",
            LOCAL => "gratuit, sur ta carte graphique. Il ne lance personne.",
            _ => "",
        }
    }
}

/// A number of tokens, short: "840", "64 k", "1,3 M".
pub(super) fn short_count(count: u64) -> String {
    match count {
        0..1000 => count.to_string(),
        1000..999_500 => format!("{} k", (count as f64 / 1000.0).round()),
        _ => format!("{:.1} M", count as f64 / 1_000_000.0).replace('.', ","),
    }
}

/// Where each member goes, for the width there is: the middle of its card's top.
/// `leaders` says who leads each; those without one are at the top. In the first row
/// of agents, those that lead others come last, close to theirs.
fn places(leaders: &[Option<usize>], width: f32) -> Vec<Pos2> {
    let step = CARD.x + APART.x;
    let half = CARD.x / 2.0;
    let most = (((width + APART.x) / step).floor() as usize).clamp(1, ROW);
    let mut found = vec![pos2(width / 2.0, 0.0); leaders.len()];
    let mut level: Vec<usize> = (0..leaders.len()).filter(|at| leaders[*at].is_none()).collect();
    // Several at the top: each has its own right under it.
    let several = level.len() > 1;
    let (mut top, mut depth) = (0.0, 0);
    while !level.is_empty() {
        for (number, row) in level.chunks(most).enumerate() {
            let wished = |at: usize, place: usize| {
                if depth >= 2 || (several && depth == 1) {
                    // Under its leader, beside the others of the same one.
                    let same: Vec<usize> = row.iter().copied().filter(|other| leaders[*other] == leaders[at]).collect();
                    let rank = same.iter().position(|other| *other == at).unwrap_or(0) as f32;
                    return found[leaders[at].unwrap_or(0)].x + (rank - (same.len() - 1) as f32 / 2.0) * step;
                }
                // A row as long as the one above would hide its ties: a little aside, one way then the other.
                let span = (row.len() - 1) as f32 * step;
                let aside = if depth == 0 || level.len() <= most { 0.0 } else { (width - span - CARD.x).clamp(0.0, step / 2.0) / 2.0 };
                width / 2.0 - span / 2.0 + place as f32 * step + if number % 2 == 0 { -aside } else { aside }
            };
            let mut across: Vec<f32> = Vec::new();
            for (place, at) in row.iter().enumerate() {
                across.push(wished(*at, place).max(across.last().map_or(half, |last| last + step)));
            }
            let mut limit = width - half;
            for x in across.iter_mut().rev() {
                *x = x.min(limit);
                limit = *x - step;
            }
            for (at, x) in row.iter().zip(across) {
                found[*at] = pos2(x, top);
            }
            top += CARD.y + APART.y;
        }
        depth += 1;
        let mut next: Vec<usize> = (0..leaders.len()).filter(|at| leaders[*at].is_some_and(|leader| level.contains(&leader))).collect();
        if depth == 1 && !several {
            next.sort_by_key(|at| leaders.contains(&Some(*at)));
        } else {
            let place = |at: usize| leaders[at].map_or((0.0, 0), |leader| (found[leader].x, leader));
            next.sort_by(|a, b| place(*a).0.total_cmp(&place(*b).0).then(place(*a).1.cmp(&place(*b).1)));
        }
        level = next;
    }
    found
}

/// The tie from a leader's card to one of its agents'.
fn tie(from: Pos2, to: Pos2, stroke: Stroke) -> CubicBezierShape {
    let down = to.y - from.y;
    let points = [from, pos2(from.x, from.y + down * 0.5), pos2(to.x, from.y + down * 0.45), to];
    CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, stroke)
}

/// One line of text, cut with "…" where the room ends.
pub(super) fn line(painter: &egui::Painter, text: &str, font: FontId, colour: Color32, room: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(1.0));
    painter.layout_job(job)
}

/// Whether a session's last words, or a menu, ask the player something; what an agent
/// asks its chief is not for the player.
pub(super) fn asks_in_words(terminal: &Terminal, working: bool, led: bool) -> bool {
    if !terminal.alive() || !matches!(terminal.spec.kind.as_str(), "claude" | "antigravity") {
        return false;
    }
    let words = terminal.last_words.lock().unwrap().clone();
    (words.question && !working && !(words.for_chief && led)) || crate::chat::menu(&terminal.screen_text()).is_some()
}

/// The colour of a wait, to be read: darker on the light theme.
pub(super) fn wait_ink() -> Color32 {
    Sign::Asks.ink()
}

/// Three dots that rise one after the other, like someone about to speak: it has a
/// question. `right` is the middle of the last one; `time` is 0 with nothing moving.
fn dots(painter: &egui::Painter, right: Pos2, time: f64) {
    for dot in 0..3 {
        let along = (time - dot as f64 * DOTS_LATE).rem_euclid(DOTS_ROUND) / DOTS_ROUND;
        let up = if time > 0.0 && along < 0.6 { (along / 0.6 * std::f64::consts::PI).sin() as f32 } else { 0.0 };
        let lit = if time > 0.0 { 0.55 + 0.45 * up } else { 1.0 };
        painter.circle_filled(right + vec2((dot as f32 - 2.0) * 9.0, -3.5 * up), 3.1, wait_ink().gamma_multiply(lit));
    }
}

impl Member {
    /// What it is doing, as a sign.
    pub(super) fn sign(&self) -> Sign {
        let face = &self.face;
        match face.life {
            _ if face.asking => Sign::Asks,
            Life::Working => Sign::Works,
            _ if face.colour == BAD => Sign::Failed,
            _ if self.finished => Sign::Done,
            _ if face.state == "Fermée" => Sign::Paused,
            _ => Sign::Ready,
        }
    }
}

/// A light on a tie: where, its colour, how far it shines.
type Light = (Pos2, Color32, f32);

impl App {
    /// What is open, each with its place in the team.
    pub(super) fn members(&mut self, ctx: &egui::Context, open: &Open) -> Vec<Member> {
        let tasks = self.state["tasks"].as_array().cloned().unwrap_or_default();
        let chief = self.atelier.chief().map(|t| Pane::Terminal(t.id.clone()));
        let faces = self.faces(ctx, open);
        let terminal = |pane: &Pane| match pane {
            Pane::Terminal(id) => open.terminals.iter().find(|t| t.id == *id),
            _ => None,
        };
        let owners: Vec<Option<String>> = faces.iter().map(|face| terminal(&face.pane).and_then(|t| self.atelier.lasting_id(t))).collect();
        let at_chief = chief.and_then(|chief| faces.iter().position(|face| face.pane == chief));
        let mut members: Vec<Member> = faces.into_iter().enumerate().map(|(at, face)| {
            let mut member = Member { role: "", doing: face.state.clone(), finished: false, worked: 0, spent: None, lines: None, leader: None, face };
            let mut parent = None;
            if let Some(view) = terminal(&member.face.pane).map(|t| t.view()) {
                let task = owners[at].as_ref().and_then(|id| tasks.iter().find(|t| t["id"] == id.as_str()));
                member.role = match task {
                    Some(task) if task["super"] == true => SUPER,
                    Some(task) if task["subagent"] == true => SUB,
                    _ if at_chief == Some(at) => CHIEF,
                    _ => "",
                };
                parent = task.and_then(|task| task["parent"].as_str().or(task["asked_by"].as_str()).map(str::to_owned));
                member.finished = view["waiting"] == true && view["asking"] != true;
                member.worked = task.map(|t| &t["worked"]).unwrap_or(&view["worked"]).as_i64().unwrap_or(0);
                let count = |value: &Value| value.as_u64().unwrap_or(0);
                member.lines = task.filter(|_| member.role != CHIEF).map(|t| (count(&t["added"]), count(&t["removed"])));
                let spent = &view["spent"];
                member.spent = spent["read"].as_u64().map(|read| (read, count(&spent["written"]), count(&spent["again"])));
                if view["working"] == true && view["asking"] != true {
                    let doing = spent["doing"].as_str().unwrap_or("");
                    let on = member.face.steps.as_ref().map(|steps| steps.title.as_str()).filter(|title| !title.is_empty());
                    let doing = on.unwrap_or(doing);
                    member.doing = if doing.is_empty() { "Travaille".to_owned() } else { doing.to_owned() };
                }
                // A question in its last words, or a menu, awaits the player as its program's own do.
                if terminal(&member.face.pane).is_some_and(|t| asks_in_words(t, view["working"] == true, [SUPER, SUB].contains(&member.role))) {
                    member.face.asking = true;
                    member.face.life = Life::Asking;
                }
                if member.face.asking {
                    member.doing = "Te pose une question".to_owned();
                    member.face.colour = WAIT;
                    member.finished = false;
                }
            } else if let Pane::Agent(id) = &member.face.pane
                && let Some(view) = open.agents.iter().find(|a| a.setup.ident == *id).map(|a| a.view()) {
                member.role = LOCAL;
                parent = view["parent"].as_str().map(str::to_owned);
                member.finished = view["status"] == "done";
                member.worked = view["elapsed"].as_f64().unwrap_or(0.0) as i64;
                member.spent = view["tokens"].as_u64().map(|written| (0, written, 0));
            }
            // The edge and the tie say the same, in a probe's picture too.
            member.face.asking |= member.face.life == Life::Asking;
            member.finished |= matches!(member.face.life, Life::Done(_));
            let own = parent.and_then(|parent| owners.iter().position(|owner| owner.as_ref() == Some(&parent)));
            let led = [SUPER, SUB, LOCAL].contains(&member.role);
            member.leader = own.or(at_chief).filter(|leader| led && *leader != at);
            member
        }).collect();
        // Any session that started agents leads them: it is in the team too.
        let leading: Vec<usize> = members.iter().filter_map(|m| m.leader).collect();
        for at in leading {
            if members[at].role.is_empty() {
                members[at].role = CHIEF;
            }
        }
        members
    }

    /// The whole work area as the team.
    pub(super) fn show_team(&mut self, ui: &mut egui::Ui, open: &Open) {
        // The team in its tree; the sessions that are not part of it, apart.
        let (team, apart): (Vec<(usize, Member)>, Vec<(usize, Member)>) = self.members(ui.ctx(), open).into_iter().enumerate().partition(|(_, m)| !m.role.is_empty());
        let leaders: Vec<Option<usize>> = team.iter().map(|(_, m)| m.leader.and_then(|leader| team.iter().position(|(at, _)| *at == leader))).collect();
        let whole = ui.available_rect_before_wrap();
        ground(ui, whole);
        let mut opened = None;
        self.forward_along(ui.ctx());
        // To see it in a probe's picture, by its place: ATELIER_PROBE_FORWARD=1.
        if self.forward.is_none() && self.probe.is_some()
            && let Some(at) = std::env::var("ATELIER_PROBE_FORWARD").ok().and_then(|at| at.parse::<usize>().ok())
            && let Some(terminal) = open.terminals.get(at) {
            self.bring_forward(terminal);
        }
        let front = self.forward.as_ref().map(|forward| Pane::Terminal(forward.id.clone()));
        // Where the card in front comes from.
        let mut from = None;
        let wheel = if front.is_some() { egui::scroll_area::ScrollSource::NONE } else { egui::scroll_area::ScrollSource::ALL };
        egui::ScrollArea::vertical().id_salt("team").scroll_source(wheel).auto_shrink(false).show(ui, |ui| {
            let width = ui.available_width();
            let room = width - 24.0;
            let spots = places(&leaders, room);
            let tall = spots.iter().map(|spot| spot.y + CARD.y).fold(0.0, f32::max);
            let alone = team.len() == 1 && team[0].1.role == CHIEF;
            let in_row = ((room + 10.0) / LINE.x).floor().max(1.0) as usize;
            let below = if apart.is_empty() { 0.0 } else { 56.0 + LINE.y * apart.len().div_ceil(in_row) as f32 } + if alone { 44.0 } else { 0.0 };
            // A little above the middle when there is room to spare.
            let free = (whole.height() - tall - below - 60.0).max(0.0);
            let (area, _) = ui.allocate_exact_size(vec2(width, tall + below + free + 60.0), Sense::hover());
            let origin = area.min + vec2(12.0, 40.0 + free * 0.3);
            let cards: Vec<Rect> = spots.iter().map(|spot| Rect::from_min_size(origin + spot.to_vec2() - vec2(CARD.x / 2.0, 0.0), CARD)).collect();
            self.total(ui, &team, area);
            let lights = self.ties(ui, &team, &leaders, &cards);
            let most = team.iter().map(|(_, m)| m.tokens()).max().unwrap_or(0);
            for ((_, member), card) in team.iter().zip(&cards) {
                if front.as_ref() == Some(&member.face.pane) {
                    from = Some((*card, member));
                } else if self.member_card(ui, member, *card, most) {
                    opened = Some(member.face.pane.clone());
                }
            }
            // What the lights cast on the cards they pass behind.
            for (spot, colour, reach) in lights {
                for card in cards.iter().filter(|card| card.expand(reach).contains(spot)) {
                    theme::glow(&ui.painter().with_clip_rect(card.intersect(ui.clip_rect())), spot, reach * 1.1, colour, 0.28);
                }
            }
            let mut top = origin.y + tall + 26.0;
            if alone {
                let words = line(ui.painter(), "Aucun agent pour l'instant : demande au chef d'en lancer, ou utilise le « + » à gauche.", FontId::proportional(13.0), theme::WEAK(), room);
                ui.painter().galley(pos2(area.center().x - words.size().x / 2.0, top - 8.0), words, theme::WEAK());
                top += 44.0;
            }
            if !apart.is_empty() {
                ui.painter().text(pos2(origin.x, top), egui::Align2::LEFT_CENTER, "À part de l'équipe", theme::bold(12.5), theme::WEAK());
            }
            for (place, (_, member)) in apart.iter().enumerate() {
                let spot = pos2(origin.x + (place % in_row) as f32 * LINE.x, top + 16.0 + (place / in_row) as f32 * LINE.y);
                let place = Rect::from_min_size(spot, vec2((LINE.x - 10.0).min(room), LINE.y - 8.0));
                if front.as_ref() == Some(&member.face.pane) {
                    from = Some((place, member));
                } else if apart_line(ui, member, place, self.drift(ui.ctx())) {
                    opened = Some(member.face.pane.clone());
                }
            }
        });
        let in_front = front.as_ref().and_then(|pane| open.terminals.iter().find(|t| Pane::Terminal(t.id.clone()) == *pane));
        match (from, in_front) {
            (Some((place, member)), Some(terminal)) => self.forward_card(ui, whole, place, member, terminal),
            // Closed or taken away meanwhile.
            _ => self.forward = None,
        }
        // One that talks comes forward; another is shown in the view the player keeps for them.
        let talks = |id: &str| open.terminals.iter().find(|t| t.id == id && matches!(t.spec.kind.as_str(), "claude" | "antigravity"));
        match opened {
            Some(Pane::Terminal(id)) if talks(&id).is_some() => {
                if let Some(terminal) = talks(&id) {
                    self.bring_forward(terminal);
                    ui.ctx().request_repaint();
                }
            }
            Some(Pane::Terminal(id)) => self.reveal_terminal(&id),
            Some(Pane::Agent(id)) => self.reveal = Some(format!("a-{id}")),
            Some(Pane::Blender) => {
                self.team = false;
                self.roulette.go_to(Pane::Blender);
            }
            None => {}
        }
        if self.reveal.is_some() {
            ui.ctx().request_repaint();
        }
    }

    /// What the whole team spent and who waits, at the top right.
    fn total(&self, ui: &egui::Ui, team: &[(usize, Member)], area: Rect) {
        let agents = team.iter().filter(|(_, m)| m.role != CHIEF).count();
        if area.width() < 3.2 * CARD.x || agents == 0 {
            return;
        }
        let waiting = team.iter().filter(|(_, m)| m.face.asking).count();
        let count = format!("{agents} agent{}{}", if agents > 1 { "s" } else { "" }, match waiting {
            0 => String::new(),
            1 => ", 1 t'attend".to_owned(),
            many => format!(", {many} t'attendent"),
        });
        let tokens = format!("Équipe : {} tokens", short_count(team.iter().map(|(_, m)| m.tokens()).sum()));
        for (at, (text, colour)) in [(tokens, theme::WEAK()), (count, if waiting > 0 { wait_ink() } else { theme::WEAK() })].into_iter().enumerate() {
            ui.painter().text(area.right_top() + vec2(-12.0, 12.0 + 18.0 * at as f32), egui::Align2::RIGHT_TOP, text, FontId::proportional(12.5), colour);
        }
    }

    /// The ties, with the lights going along them: from a leader to whoever works
    /// for it, and back up once when one has finished.
    fn ties(&mut self, ui: &egui::Ui, team: &[(usize, Member)], leaders: &[Option<usize>], cards: &[Rect]) -> Vec<Light> {
        let time = self.drift(ui.ctx());
        let moving = self.moving();
        let breath = if moving { 0.5 - 0.5 * (time / WAIT_BREATH * std::f64::consts::TAU).cos() as f32 } else { 0.6 };
        let mut lights: Vec<Light> = Vec::new();
        for (at, leader) in leaders.iter().enumerate() {
            let (member, Some(leader)) = (&team[at].1, leader) else { continue };
            let (colour, lit) = if member.face.asking {
                (WAIT, 0.3 + 0.6 * breath)
            } else if member.finished {
                (OK, 0.5)
            } else {
                (theme::HELD(), 1.0)
            };
            let path = tie(cards[*leader].center_bottom(), cards[at].center_top(), Stroke::new(1.6, colour.gamma_multiply(lit)));
            let along = |part: f64| path.sample(egui::emath::easing::quadratic_in_out(part as f32));
            if moving && member.face.life == Life::Working {
                let part = (time + at as f64 * 0.73).rem_euclid(WORK_TRIP + REST_BETWEEN) / WORK_TRIP;
                if part <= 1.0 {
                    lights.push((along(part), theme::ACCENT(), WORK_LIGHT));
                }
            } else if moving && member.finished
                && let Pane::Terminal(id) | Pane::Agent(id) = &member.face.pane
                && let Some(since) = self.finished_at.get(id) {
                let part = (time - since) / RESULT_TRIP;
                if (0.0..=1.0).contains(&part) {
                    lights.push((along(1.0 - part), OK, RESULT_LIGHT));
                }
            }
            ui.painter().add(path);
        }
        if !lights.is_empty() {
            Clock::of(ui.ctx()).again(ui.ctx(), LOGO_FRAME);
        }
        for (spot, colour, reach) in &lights {
            theme::glow(ui.painter(), *spot, *reach, *colour, 0.5);
            ui.painter().circle_filled(*spot, BALL, *colour);
        }
        lights
    }

    /// One of the team, in its card. True when clicked.
    fn member_card(&self, ui: &egui::Ui, member: &Member, card: Rect, most: u64) -> bool {
        let face = &member.face;
        let response = ui.interact(card, egui::Id::new(("team", format!("{:?}", face.pane))), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{} : {}{}", member.role, face.name, if face.asking { " (question)" } else { "" })));
        let painter = ui.painter();
        if face.asking {
            let time = self.drift(ui.ctx());
            if time > 0.0 {
                Clock::of(ui.ctx()).again(ui.ctx(), LOGO_FRAME);
            }
        }
        let edge = if face.asking { WAIT } else if member.finished { OK.gamma_multiply(0.55) } else { theme::HELD() };
        painter.rect(card, theme::round(11.0), if response.hovered() { theme::HOVER() } else { theme::CARD() }, Stroke::new(1.2, edge), egui::StrokeKind::Inside);
        living_state(painter, card, theme::round(11.0), face.life, self.drift(ui.ctx()));
        let (left, right, top) = (card.left() + 13.0, card.right() - 13.0, card.top());
        let small = || FontId::proportional(11.5);
        let write = |at: Pos2, text: &str, font: FontId, colour: Color32, room: f32| {
            let text = line(painter, text, font, colour, room);
            painter.galley(at - vec2(0.0, text.size().y / 2.0), text, colour);
        };
        logo(painter, pos2(left + 9.0, top + 24.0), 19.0, &face.kind);
        let room = right - left - 28.0;
        write(pos2(left + 28.0, top + 17.0), &face.name, theme::bold(13.5), theme::TEXT(), if face.asking { room - 32.0 } else { room });
        if face.asking {
            dots(painter, pos2(right - 2.0, top + 17.0), self.drift(ui.ctx()));
        }
        write(pos2(left + 28.0, top + 34.0), if face.model.is_empty() { "Modèle pas encore connu" } else { &face.model }, small(), theme::WEAK(), room);
        painter.extend(face.mark.shapes(pos2(left + 5.0, top + 54.0), 4.5, face.colour));
        let counted = face.steps.as_ref().map_or(0.0, |steps| self.steps_count(painter, pos2(right, top + 54.0), steps));
        write(pos2(left + 17.0, top + 54.0), &member.doing, small(), if face.asking { wait_ink() } else { theme::TEXT() }, right - left - 17.0 - counted);
        match &face.steps {
            Some(steps) => progress_line(painter, egui::Rangef::new(left, right), top + 68.0, steps, face.working, self.progress_time(ui.ctx(), face.working)),
            None => { painter.hline(left..=right, top + 68.0, Stroke::new(1.0, theme::EDGE())); }
        }
        let tokens = if member.spent.is_some() { short_count(member.tokens()) } else { "–".to_owned() };
        let number = painter.text(pos2(left, top + 82.0), egui::Align2::LEFT_CENTER, tokens, theme::bold(13.0), theme::TEXT());
        painter.text(pos2(number.right() + 5.0, top + 82.5), egui::Align2::LEFT_CENTER, "tokens", small(), theme::WEAK());
        let bar = Rect::from_min_max(pos2(left, top + 94.0), pos2(right, top + 97.0));
        painter.rect_filled(bar, 1.5, theme::EDGE());
        if member.tokens() > 0 {
            let part = (member.tokens() as f32 / most as f32).max(0.02);
            painter.rect_filled(bar.with_max_x(bar.left() + bar.width() * part), 1.5, theme::WEAK());
        }
        let foot = top + 114.0;
        painter.text(pos2(left, foot), egui::Align2::LEFT_CENTER, format!("{} · {}", member.role, duration(member.worked)), small(), theme::WEAK());
        if let Some((added, removed)) = member.lines.filter(|lines| *lines != (0, 0)) {
            let gone = painter.text(pos2(right, foot), egui::Align2::RIGHT_CENTER, format!("−{removed}"), small(), BAD);
            painter.text(pos2(gone.left() - 5.0, foot), egui::Align2::RIGHT_CENTER, format!("+{added}"), small(), OK);
        }
        let mut words = format!("{}\n{}\n\n{} : {}", face.name, member.doing, member.role, member.rules());
        if let Some((read, written, again)) = member.spent {
            words += &format!("\n\nTokens lus : {}\nTokens écrits : {}", short_count(read), short_count(written));
            if again > 0 {
                words += &format!("\nRelus de mémoire : {} (bien moins chers, pas comptés dans le total)", short_count(again));
            }
        }
        response.on_hover_text(words).clicked()
    }
}

/// A session that is not of the team, on one line. True when clicked.
fn apart_line(ui: &egui::Ui, member: &Member, place: Rect, time: f64) -> bool {
    let face = &member.face;
    let response = ui.interact(place, egui::Id::new(("apart", format!("{:?}", face.pane))), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("À part : {}{}", face.name, if face.asking { " (question)" } else { "" })));
    let painter = ui.painter();
    let edge = if face.asking { WAIT } else { theme::EDGE() };
    painter.rect(place, 9.0, if response.hovered() { theme::HOVER() } else { theme::CARD() }, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    logo(painter, pos2(place.left() + 18.0, place.center().y), 16.0, &face.kind);
    let name = line(painter, &face.name, FontId::proportional(13.0), theme::TEXT(), place.width() - if face.asking { 80.0 } else { 62.0 });
    painter.galley(pos2(place.left() + 34.0, place.center().y - name.size().y / 2.0), name, theme::TEXT());
    if face.asking {
        dots(painter, pos2(place.right() - 15.0, place.center().y), time);
    } else {
        painter.extend(face.mark.shapes(pos2(place.right() - 15.0, place.center().y), 4.5, face.colour));
    }
    let response = if face.state.is_empty() { response } else { response.on_hover_text(&face.state) };
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_short() {
        for (count, said) in [(0, "0"), (840, "840"), (64_200, "64 k"), (999_400, "999 k"), (999_600, "1,0 M"), (1_260_000, "1,3 M")] {
            assert_eq!(short_count(count), said);
        }
    }

    /// Whatever the team and the window: no card on another, none out of the
    /// window, each below its leader.
    #[test]
    fn every_card_has_its_own_place_below_its_leader() {
        let teams: Vec<Vec<Option<usize>>> = vec![
            vec![],
            vec![None],
            vec![None, Some(0)],
            vec![None, Some(0), Some(0), Some(0), Some(0), Some(0)],
            vec![None, Some(0), Some(1), Some(1), Some(1), Some(0), Some(5), Some(5), Some(5), Some(6)],
            [vec![None], vec![Some(0); 13]].concat(),
            [vec![None, None, Some(1)], vec![Some(0); 4], vec![Some(3); 3], vec![Some(6); 3]].concat(),
        ];
        for leaders in &teams {
            for width in [230.0, 480.0, 760.0, 1100.0, 1900.0] {
                let spots = places(leaders, width);
                let cards: Vec<Rect> = spots.iter().map(|s| Rect::from_min_size(*s - vec2(CARD.x / 2.0, 0.0), CARD)).collect();
                for (at, card) in cards.iter().enumerate() {
                    assert!(card.left() >= -0.5 && card.right() <= width + 0.5, "{leaders:?} {width}: {card:?}");
                    for other in &cards[at + 1..] {
                        assert!(!card.shrink(0.5).intersects(*other), "{leaders:?} {width}: {card:?} {other:?}");
                    }
                    if let Some(leader) = leaders[at] {
                        assert!(card.top() > cards[leader].bottom(), "{leaders:?} {width}");
                    }
                }
            }
        }
        // With room, a super agent's own are right under it, and the chief is in the middle.
        let spots = places(&[None, Some(0), Some(0), Some(0), Some(3)], 1100.0);
        assert_eq!(spots[4].x, spots[3].x);
        assert_eq!(spots[0].x, 550.0);
    }
}
