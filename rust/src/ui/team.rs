//! The team view: a chief at the top, the agents it leads below, each tied to
//! whoever started it, and what goes from one to the other as lights on the ties.
//! One team is shown whole; the others wait in a bar below, and a click changes places.

use egui::epaint::CubicBezierShape;
use egui::{FontId, Pos2, Rect, Stroke, pos2};

use super::progress::progress_line;
use super::roulette::{Face, Life, Open, living_state, logo};
use super::sign::Sign;
use super::*;

const CARD: egui::Vec2 = vec2(212.0, 130.0);
/// Between two cards side by side, and between two rows.
const APART: egui::Vec2 = vec2(26.0, 74.0);
/// Cards in a row at most: more go below, shifted.
const ROW: usize = 8;
/// How large a team is shown: as large as its place allows, between these, by steps.
const LARGEST: f32 = 1.2;
const SMALLEST: f32 = 0.35;
const SCALE_STEP: f32 = 0.05;
/// Down to this, a team gets smaller rather than have a row cut in two.
const WHOLE_ROWS: f32 = 0.7;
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
/// The other teams' bar: how tall, the room under it, between two of them, and the widest name.
const PILL: f32 = 44.0;
const BELOW: f32 = 10.0;
const BETWEEN: f32 = 12.0;
const NAME: f32 = 210.0;
/// Members shown as dots on a team of the bar; more are counted.
const DOTS: usize = 8;

/// Changing teams, in seconds: the old one goes, the chief comes, then each tie grows
/// and its agent appears at its end, one row after the other.
const GOING: f32 = 0.32;
const CHIEF_COMES: f32 = 0.42;
const ROW_LATER: f32 = 0.3;
const TIE_GROWS: f32 = 0.26;
const CARD_APPEARS: f32 = 0.22;
/// Between the first of a row and its last.
const ROW_SPREAD: f32 = 0.24;

/// The teams' places, by the session at the top of each: the first is shown, the others in the bar.
#[derive(Default)]
pub(super) struct Teams {
    order: Vec<Pane>,
    switch: Option<Switch>,
}

/// A team taking the place of another.
struct Switch {
    since: f64,
    /// Where it was in the bar, and where the other goes.
    spot: Rect,
    old: Pane,
    /// A probe shows one moment of it, standing still.
    still: Option<f32>,
}

/// One team: its members by their places in the list, its top first, and who leads each among them.
struct Team {
    members: Vec<usize>,
    leaders: Vec<Option<usize>>,
}

/// The members in teams, each under the one that nobody leads.
fn teams(leaders: &[Option<usize>]) -> Vec<Team> {
    let top = |mut at: usize| {
        // Bounded: two that would lead each other do not hang the window.
        for _ in 0..leaders.len() {
            match leaders[at] { Some(leader) => at = leader, None => break }
        }
        at
    };
    (0..leaders.len()).filter(|at| leaders[*at].is_none()).map(|first| {
        let mut members = vec![first];
        members.extend((0..leaders.len()).filter(|at| *at != first && top(*at) == first));
        let leaders = members.iter().map(|at| leaders[*at].and_then(|leader| members.iter().position(|other| *other == leader))).collect();
        Team { members, leaders }
    }).collect()
}

/// A part of the change of teams, from 0 to 1.
fn part(elapsed: f32, from: f32, lasts: f32) -> f32 {
    ((elapsed - from) / lasts).clamp(0.0, 1.0)
}

/// When each member starts to appear: the chief at once, the others with their ties.
fn starts(leaders: &[Option<usize>]) -> Vec<f32> {
    let depth = |mut at: usize| {
        let mut deep = 0;
        while let Some(leader) = leaders[at].filter(|_| deep < leaders.len()) {
            (at, deep) = (leader, deep + 1);
        }
        deep
    };
    let depths: Vec<usize> = (0..leaders.len()).map(depth).collect();
    depths.iter().enumerate().map(|(at, deep)| {
        if *deep == 0 {
            return 0.0;
        }
        let row = depths.iter().filter(|other| *other == deep).count();
        let rank = depths[..at].iter().filter(|other| *other == deep).count();
        CHIEF_COMES * 0.8 + (deep - 1) as f32 * ROW_LATER + ROW_SPREAD * rank as f32 / row as f32
    }).collect()
}

const CHIEF: &str = "Chef d'orchestre";
const SUPER: &str = "Super agent";
const SUB: &str = "Sub agent";
const LOCAL: &str = "Agent local";
/// Blender, in the team shown as if it were one of its agents.
const SCENE: &str = "Scène 3D";
/// Where its picture starts in its card, and the room around it.
const SCENE_TOP: f32 = 31.0;
const SCENE_EDGE: f32 = 6.0;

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
            SCENE => "ce que les sessions construisent dans Blender, la même pour toutes. Clique pour la voir en grand.",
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

/// Every card of a team within `area`, as large as it allows, and that scale.
fn fit(leaders: &[Option<usize>], area: Rect) -> (Vec<Rect>, f32) {
    let steps = ((LARGEST - SMALLEST) / SCALE_STEP).round() as usize;
    let height = |spots: &[Pos2]| spots.iter().map(|spot| spot.y + CARD.y).fold(0.0, f32::max);
    // As tall as with all the room there could be: no row is cut.
    let uncut = height(&places(leaders, f32::MAX));
    let sizes = || (0..=steps).map(|step| LARGEST - step as f32 * SCALE_STEP).map(|scale| {
        let spots = places(leaders, area.width() / scale);
        let tall = height(&spots);
        (spots, scale, tall)
    });
    let fits = |(_, scale, tall): &(Vec<Pos2>, f32, f32)| tall * scale <= area.height();
    let (spots, scale, tall) = sizes().take_while(|(_, scale, _)| *scale > WHOLE_ROWS - 0.01).find(|size| size.2 <= uncut && fits(size))
        .or_else(|| sizes().find(fits)).or_else(|| sizes().last()).unwrap_or_default();
    let tall = tall * scale;
    // A little above the middle when there is room to spare.
    let origin = area.min + vec2(0.0, (area.height() - tall).max(0.0) * 0.4);
    (spots.iter().map(|spot| Rect::from_min_size(origin + (spot.to_vec2() - vec2(CARD.x / 2.0, 0.0)) * scale, CARD * scale)).collect(), scale)
}

/// A card's shape on its way from one place to another.
fn between(from: Rect, to: Rect, along: f32) -> Rect {
    Rect::from_min_max(from.min.lerp(to.min, along), from.max.lerp(to.max, along))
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

/// Whether an agent's task is over, seen by the player or not: it worked, it is quiet,
/// and it has no step left when it gave a list of them.
fn task_over(view: &Value, worked: i64) -> bool {
    view["alive"] == true && view["working"] != true && view["asking"] != true && worked as f64 >= crate::terminal::WORKED
        && crate::steps::Steps::read(&view["spent"]["steps"]).is_none_or(|steps| steps.finished())
}

/// The colour of a wait, to be read: darker on the light theme.
pub(super) fn wait_ink() -> Color32 {
    Sign::Asks.ink()
}

/// Three dots that rise one after the other, like someone about to speak: it has a
/// question. `right` is the middle of the last one; `time` is 0 with nothing moving.
fn dots(painter: &egui::Painter, right: Pos2, time: f64, scale: f32) {
    for dot in 0..3 {
        let along = (time - dot as f64 * DOTS_LATE).rem_euclid(DOTS_ROUND) / DOTS_ROUND;
        let up = if time > 0.0 && along < 0.6 { (along / 0.6 * std::f64::consts::PI).sin() as f32 } else { 0.0 };
        let lit = if time > 0.0 { 0.55 + 0.45 * up } else { 1.0 };
        painter.circle_filled(right + vec2((dot as f32 - 2.0) * 9.0, -3.5 * up) * scale, 3.1 * scale, wait_ink().gamma_multiply(lit));
    }
}

impl Member {
    /// What it is doing, as a sign.
    pub(super) fn sign(&self) -> Sign {
        let face = &self.face;
        match face.life {
            _ if face.asking => Sign::Asks,
            Life::Working => Sign::Works,
            _ if face.state == "Fermée" => Sign::Paused,
            _ if face.colour == BAD => Sign::Failed,
            _ if self.finished => Sign::Done,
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
            // Looked at, an agent whose task is over still shows it, until it works again.
            if let Some(view) = terminal(&member.face.pane).map(|t| t.view())
                && [SUPER, SUB].contains(&member.role) && !member.face.asking && member.face.life != Life::Working && task_over(&view, member.worked) {
                member.finished = true;
                member.doing = "A fini".to_owned();
            }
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

    /// The whole work area as one team, the others in a bar below.
    pub(super) fn show_team(&mut self, ui: &mut egui::Ui, open: &Open) {
        let mut members = self.members(ui.ctx(), open);
        let leaders: Vec<Option<usize>> = members.iter().map(|m| m.leader).collect();
        // A shell or Blender leads nobody: in the bar, and opened from there.
        // One just started, whose task is not read yet: nobody knows who leads it.
        let unknown = |team: &Team| match &members[team.members[0]].face.pane {
            Pane::Terminal(id) => open.terminals.iter().find(|t| t.id == *id).and_then(|t| t.spec.task.as_deref())
                .is_some_and(|task| !self.state["tasks"].as_array().is_some_and(|all| all.iter().any(|t| t["id"] == task))),
            _ => false,
        };
        let (mut teams, mut tools): (Vec<Team>, Vec<Team>) = teams(&leaders).into_iter().filter(|team| !unknown(team))
            .partition(|team| !members[team.members[0]].role.is_empty() || ["claude", "antigravity"].contains(&members[team.members[0]].face.kind.as_str()));
        // Each team has its own chief, for what it works on.
        for team in &teams {
            let first = &mut members[team.members[0]];
            if first.role.is_empty() {
                first.role = CHIEF;
            }
        }
        let top = |team: &Team| members[team.members[0]].face.pane.clone();
        self.order_teams(teams.iter().map(top).collect());
        teams.sort_by_key(|team| self.teams.order.iter().position(|pane| *pane == top(team)));
        // Blender is everyone's: in the team shown, whichever it is, to follow it from afar.
        if let Some(team) = teams.first_mut()
            && let Some(at) = tools.iter().position(|tool| members[tool.members[0]].face.pane == Pane::Blender) {
            let blender = tools.remove(at).members[0];
            self.follow_scene(ui.ctx(), &mut members[blender]);
            team.members.push(blender);
            team.leaders.push(Some(0));
        }
        let top = |team: &Team| members[team.members[0]].face.pane.clone();

        let whole = ui.available_rect_before_wrap();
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
        ui.allocate_rect(whole, Sense::hover());
        let bar = Rect::from_min_max(pos2(whole.left(), whole.bottom() - PILL - BELOW), pos2(whole.right(), whole.bottom() - BELOW));
        let others = teams.len() + tools.len() > 1 || teams.is_empty();
        let alone = teams.first().is_some_and(|team| team.members.len() == 1 && members[team.members[0]].role == CHIEF);
        let mut area = Rect::from_min_max(whole.min + vec2(12.0, 52.0), pos2(whole.right() - 12.0, if others { bar.top() - 18.0 } else { whole.bottom() - 18.0 }));
        if alone {
            area.max.y -= 34.0;
        }
        let elapsed = self.switched_for(ui.ctx());
        if let Some(team) = teams.first() {
            let (cards, scale) = fit(&team.leaders, area);
            if let Some(at) = team.members.iter().position(|at| members[*at].role == SCENE) {
                self.ask_scene(ui.ctx(), scene_place(cards[at]).size());
            }
            let first = &members[team.members[0]];
            let name = line(ui.painter(), &first.face.name, theme::bold(15.0), theme::TEXT(), whole.width() * 0.5);
            ui.painter().galley(whole.min + vec2(12.0, 10.0), name, theme::TEXT());
            self.total(ui, team, &members, whole);
            let starts = starts(&team.leaders);
            let grown: Vec<f32> = starts.iter().map(|start| elapsed.map_or(1.0, |now| part(now, *start, TIE_GROWS))).collect();
            let arrived = grown.iter().all(|grown| *grown >= 1.0);
            let lights = self.ties(ui, team, &members, &cards, &grown, scale);
            let most = team.members.iter().map(|at| members[*at].tokens()).max().unwrap_or(0);
            // The team that leaves goes back to its place in the bar.
            if let (Some(switch), Some(now)) = (&self.teams.switch, elapsed)
                && now < GOING
                && let Some(old) = teams.iter().find(|team| top(team) == switch.old) {
                let along = egui::emath::easing::cubic_in(part(now, 0.0, GOING));
                let painter = faded(ui.painter(), 1.0 - along);
                for (at, card) in old.members.iter().zip(fit(&old.leaders, area).0) {
                    self.paint_card(ui.ctx(), &painter, &members[*at], between(card, small(switch.spot), along), most, false);
                }
            }
            for ((nth, at), card) in team.members.iter().enumerate().zip(&cards) {
                let member = &members[*at];
                if front.as_ref() == Some(&member.face.pane) {
                    from = Some((*card, member));
                    continue;
                }
                let (mut shown, mut seen) = (*card, 1.0);
                if let (Some(now), Some(switch)) = (elapsed, &self.teams.switch) {
                    if nth == 0 {
                        let along = part(now, 0.0, CHIEF_COMES);
                        shown = between(small(switch.spot), *card, egui::emath::easing::cubic_out(along));
                        seen = (along * 4.0).min(1.0);
                    } else {
                        // It opens from the end of its tie.
                        seen = part(now, starts[nth] + TIE_GROWS * 0.8, CARD_APPEARS);
                        let size = card.size() * (0.7 + 0.3 * egui::emath::easing::cubic_out(seen));
                        shown = Rect::from_min_size(card.center_top() - vec2(size.x / 2.0, 0.0), size);
                    }
                }
                if self.member_card(ui, member, *card, shown, seen, most) {
                    opened = Some(member.face.pane.clone());
                }
            }
            // What the lights cast on the cards they pass behind.
            for (spot, colour, reach) in lights {
                for card in cards.iter().filter(|card| card.expand(reach).contains(spot)) {
                    theme::glow(&ui.painter().with_clip_rect(card.intersect(ui.clip_rect())), spot, reach * 1.1, colour, 0.28);
                }
            }
            if alone && arrived {
                let words = line(ui.painter(), "Aucun agent pour l'instant : demande au chef d'en lancer, ou utilise le « + » à gauche.", FontId::proportional(13.0), theme::WEAK(), area.width());
                ui.painter().galley(pos2(area.center().x - words.size().x / 2.0, cards[0].bottom() + 18.0), words, theme::WEAK());
            }
        }
        if others {
            let shown = usize::from(!teams.is_empty());
            let waiting: Vec<&Team> = teams[shown..].iter().chain(&tools).collect();
            if let Some((nth, spot)) = self.teams_bar(ui, &waiting, &members, bar, elapsed, front.is_none()) {
                match shown + nth {
                    at if at < teams.len() => self.show_other_team(ui.ctx(), at, spot),
                    _ => opened = Some(top(waiting[nth])),
                }
            }
        }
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

    /// Blender as one of the team: what it does now, and its last picture.
    fn follow_scene(&mut self, ctx: &egui::Context, member: &mut Member) {
        self.blender_view.run(&self.atelier, ctx);
        self.blender_view.take_picture(ctx);
        let shared = self.blender_view.shared.lock().unwrap();
        let (doing, colour) = match shared.status.as_str() {
            "ready" if !shared.problem.is_empty() => ("Ne montre pas la scène", BAD),
            "ready" if shared.building => ("En construction", RUN),
            "ready" => ("Scène ouverte", OK),
            "window" => ("Ouvert dans sa fenêtre", OK),
            "opening" => ("Ouverture de sa fenêtre…", WAIT),
            "missing" => ("Pas installé", OFF),
            "closed" => ("Fermé", OFF),
            _ => ("Démarrage…", WAIT),
        };
        member.role = SCENE;
        member.doing = doing.to_owned();
        member.face.colour = colour;
        member.face.life = if shared.status == "ready" && shared.building { Life::Working } else { Life::Calm };
    }

    /// Asks for pictures of the scene as large as they are shown in its card.
    fn ask_scene(&self, ctx: &egui::Context, size: egui::Vec2) {
        let pixels = |points: f32| ((points * ctx.pixels_per_point() / 16.0).ceil().max(0.0) as u32 * 16).clamp(64, 1600);
        self.blender_view.shared.lock().unwrap().size = [pixels(size.x), pixels(size.y)];
    }

    /// Blender's card: its name, and the scene in small in all the rest.
    fn paint_scene(&self, painter: &egui::Painter, member: &Member, card: Rect) {
        let scale = card.width() / CARD.x;
        let sized = |size: f32| (size * scale * 4.0).round().max(4.0) / 4.0;
        let middle = card.top() + 17.0 * scale;
        logo(painter, pos2(card.left() + 20.0 * scale, middle), 17.0 * scale, &member.face.kind);
        let name = line(painter, &member.face.name, theme::bold(sized(13.0)), theme::TEXT(), 80.0 * scale);
        let after = card.left() + 33.0 * scale + name.size().x;
        painter.galley(pos2(card.left() + 33.0 * scale, middle - name.size().y / 2.0), name, theme::TEXT());
        let dot = card.right() - 15.0 * scale;
        painter.circle_filled(pos2(dot, middle), 3.6 * scale, member.face.colour);
        let place = scene_place(card);
        let round = theme::round(7.0) * scale;
        painter.rect_filled(place, round, theme::DEEP());
        let ready = self.blender_view.shared.lock().unwrap().status == "ready";
        let Some((_, texture)) = self.blender_view.texture.as_ref().filter(|_| ready) else {
            let words = line(painter, &member.doing, FontId::proportional(sized(11.5)), theme::WEAK(), place.width() - 12.0 * scale);
            painter.galley(place.center() - words.size() / 2.0, words, theme::WEAK());
            return;
        };
        let doing = line(painter, &member.doing, FontId::proportional(sized(11.0)), theme::WEAK(), dot - 18.0 * scale - after);
        painter.galley(pos2(dot - 9.0 * scale - doing.size().x, middle - doing.size().y / 2.0), doing, theme::WEAK());
        // Whole, whatever its shape: the panel's last one until its own comes.
        let size = texture.size_vec2();
        let size = size * (place.width() / size.x).min(place.height() / size.y);
        painter.add(egui::epaint::RectShape::filled(Rect::from_center_size(place.center(), size), round, Color32::WHITE)
            .with_texture(texture.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
    }

    /// Keeps each team at its place: the first time the chief's is shown, and a new one goes last.
    fn order_teams(&mut self, mut now: Vec<Pane>) {
        let order = &mut self.teams.order;
        order.retain(|pane| now.contains(pane));
        if order.is_empty() && let Some(chief) = self.atelier.chief() {
            now.sort_by_key(|pane| *pane != Pane::Terminal(chief.id.clone()));
        }
        now.retain(|pane| !order.contains(pane));
        order.extend(now);
    }

    /// Shows the team at this place in the order; the one shown takes its place.
    fn show_other_team(&mut self, ctx: &egui::Context, at: usize, spot: Rect) {
        let old = self.teams.order[0].clone();
        self.teams.order.swap(0, at);
        let still = self.probe_switch().map(|(_, moment)| moment);
        self.teams.switch = (self.moving() || still.is_some()).then(|| Switch { since: ctx.input(|i| i.time), spot, old, still });
        ctx.request_repaint();
    }

    /// To see it in a probe's picture, the team by its place in the bar and the moment, in seconds: ATELIER_PROBE_SWITCH=0,0.5.
    fn probe_switch(&self) -> Option<(usize, f32)> {
        self.probe.as_ref()?;
        let asked = std::env::var("ATELIER_PROBE_SWITCH").ok()?;
        let (at, moment) = asked.split_once(',')?;
        Some((at.parse().ok()?, moment.parse().ok()?))
    }

    /// How long ago the team shown took its place, while it still moves.
    fn switched_for(&mut self, ctx: &egui::Context) -> Option<f32> {
        let switch = self.teams.switch.as_ref()?;
        if switch.still.is_some() {
            return switch.still;
        }
        let elapsed = (ctx.input(|i| i.time) - switch.since) as f32;
        // No team is deeper than a chief, its super agents and theirs, local agents under those.
        if elapsed > CHIEF_COMES + 3.0 * ROW_LATER + ROW_SPREAD + TIE_GROWS + CARD_APPEARS {
            self.teams.switch = None;
            return None;
        }
        ctx.request_repaint();
        Some(elapsed)
    }

    /// The other teams, in a row that scrolls when it is too long. Gives the one clicked and where it was.
    fn teams_bar(&self, ui: &mut egui::Ui, waiting: &[&Team], members: &[Member], bar: Rect, elapsed: Option<f32>, live: bool) -> Option<(usize, Rect)> {
        let names: Vec<Arc<egui::Galley>> = waiting.iter().map(|team| line(ui.painter(), &members[team.members[0]].face.name, theme::bold(13.0), theme::TEXT(), NAME)).collect();
        let wide: Vec<f32> = waiting.iter().zip(&names).map(|(team, name)| {
            let count = team.members.len();
            74.0 + name.size().x + count.min(DOTS) as f32 * 12.0 + if count > DOTS { 24.0 } else { 0.0 }
        }).collect();
        let all = wide.iter().sum::<f32>() + BETWEEN * waiting.len().saturating_sub(1) as f32;
        let room = bar.expand2(vec2(0.0, BELOW - 2.0));
        let mut clicked = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
            // The wheel turns it too: there is only one way to go.
            ui.style_mut().always_scroll_the_only_direction = true;
            let source = if live { egui::scroll_area::ScrollSource::ALL } else { egui::scroll_area::ScrollSource::NONE };
            egui::ScrollArea::horizontal().id_salt("teams").scroll_source(source).auto_shrink(false)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                let (inside, _) = ui.allocate_exact_size(vec2((all + 24.0).max(room.width()), room.height()), Sense::hover());
                let mut left = inside.center().x - all / 2.0;
                for (nth, ((team, name), wide)) in waiting.iter().zip(names).zip(wide).enumerate() {
                    let place = Rect::from_min_size(pos2(left, inside.center().y - PILL / 2.0), vec2(wide, PILL));
                    left += wide + BETWEEN;
                    // The one that leaves its place appears here as it arrives.
                    let seen = match (&self.teams.switch, elapsed) {
                        (Some(switch), Some(now)) if switch.old == members[team.members[0]].face.pane => part(now, GOING * 0.6, GOING),
                        _ => 1.0,
                    };
                    let asked = self.teams.switch.is_none() && self.probe_switch().is_some_and(|(at, _)| at == nth);
                    if self.team_pill(ui, team, members, name, place, seen) || asked {
                        clicked = Some((nth, place));
                    }
                }
            });
        });
        clicked
    }

    /// A team of the bar: its chief's name, and a dot for each member in the colour of its state. True when clicked.
    fn team_pill(&self, ui: &egui::Ui, team: &Team, members: &[Member], name: Arc<egui::Galley>, place: Rect, seen: f32) -> bool {
        let first = &members[team.members[0]];
        let asking = team.members.iter().filter(|at| members[**at].face.asking).count();
        let response = ui.interact(place, egui::Id::new(("apart", format!("{:?}", first.face.pane))), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("À part : {}{}", first.face.name, if asking > 0 { " (question)" } else { "" })));
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.14));
        let painter = faded(ui.painter(), seen);
        let shape = place.translate(vec2(0.0, -2.0 * lit));
        let round = if theme::is_plain() { theme::round(PILL / 2.0) } else { PILL / 2.0 };
        let fill = theme::mix(theme::CARD(), theme::HOVER(), lit);
        if theme::is_glass() {
            glass::pane(&painter, shape, round, fill, 0.45);
        } else {
            painter.rect_filled(shape, round, fill);
        }
        if asking > 0 {
            living_state(&painter, shape, round, Life::Asking, 0.0);
        } else {
            painter.rect_stroke(shape, round, Stroke::new(1.0, theme::mix(theme::HELD(), theme::ACCENT(), 0.6 * lit)), egui::StrokeKind::Inside);
        }
        let middle = shape.center().y;
        logo(&painter, pos2(shape.left() + 24.0, middle), 17.0, &first.face.kind);
        painter.galley(pos2(shape.left() + 40.0, middle - name.size().y / 2.0), name, theme::TEXT());
        let count = team.members.len();
        let mut x = shape.right() - 20.0;
        if count > DOTS {
            x = painter.text(pos2(x + 4.0, middle), egui::Align2::RIGHT_CENTER, format!("+{}", count - DOTS), FontId::proportional(12.0), theme::WEAK()).left() - 10.0;
        }
        for at in team.members.iter().take(DOTS).rev() {
            let face = &members[*at].face;
            painter.circle_filled(pos2(x, middle), 4.0, if face.asking { WAIT } else { face.colour });
            x -= 12.0;
        }
        let words = if first.role.is_empty() {
            first.face.state.clone()
        } else {
            let mut words = format!("{}\n{}", first.face.name, headcount(count - 1, asking));
            words += &format!("\n{} tokens\n\nClique pour voir cette équipe en grand.", short_count(team.members.iter().map(|at| members[*at].tokens()).sum()));
            words
        };
        let response = if words.is_empty() { response } else { response.on_hover_text(words) };
        response.clicked()
    }

    /// What the whole team spent and who waits, at the top right.
    fn total(&self, ui: &egui::Ui, team: &Team, members: &[Member], area: Rect) {
        let agents = team.members.iter().skip(1).filter(|at| members[**at].role != SCENE).count();
        if area.width() < 3.2 * CARD.x || agents == 0 {
            return;
        }
        let waiting = team.members.iter().filter(|at| members[**at].face.asking).count();
        let count = headcount(agents, waiting);
        let tokens = format!("Équipe : {} tokens", short_count(team.members.iter().map(|at| members[*at].tokens()).sum()));
        for (at, (text, colour)) in [(tokens, theme::WEAK()), (count, if waiting > 0 { wait_ink() } else { theme::WEAK() })].into_iter().enumerate() {
            ui.painter().text(area.right_top() + vec2(-12.0, 12.0 + 18.0 * at as f32), egui::Align2::RIGHT_TOP, text, FontId::proportional(12.5), colour);
        }
    }

    /// The ties, with the lights going along them: from a leader to whoever works
    /// for it, and back up once when one has finished. `grown` says how far each tie has come.
    fn ties(&mut self, ui: &egui::Ui, team: &Team, members: &[Member], cards: &[Rect], grown: &[f32], scale: f32) -> Vec<Light> {
        let time = self.drift(ui.ctx());
        let moving = self.moving();
        let breath = if moving { 0.5 - 0.5 * (time / WAIT_BREATH * std::f64::consts::TAU).cos() as f32 } else { 0.6 };
        let mut lights: Vec<Light> = Vec::new();
        for (at, leader) in team.leaders.iter().enumerate() {
            let (member, Some(leader)) = (&members[team.members[at]], leader) else { continue };
            let (colour, lit) = if member.face.asking {
                (WAIT, 0.3 + 0.6 * breath)
            } else if member.finished {
                (OK, 0.5)
            } else {
                (theme::HELD(), 1.0)
            };
            let path = tie(cards[*leader].center_bottom(), cards[at].center_top(), Stroke::new(1.6, colour.gamma_multiply(lit)));
            if grown[at] < 1.0 {
                // Still growing: down from its leader, its light at the end.
                let end = egui::emath::easing::cubic_out(grown[at]);
                if end > 0.0 {
                    let points: Vec<Pos2> = (0..=24).map(|step| path.sample(end * step as f32 / 24.0)).collect();
                    let tip = points[24];
                    ui.painter().line(points, Stroke::new(1.6, theme::mix(colour, theme::ACCENT(), 0.5)));
                    theme::glow(ui.painter(), tip, 26.0 * scale, theme::ACCENT(), 0.5);
                    ui.painter().circle_filled(tip, 3.0 * scale, theme::ACCENT());
                }
                continue;
            }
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

    /// One of the team, in its card at `place`, drawn at `shown` while it comes. True when clicked.
    fn member_card(&self, ui: &egui::Ui, member: &Member, place: Rect, shown: Rect, seen: f32, most: u64) -> bool {
        let face = &member.face;
        let response = ui.interact(place, egui::Id::new(("team", format!("{:?}", face.pane))), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{} : {}{}", member.role, face.name, if face.asking { " (question)" } else { "" })));
        if seen > 0.0 {
            self.paint_card(ui.ctx(), &faded(ui.painter(), seen), member, shown, most, response.hovered());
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

    /// The card itself, as large as `card` is.
    fn paint_card(&self, ctx: &egui::Context, painter: &egui::Painter, member: &Member, card: Rect, most: u64, hovered: bool) {
        let face = &member.face;
        let scale = card.width() / CARD.x;
        // Sizes by quarters of a point: few of them while it grows.
        let sized = |size: f32| (size * scale * 4.0).round().max(4.0) / 4.0;
        if face.asking && self.drift(ctx) > 0.0 {
            Clock::of(ctx).again(ctx, LOGO_FRAME);
        }
        let edge = if face.asking { WAIT } else if member.finished { OK.gamma_multiply(0.55) } else { theme::HELD() };
        let round = theme::round(11.0) * scale;
        painter.rect(card, round, if hovered { theme::HOVER() } else { theme::CARD() }, Stroke::new(1.2, edge), egui::StrokeKind::Inside);
        living_state(painter, card, round, face.life, self.drift(ctx));
        if member.role == SCENE {
            self.paint_scene(painter, member, card);
            return;
        }
        // From the card's corner, at its usual size.
        let at = |x: f32, y: f32| card.min + vec2(x, y) * scale;
        let (left, right) = (13.0, CARD.x - 13.0);
        let small = || FontId::proportional(sized(11.5));
        let write = |spot: Pos2, text: &str, font: FontId, colour: Color32, room: f32| {
            let text = line(painter, text, font, colour, room * scale);
            painter.galley(spot - vec2(0.0, text.size().y / 2.0), text, colour);
        };
        logo(painter, at(left + 9.0, 24.0), 19.0 * scale, &face.kind);
        let room = right - left - 28.0;
        write(at(left + 28.0, 17.0), &face.name, theme::bold(sized(13.5)), theme::TEXT(), if face.asking { room - 32.0 } else { room });
        if face.asking {
            dots(painter, at(right - 2.0, 17.0), self.drift(ctx), scale);
        }
        write(at(left + 28.0, 34.0), if face.model.is_empty() { "Modèle pas encore connu" } else { &face.model }, small(), theme::WEAK(), room);
        self.sign(painter, egui::Id::new(("team sign", format!("{:?}", face.pane))), at(left + 6.0, 54.0), 14.0 * scale, member.sign());
        let counted = face.steps.as_ref().map_or(0.0, |steps| self.steps_count(painter, at(right, 54.0), steps, sized(11.5)) / scale);
        write(at(left + 18.0, 54.0), &member.doing, small(), if face.asking { wait_ink() } else { theme::TEXT() }, right - left - 18.0 - counted);
        let across = egui::Rangef::new(at(left, 0.0).x, at(right, 0.0).x);
        match &face.steps {
            Some(steps) => progress_line(painter, across, at(0.0, 68.0).y, steps, face.working, self.progress_time(ctx, face.working)),
            None => { painter.hline(across, at(0.0, 68.0).y, Stroke::new(1.0, theme::EDGE())); }
        }
        let tokens = if member.spent.is_some() { short_count(member.tokens()) } else { "–".to_owned() };
        let number = painter.text(at(left, 82.0), egui::Align2::LEFT_CENTER, tokens, theme::bold(sized(13.0)), theme::TEXT());
        painter.text(pos2(number.right() + 5.0 * scale, at(0.0, 82.5).y), egui::Align2::LEFT_CENTER, "tokens", small(), theme::WEAK());
        let bar = Rect::from_min_max(at(left, 94.0), at(right, 97.0));
        painter.rect_filled(bar, 1.5, theme::EDGE());
        if member.tokens() > 0 {
            let part = (member.tokens() as f32 / most.max(1) as f32).clamp(0.02, 1.0);
            painter.rect_filled(bar.with_max_x(bar.left() + bar.width() * part), 1.5, theme::WEAK());
        }
        painter.text(at(left, 114.0), egui::Align2::LEFT_CENTER, format!("{} · {}", member.role, duration(member.worked)), small(), theme::WEAK());
        if let Some((added, removed)) = member.lines.filter(|lines| *lines != (0, 0)) {
            let gone = painter.text(at(right, 114.0), egui::Align2::RIGHT_CENTER, format!("−{removed}"), small(), BAD);
            painter.text(pos2(gone.left() - 5.0 * scale, gone.center().y), egui::Align2::RIGHT_CENTER, format!("+{added}"), small(), OK);
        }
    }
}

/// Where the scene's picture goes in Blender's card.
fn scene_place(card: Rect) -> Rect {
    let scale = card.width() / CARD.x;
    Rect::from_min_max(card.min + vec2(SCENE_EDGE, SCENE_TOP) * scale, card.max - vec2(SCENE_EDGE, SCENE_EDGE) * scale)
}

/// The same painter, what it draws more or less seen.
fn faded(painter: &egui::Painter, seen: f32) -> egui::Painter {
    let mut painter = painter.clone();
    painter.multiply_opacity(seen);
    painter
}

/// A card as small as the bar, in the middle of its team's place there.
fn small(spot: Rect) -> Rect {
    Rect::from_center_size(spot.center(), CARD * (PILL / CARD.y))
}

/// How many agents a chief has, and how many wait for the player.
fn headcount(agents: usize, waiting: usize) -> String {
    let count = match agents { 0 => "Aucun agent".to_owned(), 1 => "1 agent".to_owned(), many => format!("{many} agents") };
    count + &match waiting { 0 => String::new(), 1 => ", 1 t'attend".to_owned(), many => format!(", {many} t'attendent") }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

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

    /// A team is seen whole, whatever its size, and as large as the window allows.
    #[test]
    fn a_task_over_stays_so_once_seen() {
        let view = |working: bool, done: usize| json!({"alive": true, "working": working, "waiting": false, "asking": false, "spent": {"steps": {"done": done, "total": 5, "title": ""}}});
        assert!(task_over(&view(false, 5), 155), "seen, and still over");
        assert!(!task_over(&view(true, 5), 155), "at work again");
        assert!(!task_over(&view(false, 3), 155), "stopped on the way");
        let plain = json!({"alive": true, "working": false, "asking": false});
        assert!(task_over(&plain, 155) && !task_over(&plain, 0), "without a list: once it has worked");
        assert!(!task_over(&json!({"alive": false}), 155), "closed");
    }

    #[test]
    fn a_team_is_shown_whole() {
        let large: Vec<Option<usize>> = [vec![None], vec![Some(0); 13], vec![Some(3); 4]].concat();
        for size in [vec2(560.0, 400.0), vec2(1100.0, 700.0), vec2(2200.0, 1200.0)] {
            let area = Rect::from_min_size(pos2(300.0, 90.0), size);
            for leaders in [&vec![None], &vec![None, Some(0), Some(1)], &large] {
                let (cards, scale) = fit(leaders, area);
                assert!(cards.iter().all(|card| area.expand(0.5).contains_rect(*card)), "{size:?} {scale} {cards:?}");
            }
        }
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 700.0));
        let (five, _) = fit(&[vec![None], vec![Some(0); 5]].concat(), area);
        assert!(five[1..].iter().all(|card| card.top() == five[1].top()), "in one row, a little smaller");
        assert!(fit(&[None], area).1 == LARGEST && fit(&large, area).1 < 1.0);
    }

    /// Each team has one at its top; its members appear after whoever leads them.
    #[test]
    fn teams_are_apart_and_unfold_from_their_chief() {
        let found = teams(&[None, Some(0), None, Some(2), Some(3), Some(0), None]);
        assert_eq!(found.iter().map(|team| team.members.clone()).collect::<Vec<_>>(), [vec![0, 1, 5], vec![2, 3, 4], vec![6]]);
        assert_eq!(found[1].leaders, [None, Some(0), Some(1)]);
        let starts = starts(&found[1].leaders);
        assert!(starts[0] == 0.0 && starts[0] < starts[1] && starts[1] < starts[2]);
        assert!(teams(&[Some(1), Some(0)]).is_empty(), "never without end");
    }
}
