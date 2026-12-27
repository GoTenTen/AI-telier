//! What a session is doing, as a small sign that its shape alone tells: a bubble when
//! it asks something, an open ring that turns while it works, a tick once it is done, a
//! triangle for an error, two bars in pause, a dot when it is only open.
//!
//! Any of them becomes any other: they are all made of the same parts (`Parts`), a line in
//! two halves, a short bar and three dots, which go from their place in one to their place
//! in the other. Only work done, and taken up again, have a move of their own.

use egui::{Pos2, Shape, Stroke, pos2};

use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Sign {
    Asks,
    Works,
    Done,
    Failed,
    Paused,
    Ready,
}

/// How much of the ring there is while it works, and how long one turn takes.
const OPEN: f32 = 0.72;
const TURN: f64 = 1.3;
/// The three dots of a question hop one after the other, like someone about to speak: how
/// long a round takes, how much later each one goes, and how high. High enough to be seen
/// in the smallest signs, where only a change of light is not.
const ROUND: f64 = 1.5;
const LATER: f64 = 0.17;
const HOP: f32 = 2.9;
/// They hop from a little lower than where they stand still.
const LOW: f32 = 1.0;
/// How small the tick is inside the ring.
const INSIDE: f32 = 0.62;

/// The sign shown at a place, on its way from one to another. A change on the way does not
/// wait: back to the one it left, the move goes backwards; to a third, it goes on from what
/// is drawn just then (`held`).
#[derive(Clone)]
struct Shown {
    from: Sign,
    to: Sign,
    held: Option<Arc<Drawn>>,
    since: f64,
    /// Going back, from how far along the move, in seconds.
    back: Option<f32>,
    /// Since when its ring turns, on the clock of what moves, and where it was when it stopped.
    turns: f64,
    turned: f32,
}

impl Shown {
    fn at_rest(sign: Sign, now: f64) -> Self {
        Self { from: sign, to: sign, held: None, since: now, back: None, turns: 0.0, turned: 0.0 }
    }

    fn resting(&self) -> bool {
        self.from == self.to && self.held.is_none() && self.back.is_none()
    }

    /// The sign it goes to.
    fn goal(&self) -> Sign {
        if self.back.is_some() { self.from } else { self.to }
    }

    /// How far along its move, in seconds.
    fn along(&self, now: f64) -> f32 {
        let gone = (now - self.since) as f32;
        self.back.map_or(gone, |from| from - gone)
    }

    fn moves(&self, now: f64) -> bool {
        let along = self.along(now);
        (self.from != self.to || self.held.is_some()) && along < theme::lasts(length(self.from, self.to)) && (self.back.is_none() || along > 0.0)
    }

    /// Where its ring is: it stands still while it becomes something else than a tick.
    fn ring(&self, time: f64) -> f32 {
        let stops = self.from != self.to && self.from == Sign::Works && self.to != Sign::Done && self.held.is_none();
        if stops { self.turned } else { turned(time - self.turns) }
    }

    fn drawn(&self, now: f64, time: f64) -> Drawn {
        Drawn::becoming(self.from, self.to, self.held.as_deref(), self.along(now), self.ring(time))
    }

    /// Goes to `sign` from now on; `time` is the clock of what turns.
    fn go(self, sign: Sign, now: f64, time: f64) -> Self {
        if self.resting() && sign == self.to {
            return self;
        }
        if !self.moves(now) {
            let goal = self.goal();
            let mut rest = Self { turns: self.turns, ..Self::at_rest(goal, now) };
            if self.back.is_some() && goal == Sign::Works && self.to != Sign::Done {
                // Its ring goes on from where it stopped.
                rest.turns = time - self.turned as f64 * TURN;
            }
            if sign == goal {
                return rest;
            }
            // A ring that is born starts from the top, a little later; one that stops, from where it is.
            let turns = if sign == Sign::Works { time + 0.3 } else { rest.turns };
            return Self { to: sign, turned: turned(time - rest.turns), turns, ..rest };
        }
        if sign == self.goal() {
            return self;
        }
        let along = self.along(now);
        if self.held.is_none() && sign == self.from {
            return Self { back: Some(along), since: now, ..self };
        }
        if self.back.is_some() && sign == self.to {
            return Self { back: None, since: now - along as f64, ..self };
        }
        let turns = if sign == Sign::Works { time + 0.3 } else { self.turns };
        Self { held: Some(Arc::new(self.drawn(now, time))), from: self.goal(), to: sign, since: now, back: None, turns, turned: 0.0 }
    }
}

/// How high a dot of a question is, from 0 to 1; `time` is 0 with nothing moving.
fn hop(time: f64, dot: usize) -> f32 {
    let along = (time - dot as f64 * LATER).rem_euclid(ROUND) / ROUND;
    if time > 0.0 && along < 0.42 { (along / 0.42 * std::f64::consts::PI).sin() as f32 } else { 0.0 }
}

/// `value` between two moments, from 0 to 1, soft at both ends.
fn between(value: f32, start: f32, end: f32) -> f32 {
    let t = ((value - start) / (end - start)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The same, going a little past its end before it settles.
fn springing(value: f32, start: f32, end: f32) -> f32 {
    // Not at full speed at once.
    let t = ((value - start) / (end - start)).clamp(0.0, 1.0).powf(1.35) - 1.0;
    1.0 + 2.2 * t * t * t + 1.2 * t * t
}

/// How long a sign takes to become another, in seconds.
fn length(from: Sign, to: Sign) -> f32 {
    match (from, to) {
        (Sign::Works, Sign::Done) => 1.1,
        (Sign::Done, Sign::Works) => 1.15,
        // A little shake at the end.
        (_, Sign::Failed) => 0.85,
        _ => MORPH,
    }
}

const MORPH: f32 = 0.7;
/// How many points a half of the line has.
const HALF: usize = 32;
type Point = (f32, f32);

fn mixed(a: Point, b: Point, t: f32) -> Point {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// `count` points along a line, as far from each other.
fn spread(line: &[Point], count: usize) -> Vec<Point> {
    let far = |a: Point, b: Point| (b.0 - a.0).hypot(b.1 - a.1);
    let whole: f32 = line.windows(2).map(|p| far(p[0], p[1])).sum();
    (0..count).map(|at| {
        let mut left = whole * at as f32 / (count - 1) as f32;
        for pair in line.windows(2) {
            let long = far(pair[0], pair[1]);
            if left <= long && long > 0.0 {
                return mixed(pair[0], pair[1], left / long);
            }
            left -= long;
        }
        line[line.len() - 1]
    }).collect()
}

/// A share of the ring, clockwise from where it has turned to.
fn arc(share: f32, turned: f32, radius: f32) -> Vec<Point> {
    let steps = (share * 40.0).ceil().max(1.0) as usize;
    (0..=steps).map(|step| {
        let (sin, cos) = (std::f32::consts::TAU * (turned + share * step as f32 / steps as f32)).sin_cos();
        (8.0 + radius * sin, 8.0 - radius * cos)
    }).collect()
}

/// The bubble's outline, clockwise from the middle of its top: round corners, its tail at the bottom left.
fn bubble() -> Vec<Point> {
    let mut points = vec![(8.0, 2.5)];
    for (x, y, from) in [(12.0, 4.5, 0.0f32), (12.0, 9.0, 1.0), (4.0, 9.0, 2.0), (4.0, 4.5, 3.0)] {
        if from == 2.0 {
            points.extend([(8.0, 11.0), (4.8, 13.8), (4.8, 11.0)]);
        }
        for step in 0..=5 {
            let (sin, cos) = ((from + step as f32 / 5.0) * std::f32::consts::FRAC_PI_2).sin_cos();
            points.push((x + 2.0 * sin, y - 2.0 * cos));
        }
    }
    points.push((8.0, 2.5));
    points
}

const TRIANGLE: [Point; 4] = [(8.0, 1.8), (14.5, 13.8), (1.5, 13.8), (8.0, 1.8)];

/// What a sign is made of, the same parts for all: its line in two halves, clockwise from the
/// top, the bar of an error, and three dots with their radius.
#[derive(Clone)]
struct Parts {
    halves: [Vec<Point>; 2],
    /// Whether the two halves make one outline, closed.
    closed: bool,
    bar: [Point; 2],
    /// How thick the bar is, of the usual.
    barred: f32,
    dots: [(Point, f32); 3],
    width: f32,
}

impl Parts {
    fn of(sign: Sign, turned: f32) -> Self {
        let middle = (8.0, 8.0);
        // The bar waits, without length, where the dots are.
        let one = |place: Point, radius: f32| ([place; 2], [(place, radius); 3]);
        let (line, closed, (bar, dots), width) = match sign {
            Sign::Asks => (bubble(), true, ([(8.0, 6.8); 2], [5.0, 8.0, 11.0].map(|x| ((x, 6.8), 1.0))), 0.88),
            Sign::Works => (arc(OPEN, turned, 6.0), false, one(middle, 2.0), 1.0),
            Sign::Done => (vec![(13.5, 4.2), (6.2, 12.2), (2.5, 8.5)], false, one(middle, 0.0), 1.0),
            Sign::Failed => (TRIANGLE.to_vec(), true, ([(8.0, 6.4), (8.0, 9.4)], [((8.0, 11.7), 0.95); 3]), 0.94),
            // One half for each.
            Sign::Paused => {
                let halves = [spread(&[(10.5, 4.0), (10.5, 12.0)], HALF), spread(&[(5.5, 12.0), (5.5, 4.0)], HALF)];
                let (bar, dots) = one(middle, 0.0);
                return Self { halves, closed: false, bar, barred: 0.0, dots, width: 1.0 };
            }
            // Its outline is hidden under the edge of the dot.
            Sign::Ready => (arc(1.0, 0.0, 3.1), true, one(middle, 4.0), 1.0),
        };
        Self { halves: halves(&line), closed, bar, barred: if sign == Sign::Failed { 1.0 } else { 0.0 }, dots, width }
    }

    /// A line and a dot in the middle: a ring, or a tick.
    fn simple(line: &[Point], dot: f32, width: f32) -> Self {
        Self { halves: halves(line), closed: false, bar: [(8.0, 8.0); 2], barred: 0.0, dots: [((8.0, 8.0), dot); 3], width }
    }
}

fn halves(line: &[Point]) -> [Vec<Point>; 2] {
    let all = spread(line, 2 * HALF - 1);
    [all[..HALF].to_vec(), all[HALF - 1..].to_vec()]
}

/// The tick from a part of its length to another, `scale` its size around the middle; from its
/// long end, as the other lines go.
fn tick(start: f32, end: f32, scale: f32) -> Vec<Point> {
    let (a, b, c) = ((2.5, 8.5), (6.2, 12.2), (13.5, 4.2));
    // Where it bends, along its length.
    const BEND: f32 = 0.326;
    let on = |t: f32| if t < BEND { mixed(a, b, t / BEND) } else { mixed(b, c, (t - BEND) / (1.0 - BEND)) };
    let mut points = vec![on(end)];
    if start < BEND && end > BEND {
        points.push(b);
    }
    points.push(on(start));
    points.into_iter().map(|(x, y)| (8.0 + (x - 8.0) * scale, 8.0 + (y - 8.0) * scale)).collect()
}

/// One moment of a sign that becomes another: all that is drawn, so that it can go
/// anywhere else from there.
#[derive(Clone)]
struct Drawn {
    parts: Parts,
    colour: Color32,
    /// A ring besides, where it has turned to, its colour and how strong it is.
    ring: Option<(f32, Color32, f32)>,
    /// How far to the side.
    shake: f32,
}

impl Drawn {
    /// `now` seconds after `from`, or what was `held`, began to become `to`.
    fn becoming(from: Sign, to: Sign, held: Option<&Drawn>, now: f32, turned: f32) -> Self {
        let (old, new) = (held.map_or(from.ink(), |held| held.colour), to.ink());
        match (from, to) {
            (Sign::Works, Sign::Done) if held.is_none() => {
                // The ring closes, turning green; the tick draws itself in it, then takes its place.
                let closed = between(now, 0.0, 0.38);
                let colour = theme::mix(old, new, closed);
                let share = OPEN + (1.0 - OPEN) * closed;
                if now < 0.4 {
                    return Self { parts: Parts::simple(&arc(share, turned, 6.0), 2.0 * (1.0 - between(now, 0.0, 0.32)), 1.0), colour, ring: None, shake: 0.0 };
                }
                let grown = between(now, 0.76, 1.1);
                let scale = INSIDE + (1.0 - INSIDE) * grown;
                Self { parts: Parts::simple(&tick(0.0, between(now, 0.36, 0.76).max(0.02), scale), 0.0, scale), colour: new, ring: Some((turned, new, 1.0 - grown)), shake: 0.0 }
            }
            (Sign::Done, Sign::Works) if held.is_none() => {
                // The tick goes back into its ring and slips away by its end; a dot is born
                // there, and the ring opens, blue again, already turning.
                let small = between(now, 0.0, 0.32);
                let colour = theme::mix(old, new, between(now, 0.5, 0.9));
                let dot = if now > 0.48 { 2.0 * springing(now, 0.48, 0.9) } else { 0.0 };
                let gone = between(now, 0.28, 0.6);
                if gone < 0.98 {
                    let scale = 1.0 - (1.0 - INSIDE) * small;
                    return Self { parts: Parts::simple(&tick(gone, 1.0, scale), dot, scale), colour, ring: Some((turned, colour, small)), shake: 0.0 };
                }
                Self { parts: Parts::simple(&arc(1.0 - (1.0 - OPEN) * between(now, 0.6, 1.15), turned, 6.0), dot, 1.0), colour, ring: None, shake: 0.0 }
            }
            _ => {
                // A ring that stops goes back to the top on the way, by the shorter side.
                let ended = if from == Sign::Works { turned + (turned.round() - turned) * between(now, 0.0, MORPH * 0.7) } else { turned };
                let (a, b) = (held.map_or_else(|| Parts::of(from, ended), |held| held.parts.clone()), Parts::of(to, turned));
                // A line that opens or closes goes one end first; an outline stays whole.
                let late = if a.closed && b.closed { 0.0 } else { 0.16 };
                let along = |at: usize| {
                    let start = late * at as f32 / (2 * HALF) as f32;
                    springing(now, start, start + MORPH - late)
                };
                let halves = [0, 1].map(|half| a.halves[half].iter().zip(&b.halves[half]).enumerate().map(|(at, (old, new))| mixed(*old, *new, along(half * (HALF - 1) + at))).collect());
                let all = springing(now, 0.0, MORPH);
                let (sooner, later) = (between(now, 0.0, 0.3), between(now, 0.05, 0.3));
                let dots = [0, 1, 2].map(|at| {
                    let (old, new) = (a.dots[at], b.dots[at]);
                    // One that goes away does so first.
                    let sized = if new.1 == 0.0 { between(now, 0.0, 0.22) } else { all };
                    (mixed(old.0, new.0, all), old.1 + (new.1 - old.1) * sized)
                });
                let parts = Parts {
                    halves, dots,
                    closed: a.closed && b.closed,
                    bar: [0, 1].map(|end| mixed(a.bar[end], b.bar[end], all)),
                    barred: a.barred + (b.barred - a.barred) * if b.barred > 0.0 { sooner } else { later },
                    width: a.width + (b.width - a.width) * between(now, 0.0, MORPH),
                };
                // An error says no.
                let no = if to == Sign::Failed { let t = ((now - 0.45) / 0.4).clamp(0.0, 1.0); 0.9 * (1.0 - t) * (t * 3.0 * std::f32::consts::PI).sin() } else { 0.0 };
                let left = 1.0 - between(now, 0.0, 0.25);
                let ring = held.and_then(|held| held.ring).map(|(turned, colour, strength)| (turned, colour, strength * left)).filter(|ring| ring.2 > 0.01);
                Self { parts, colour: theme::mix(old, new, between(now, 0.08, 0.42)), ring, shake: no + held.map_or(0.0, |held| held.shake * left) }
            }
        }
    }
}

impl Sign {
    /// Its colour, dark enough to be read on the light theme.
    pub(super) fn ink(self) -> Color32 {
        let (dark, light) = match self {
            Sign::Asks => (WAIT, Color32::from_rgb(125, 82, 0)),
            Sign::Works => (Color32::from_rgb(138, 162, 255), Color32::from_rgb(58, 82, 180)),
            Sign::Done | Sign::Ready => (OK, Color32::from_rgb(31, 107, 56)),
            Sign::Failed => (BAD, Color32::from_rgb(165, 50, 42)),
            Sign::Paused => return theme::WEAK(),
        };
        if theme::is_light() { light } else { dark }
    }

    /// For a screen reader, and under the pointer.
    pub(super) fn said(self) -> &'static str {
        match self {
            Sign::Asks => "te pose une question",
            Sign::Works => "travaille",
            Sign::Done => "a fini",
            Sign::Failed => "en erreur",
            Sign::Paused => "en pause",
            Sign::Ready => "ouverte",
        }
    }
}

/// Where and how a sign is drawn: its middle, half its side, how strong.
struct Pen<'a> {
    painter: &'a egui::Painter,
    centre: Pos2,
    unit: f32,
    alpha: f32,
}

impl Pen<'_> {
    /// A place of the drawing, which goes from 0 to 16 both ways, `scale` around its middle.
    fn at(&self, x: f32, y: f32, scale: f32) -> Pos2 {
        self.centre + vec2(x - 8.0, y - 8.0) * self.unit * scale
    }

    fn stroke(&self, colour: Color32, scale: f32) -> Stroke {
        Stroke::new(1.7 * self.unit * scale, colour.gamma_multiply(self.alpha))
    }

    /// `thick` is its share of the usual thickness.
    fn line(&self, points: &[Point], colour: Color32, thick: f32) {
        self.placed(points.iter().map(|(x, y)| self.at(*x, *y, 1.0)).collect(), self.stroke(colour, thick));
    }

    fn placed(&self, points: Vec<Pos2>, stroke: Stroke) {
        // Round ends.
        for end in [points.first(), points.last()].into_iter().flatten() {
            self.painter.circle_filled(*end, stroke.width * 0.45, stroke.color);
        }
        self.painter.add(Shape::line(points, stroke));
    }

    fn dot(&self, x: f32, y: f32, radius: f32, colour: Color32) {
        if radius > 0.0 {
            self.painter.circle_filled(self.at(x, y, 1.0), radius * self.unit, colour.gamma_multiply(self.alpha));
        }
    }

    /// A share of the ring, from where it has turned to.
    fn ring(&self, share: f32, turned: f32, colour: Color32, strength: f32) {
        if share <= 0.01 || strength <= 0.01 {
            return;
        }
        let colour = colour.gamma_multiply(strength);
        if share >= 0.995 {
            self.painter.circle_stroke(self.centre, 6.0 * self.unit, self.stroke(colour, 1.0));
            return;
        }
        self.line(&arc(share, turned, 6.0), colour, 1.0);
    }

    /// A sign at rest; `time` makes its dots hop, 0 with nothing moving, `high` of their height.
    fn sign(&self, sign: Sign, turned: f32, time: f64, high: f32) {
        let scale = 1.0;
        let ink = sign.ink();
        match sign {
            Sign::Asks => {
                let points = bubble()[1..].iter().take_while(|p| **p != (8.0, 2.5)).map(|(x, y)| self.at(*x, *y, scale)).collect();
                self.painter.add(Shape::closed_line(points, self.stroke(ink, 0.88 * scale)));
                for dot in 0..3 {
                    let up = hop(time, dot);
                    let lit = if time > 0.0 { 0.75 + 0.25 * up } else { 1.0 };
                    let lit = 1.0 + (lit - 1.0) * high;
                    self.painter.circle_filled(self.at(5.0 + 3.0 * dot as f32, 6.8 + (LOW - HOP * up) * high, scale), 1.1 * self.unit * scale, ink.gamma_multiply(self.alpha * lit));
                }
            }
            Sign::Works => {
                self.ring(OPEN, turned, ink, 1.0);
                self.dot(8.0, 8.0, 2.0 * scale, ink);
            }
            Sign::Done => self.line(&tick(0.0, 1.0, 1.0), ink, 1.0),
            Sign::Failed => {
                let points = TRIANGLE[..3].iter().map(|(x, y)| self.at(*x, *y, scale)).collect();
                self.painter.add(Shape::closed_line(points, self.stroke(ink, 0.94 * scale)));
                self.line(&[(8.0, 6.4), (8.0, 9.4)], ink, scale);
                self.painter.circle_filled(self.at(8.0, 11.7, scale), 0.95 * self.unit * scale, ink.gamma_multiply(self.alpha));
            }
            Sign::Paused => {
                self.line(&[(5.5, 4.0), (5.5, 12.0)], ink, scale);
                self.line(&[(10.5, 4.0), (10.5, 12.0)], ink, scale);
            }
            Sign::Ready => self.dot(8.0, 8.0, 4.0 * scale, ink),
        }
    }

    fn moment(&self, drawn: &Drawn) {
        let pen = Pen { centre: self.centre + vec2(drawn.shake * self.unit, 0.0), ..*self };
        let parts = &drawn.parts;
        if let Some((turned, colour, strength)) = drawn.ring {
            pen.ring(1.0, turned, colour, strength);
        }
        for half in &parts.halves {
            pen.line(half, drawn.colour, parts.width);
        }
        if parts.barred > 0.02 {
            pen.line(&parts.bar, drawn.colour, parts.barred);
        }
        for ((x, y), radius) in parts.dots {
            pen.dot(x, y, radius, drawn.colour);
        }
    }
}

fn turned(time: f64) -> f32 {
    (time.max(0.0) / TURN).rem_euclid(1.0) as f32
}

impl App {
    /// The sign of `who` around `centre`, `side` wide. It moves on its own while it works or
    /// asks, and when it changes; nothing moves without effects.
    pub(super) fn sign(&self, painter: &egui::Painter, who: egui::Id, centre: Pos2, side: f32, sign: Sign) {
        let ctx = painter.ctx();
        let time = self.progress_time(ctx, matches!(sign, Sign::Works | Sign::Asks));
        let now = ctx.input(|i| i.time);
        let id = who.with("sign");
        let mut shown = ctx.data(|d| d.get_temp::<Shown>(id)).unwrap_or_else(|| Shown::at_rest(sign, now)).go(sign, now, time);
        // A probe shows one moment of a change: ATELIER_PROBE_SIGN="done,works,0.4".
        if self.probe.is_some() && let Ok(told) = std::env::var("ATELIER_PROBE_SIGN") {
            let named = |name: &str| [Sign::Asks, Sign::Works, Sign::Done, Sign::Failed, Sign::Paused, Sign::Ready].into_iter().find(|s| format!("{s:?}").eq_ignore_ascii_case(name));
            if let [from, to, at] = told.split(',').collect::<Vec<_>>()[..] && let (Some(from), Some(to), Ok(at)) = (named(from), named(to), at.parse()) {
                let at: f64 = at;
                shown = Shown { to, since: now - at, ..Shown::at_rest(from, now) };
            }
        }
        let pen = Pen { painter, centre, unit: side / 16.0, alpha: 1.0 };
        if shown.moves(now) {
            let mut drawn = shown.drawn(now, time);
            if shown.from == Sign::Asks && shown.held.is_none() {
                // Its dots come down from where they were.
                let left = 1.0 - between(shown.along(now), 0.0, 0.25);
                for (dot, place) in drawn.parts.dots.iter_mut().enumerate() {
                    place.0.1 += (LOW - HOP * hop(time, dot)) * left;
                }
            }
            pen.moment(&drawn);
            ctx.request_repaint();
        } else {
            shown = shown.go(sign, now, time);
            pen.sign(shown.goal(), shown.ring(time), time, between((now - shown.since) as f32, 0.0, 0.5));
        }
        ctx.data_mut(|d| d.insert_temp(id, shown));
    }
}

impl App {
    /// Every sign becoming every other, eight moments each, over the page: for a probe's
    /// picture, with ATELIER_PROBE_SIGNS=1.
    pub(super) fn signs_sheet(&self, ctx: &egui::Context) {
        if self.probe.is_none() || std::env::var("ATELIER_PROBE_SIGNS").is_err() {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("signs")));
        painter.rect_filled(ctx.content_rect(), 0.0, theme::CARD());
        let all = [Sign::Asks, Sign::Works, Sign::Done, Sign::Failed, Sign::Paused, Sign::Ready];
        let pairs = all.iter().flat_map(|from| all.iter().filter(move |to| *to != from).map(move |to| (*from, *to)));
        for (at, (from, to)) in pairs.enumerate() {
            let corner = pos2(40.0 + (at % 3) as f32 * 455.0, 44.0 + (at / 3) as f32 * 84.0);
            for moment in 0..8 {
                let pen = Pen { painter: &painter, centre: corner + vec2(moment as f32 * 54.0, 0.0), unit: 2.6, alpha: 1.0 };
                match moment {
                    0 => pen.sign(from, 0.3, 0.0, 1.0),
                    7 => pen.sign(to, 0.1, 0.0, 1.0),
                    _ => pen.moment(&Drawn::becoming(from, to, None, length(from, to) * moment as f32 / 7.0, if from == Sign::Works { 0.3 } else { 0.1 })),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far the furthest point goes from one moment to another.
    fn gap(a: &Drawn, b: &Drawn) -> f32 {
        let far = |p: &Point, q: &Point| (p.0 - q.0).hypot(p.1 - q.1);
        let lines = a.parts.halves.iter().flatten().zip(b.parts.halves.iter().flatten()).map(|(p, q)| far(p, q));
        let dots = a.parts.dots.iter().zip(&b.parts.dots).map(|(p, q)| (p.1 - q.1).abs());
        lines.chain(dots).fold((a.shake - b.shake).abs(), f32::max)
    }

    #[test]
    fn a_change_on_the_way_goes_on_from_what_is_drawn() {
        let all = [Sign::Asks, Sign::Works, Sign::Done, Sign::Failed, Sign::Paused, Sign::Ready];
        for from in all {
            for to in all.into_iter().filter(|to| *to != from) {
                for then in all.into_iter().filter(|then| *then != to) {
                    for at in [0.1, 0.25, 0.41, 0.55] {
                        let start = Shown { turns: 0.0, ..Shown::at_rest(from, 10.0) }.go(to, 10.0, 10.0);
                        let now = 10.0 + at;
                        let turned = start.clone().go(then, now, now);
                        assert_eq!(turned.goal(), then);
                        let jump = gap(&start.drawn(now, now), &turned.drawn(now + 0.001, now + 0.001));
                        assert!(jump < 0.2, "{from:?} to {to:?}, then {then:?} at {at}: {jump}");
                        // And it gets there.
                        let end = turned.go(then, now + 3.0, now + 3.0);
                        assert!(!end.moves(now + 3.0) && end.goal() == then && end.held.is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn at_rest_the_ring_turns_and_the_dots_hop_in_turn() {
        let works = Shown::at_rest(Sign::Works, 1.0).go(Sign::Works, 2.0, 2.0);
        assert_eq!(works.since, 1.0, "at rest since the start");
        assert!((works.ring(2.0) - works.ring(2.3)).abs() > 0.1);
        let highest = |dot| (0..150).max_by(|a, b| hop(3.0 + *a as f64 / 100.0, dot).total_cmp(&hop(3.0 + *b as f64 / 100.0, dot))).unwrap();
        assert!(highest(0) < highest(1) && highest(1) < highest(2));
        // Inside the bubble, whose edge is at 2.5, and at least a pixel and a half in the smallest.
        assert!(6.8 + LOW - HOP - 1.1 > 2.5 + 0.75 && HOP * 14.0 / 16.0 > 1.5);
        assert_eq!(hop(0.0, 0), 0.0, "nothing moves");
    }

    #[test]
    fn a_change_starts_and_ends_on_the_signs_themselves() {
        assert_eq!((between(0.0, 0.3, 0.6), between(0.6, 0.3, 0.6)), (0.0, 1.0));
        assert!(springing(0.0, 0.0, 1.0).abs() < 0.001 && (springing(1.0, 0.0, 1.0) - 1.0).abs() < 0.001);
        assert!((0..100).any(|t| springing(t as f32 / 100.0, 0.0, 1.0) > 1.01), "a little past its end");
        // Every sign has all the parts, and goes from each to each.
        let all = [Sign::Asks, Sign::Works, Sign::Done, Sign::Failed, Sign::Paused, Sign::Ready];
        for sign in all {
            let parts = Parts::of(sign, 0.3);
            assert!(parts.halves.iter().all(|half| half.len() == HALF), "{sign:?}");
            assert!(parts.halves.iter().flatten().all(|(x, y)| (1.0..=15.0).contains(x) && (1.0..=15.0).contains(y)), "{sign:?} stays in its place");
            let (first, last) = (parts.halves[0][0], parts.halves[1][HALF - 1]);
            assert_eq!(parts.closed, (first.0 - last.0).hypot(first.1 - last.1) < 0.01, "{sign:?}");
            for to in all.into_iter().filter(|to| *to != sign) {
                assert!(length(sign, to) >= MORPH);
            }
        }
        // The longest moves are over when their time is.
        assert!(length(Sign::Works, Sign::Done) >= 1.1 && length(Sign::Done, Sign::Works) >= 1.15);
    }
}
