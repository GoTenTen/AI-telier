//! What a session is doing, as a small sign that its shape alone tells: a bubble when
//! it asks something, an open ring that turns while it works, a tick once it is done, a
//! triangle for an error, two bars in pause, a dot when it is only open. One becomes the
//! other in a short move: the ring closes and the tick draws itself in it, and back.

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
}

/// `value` between two moments, from 0 to 1, soft at both ends.
fn between(value: f32, start: f32, end: f32) -> f32 {
    let t = ((value - start) / (end - start)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The same, going a little past its end before it settles.
fn springing(value: f32, start: f32, end: f32) -> f32 {
    let t = ((value - start) / (end - start)).clamp(0.0, 1.0) - 1.0;
    1.0 + 2.2 * t * t * t + 1.2 * t * t
}

/// How long a sign takes to become another, in seconds.
fn length(from: Sign, to: Sign) -> f32 {
    match (from, to) {
        (Sign::Works, Sign::Done) => 1.1,
        (Sign::Done, Sign::Works) => 1.15,
        (Sign::Ready, Sign::Works) => 0.6,
        _ => 0.42,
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

    fn line(&self, points: &[(f32, f32)], colour: Color32, scale: f32) {
        let stroke = self.stroke(colour, scale);
        let points: Vec<Pos2> = points.iter().map(|(x, y)| self.at(*x, *y, scale)).collect();
        // Round ends.
        for end in [points.first(), points.last()].into_iter().flatten() {
            self.painter.circle_filled(*end, stroke.width / 2.0, stroke.color);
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
        let steps = (share * 40.0).ceil() as usize;
        let points: Vec<(f32, f32)> = (0..=steps).map(|step| {
            let (sin, cos) = (std::f32::consts::TAU * (turned + share * step as f32 / steps as f32)).sin_cos();
            (8.0 + 6.0 * sin, 8.0 - 6.0 * cos)
        }).collect();
        self.line(&points, colour, 1.0);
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
        self.line(&points, colour, scale);
    }

    /// A sign at rest; `time` turns and breathes, 0 with nothing moving.
    fn sign(&self, sign: Sign, scale: f32, time: f64) {
        let ink = sign.ink();
        match sign {
            Sign::Asks => {
                // The bubble, its corners round, its tail at the bottom left.
                let mut points = Vec::new();
                for (x, y, from) in [(12.0, 4.5, 0.0f32), (12.0, 9.0, 1.0), (4.0, 9.0, 2.0), (4.0, 4.5, 3.0)] {
                    if from == 2.0 {
                        points.extend([(8.0, 11.0), (4.8, 13.8), (4.8, 11.0)]);
                    }
                    for step in 0..=5 {
                        let (sin, cos) = ((from + step as f32 / 5.0) * std::f32::consts::FRAC_PI_2).sin_cos();
                        points.push((x + 2.0 * sin, y - 2.0 * cos));
                    }
                }
                let points = points.into_iter().map(|(x, y)| self.at(x, y, scale)).collect();
                self.painter.add(Shape::closed_line(points, self.stroke(ink, 0.88 * scale)));
                for dot in 0..3 {
                    let wave = ((time / BREATH - dot as f64 * 0.16) * std::f64::consts::TAU).sin() as f32;
                    let lit = if time > 0.0 { 0.7 + 0.3 * wave } else { 1.0 };
                    self.painter.circle_filled(self.at(5.3 + 2.7 * dot as f32, 6.8, scale), 0.95 * self.unit * scale, ink.gamma_multiply(self.alpha * lit));
                }
            }
            Sign::Works => {
                self.ring(OPEN, turned(time), ink, 1.0);
                self.dot(8.0, 8.0, 2.0 * scale, ink);
            }
            Sign::Done => self.tick(0.0, 1.0, scale, ink),
            Sign::Failed => {
                let points = [(8.0, 1.8), (14.5, 13.8), (1.5, 13.8)].map(|(x, y)| self.at(x, y, scale)).to_vec();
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
    fn becoming(&self, from: Sign, to: Sign, now: f32, time: f64) {
        let (old, new) = (from.ink(), to.ink());
        match (from, to) {
            (Sign::Works, Sign::Done) => {
                // The ring closes, turning green; the tick draws itself in it, then takes its place.
                let closed = between(now, 0.0, 0.38);
                let colour = theme::mix(old, new, closed);
                let grown = between(now, 0.72, 1.1);
                self.ring(OPEN + (1.0 - OPEN) * closed, turned(time), colour, 1.0 - grown);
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
                self.ring(1.0 - (1.0 - OPEN) * between(now, 0.6, 1.15), turned(time), colour, small);
                if now > 0.48 {
                    self.dot(8.0, 8.0, 2.0 * springing(now, 0.48, 0.9), colour);
                }
            }
            (Sign::Ready, Sign::Works) => {
                // The dot was already there: the ring draws itself around it.
                let along = between(now, 0.0, 0.6);
                let colour = theme::mix(old, new, along);
                self.ring(OPEN * along, turned(time), colour, 1.0);
                self.dot(8.0, 8.0, 4.0 - 2.0 * along, colour);
            }
            _ => {
                let gone = between(now, 0.0, 0.18);
                if gone < 1.0 {
                    Pen { alpha: self.alpha * (1.0 - gone), ..*self }.sign(from, 1.0 - 0.5 * gone, time);
                } else {
                    Pen { alpha: self.alpha * between(now, 0.18, 0.32), ..*self }.sign(to, 0.5 + 0.5 * springing(now, 0.18, 0.42), time);
                }
            }
        }
    }
}

fn turned(time: f64) -> f32 {
    (time / TURN).rem_euclid(1.0) as f32
}

impl App {
    /// The sign of `who` around `centre`, `side` wide. It moves on its own while it works or
    /// asks, and when it changes; nothing moves without effects.
    pub(super) fn sign(&self, ui: &egui::Ui, who: egui::Id, centre: Pos2, side: f32, sign: Sign) {
        let ctx = ui.ctx();
        let time = self.progress_time(ctx, matches!(sign, Sign::Works | Sign::Asks));
        let now = ctx.input(|i| i.time);
        let id = who.with("sign");
        let mut shown = ctx.data(|d| d.get_temp::<Shown>(id)).unwrap_or(Shown { from: sign, to: sign, since: now });
        let mut lasts = theme::lasts(length(shown.from, shown.to));
        // One move after the other: a change on the way waits for its end.
        if shown.to != sign && (shown.from == shown.to || (now - shown.since) as f32 >= lasts) {
            shown = Shown { from: shown.to, to: sign, since: now };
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
            pen.becoming(shown.from, shown.to, gone, time);
            ctx.request_repaint();
        } else {
            shown.from = shown.to;
            pen.sign(shown.to, 1.0, time);
        }
        ctx.data_mut(|d| d.insert_temp(id, shown));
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
        // The longest moves are over when their time is.
        assert!(length(Sign::Works, Sign::Done) >= 1.1 && length(Sign::Done, Sign::Works) >= 1.15);
    }
}
