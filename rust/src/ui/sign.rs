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
const BREATH: f64 = 1.8;
/// How small the tick is inside the ring.
const INSIDE: f32 = 0.62;

/// The sign shown at a place, and the one it comes from.
#[derive(Clone, Copy)]
struct Shown {
    from: Sign,
    to: Sign,
    since: f64,
    /// Since when its ring turns, on the clock of what moves, and where it was when it stopped.
    turns: f64,
    turned: f32,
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
struct Parts {
    halves: [Vec<Point>; 2],
    /// Whether the two halves make one outline, closed.
    closed: bool,
    bar: [Point; 2],
    dots: [(Point, f32); 3],
    width: f32,
}

impl Parts {
    fn of(sign: Sign, turned: f32) -> Self {
        let halves = |line: &[Point]| {
            let all = spread(line, 2 * HALF - 1);
            [all[..HALF].to_vec(), all[HALF - 1..].to_vec()]
        };
        let middle = (8.0, 8.0);
        // The bar waits, without length, where the dots are.
        let one = |place: Point, radius: f32| ([place; 2], [(place, radius); 3]);
        let (line, closed, (bar, dots), width) = match sign {
            Sign::Asks => (bubble(), true, ([(8.0, 6.8); 2], [5.3, 8.0, 10.7].map(|x| ((x, 6.8), 0.95))), 0.88),
            Sign::Works => (arc(OPEN, turned, 6.0), false, one(middle, 2.0), 1.0),
            Sign::Done => (vec![(13.5, 4.2), (6.2, 12.2), (2.5, 8.5)], false, one(middle, 0.0), 1.0),
            Sign::Failed => (TRIANGLE.to_vec(), true, ([(8.0, 6.4), (8.0, 9.4)], [((8.0, 11.7), 0.95); 3]), 0.94),
            // One half for each.
            Sign::Paused => {
                let halves = [spread(&[(10.5, 4.0), (10.5, 12.0)], HALF), spread(&[(5.5, 12.0), (5.5, 4.0)], HALF)];
                let (bar, dots) = one(middle, 0.0);
                return Self { halves, closed: false, bar, dots, width: 1.0 };
            }
            // Its outline is hidden under the edge of the dot.
            Sign::Ready => (arc(1.0, 0.0, 3.1), true, one(middle, 4.0), 1.0),
        };
        Self { halves: halves(&line), closed, bar, dots, width }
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

    /// The tick, drawn from a part of its length to another.
    fn tick(&self, start: f32, end: f32, scale: f32, colour: Color32) {
        if end - start < 0.02 {
            return;
        }
        let (a, b, c) = ((2.5, 8.5), (6.2, 12.2), (13.5, 4.2));
        // Where it bends, along its length.
        const BEND: f32 = 0.326;
        let on = |t: f32| {
            let mix = |p: (f32, f32), q: (f32, f32), t: f32| (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
            if t < BEND { mix(a, b, t / BEND) } else { mix(b, c, (t - BEND) / (1.0 - BEND)) }
        };
        let mut points = vec![on(start)];
        if start < BEND && end > BEND {
            points.push(b);
        }
        points.push(on(end));
        self.placed(points.iter().map(|(x, y)| self.at(*x, *y, scale)).collect(), self.stroke(colour, scale));
    }

    /// A sign at rest; `time` makes it breathe, 0 with nothing moving.
    fn sign(&self, sign: Sign, turned: f32, time: f64) {
        let scale = 1.0;
        let ink = sign.ink();
        match sign {
            Sign::Asks => {
                let points = bubble()[1..].iter().take_while(|p| **p != (8.0, 2.5)).map(|(x, y)| self.at(*x, *y, scale)).collect();
                self.painter.add(Shape::closed_line(points, self.stroke(ink, 0.88 * scale)));
                for dot in 0..3 {
                    let wave = ((time / BREATH - dot as f64 * 0.16) * std::f64::consts::TAU).sin() as f32;
                    let lit = if time > 0.0 { 0.7 + 0.3 * wave } else { 1.0 };
                    self.painter.circle_filled(self.at(5.3 + 2.7 * dot as f32, 6.8, scale), 0.95 * self.unit * scale, ink.gamma_multiply(self.alpha * lit));
                }
            }
            Sign::Works => {
                self.ring(OPEN, turned, ink, 1.0);
                self.dot(8.0, 8.0, 2.0 * scale, ink);
            }
            Sign::Done => self.tick(0.0, 1.0, scale, ink),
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

    /// `now` seconds after a sign began to become another.
    fn becoming(&self, from: Sign, to: Sign, now: f32, turned: f32) {
        let (old, new) = (from.ink(), to.ink());
        match (from, to) {
            (Sign::Works, Sign::Done) => {
                // The ring closes, turning green; the tick draws itself in it, then takes its place.
                let closed = between(now, 0.0, 0.38);
                let colour = theme::mix(old, new, closed);
                let grown = between(now, 0.72, 1.1);
                self.ring(OPEN + (1.0 - OPEN) * closed, turned, colour, 1.0 - grown);
                self.dot(8.0, 8.0, 2.0 * (1.0 - between(now, 0.0, 0.32)), colour);
                self.tick(0.0, between(now, 0.34, 0.72), INSIDE + (1.0 - INSIDE) * grown, new);
            }
            (Sign::Done, Sign::Works) => {
                // The tick goes back into its ring and slips away by its end; a dot is born
                // there, and the ring opens, blue again, already turning.
                let small = between(now, 0.0, 0.32);
                let blue = between(now, 0.5, 0.9);
                let colour = theme::mix(old, new, blue);
                self.tick(between(now, 0.28, 0.6), 1.0, 1.0 - (1.0 - INSIDE) * small, old);
                self.ring(1.0 - (1.0 - OPEN) * between(now, 0.6, 1.15), turned, colour, small);
                if now > 0.48 {
                    self.dot(8.0, 8.0, 2.0 * springing(now, 0.48, 0.9), colour);
                }
            }
            _ => {
                // A ring that stops goes back to the top on the way, by the shorter side.
                let ended = if from == Sign::Works { turned + (turned.round() - turned) * between(now, 0.0, MORPH * 0.7) } else { turned };
                let (a, b) = (Parts::of(from, ended), Parts::of(to, turned));
                let colour = theme::mix(old, new, between(now, 0.08, 0.42));
                let width = a.width + (b.width - a.width) * between(now, 0.0, MORPH);
                // A line that opens or closes goes one end first; an outline stays whole.
                let late = if a.closed && b.closed { 0.0 } else { 0.16 };
                let along = |at: usize| {
                    let start = late * at as f32 / (2 * HALF) as f32;
                    springing(now, start, start + MORPH - late)
                };
                // An error says no.
                let shake = if to == Sign::Failed { let t = ((now - 0.45) / 0.4).clamp(0.0, 1.0); 0.9 * (1.0 - t) * (t * 3.0 * std::f32::consts::TAU / 2.0).sin() } else { 0.0 };
                let pen = Pen { centre: self.centre + vec2(shake * self.unit, 0.0), ..*self };
                for (half, (old, new)) in a.halves.iter().zip(&b.halves).enumerate() {
                    let points: Vec<Point> = old.iter().zip(new).enumerate().map(|(at, (old, new))| mixed(*old, *new, along(half * (HALF - 1) + at))).collect();
                    pen.line(&points, colour, width);
                }
                let along = springing(now, 0.0, MORPH);
                if a.bar[0] != a.bar[1] || b.bar[0] != b.bar[1] {
                    let there = if b.bar[0] != b.bar[1] { between(now, 0.0, 0.3) } else { 1.0 - between(now, 0.05, 0.3) };
                    let bar = [0, 1].map(|end| mixed(a.bar[end], b.bar[end], along));
                    if there > 0.02 {
                        pen.line(&bar, colour, there);
                    }
                }
                for (old, new) in a.dots.iter().zip(&b.dots) {
                    let (x, y) = mixed(old.0, new.0, along);
                    // One that goes away does so first.
                    let sized = if new.1 == 0.0 { between(now, 0.0, 0.22) } else { along };
                    pen.dot(x, y, old.1 + (new.1 - old.1) * sized, colour);
                }
            }
        }
    }
}

fn turned(time: f64) -> f32 {
    (time.max(0.0) / TURN).rem_euclid(1.0) as f32
}

impl App {
    /// The sign of `who` around `centre`, `side` wide. It moves on its own while it works or
    /// asks, and when it changes; nothing moves without effects.
    pub(super) fn sign(&self, ui: &egui::Ui, who: egui::Id, centre: Pos2, side: f32, sign: Sign) {
        let ctx = ui.ctx();
        let time = self.progress_time(ctx, matches!(sign, Sign::Works | Sign::Asks));
        let now = ctx.input(|i| i.time);
        let id = who.with("sign");
        let mut shown = ctx.data(|d| d.get_temp::<Shown>(id)).unwrap_or(Shown { from: sign, to: sign, since: now, turns: 0.0, turned: 0.0 });
        let mut lasts = theme::lasts(length(shown.from, shown.to));
        // One move after the other: a change on the way waits for its end.
        if shown.to != sign && (shown.from == shown.to || (now - shown.since) as f32 >= lasts) {
            // A ring that is born starts from the top, a little later; one that stops, from where it is.
            shown = Shown { from: shown.to, to: sign, since: now, turns: if sign == Sign::Works { time + 0.3 } else { shown.turns }, turned: turned(time - shown.turns) };
            lasts = theme::lasts(length(shown.from, shown.to));
        }
        let mut gone = (now - shown.since) as f32;
        // A probe shows one moment of a change: ATELIER_PROBE_SIGN="done,works,0.4".
        if self.probe.is_some() && let Ok(told) = std::env::var("ATELIER_PROBE_SIGN") {
            let named = |name: &str| [Sign::Asks, Sign::Works, Sign::Done, Sign::Failed, Sign::Paused, Sign::Ready].into_iter().find(|s| format!("{s:?}").eq_ignore_ascii_case(name));
            if let [from, to, at] = told.split(',').collect::<Vec<_>>()[..] && let (Some(from), Some(to), Ok(at)) = (named(from), named(to), at.parse()) {
                (shown.from, shown.to, gone, lasts) = (from, to, at, length(from, to));
            }
        }
        let pen = Pen { painter: ui.painter(), centre: pos2(centre.x, centre.y), unit: side / 16.0, alpha: 1.0 };
        if shown.from != shown.to && gone < lasts {
            // Into a tick it goes on turning while it closes.
            let stops = shown.from == Sign::Works && shown.to != Sign::Done;
            pen.becoming(shown.from, shown.to, gone, if stops { shown.turned } else { turned(time - shown.turns) });
            ctx.request_repaint();
        } else {
            shown.from = shown.to;
            pen.sign(shown.to, turned(time - shown.turns), time);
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
                    0 => pen.sign(from, 0.3, 0.0),
                    7 => pen.sign(to, 0.1, 0.0),
                    _ => pen.becoming(from, to, length(from, to) * moment as f32 / 7.0, if from == Sign::Works { 0.3 } else { 0.1 }),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
