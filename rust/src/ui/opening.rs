//! The opening: the logo backs away while turning a little, then comes at the
//! player, who goes through one of its openings and finds the window behind.
//!
//! Drawn from its measures, not from its picture: it stays sharp however near it is.

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, Vec2, vec2};

use crate::theme;

/// How long it backs away, then how long it takes to go through, in seconds.
const AWAY: f32 = 0.9;
const THROUGH: f32 = 1.35;
pub const LONG: f32 = AWAY + THROUGH;

/// The logo's black, the same in both themes.
const NIGHT: Color32 = Color32::from_rgb(9, 8, 8);
/// From the hexagon's middle to its corners. One is the width of an opening.
const REACH: f32 = 3.82;
/// The middle of the opening gone through, the one on the right.
const GOAL: Vec2 = vec2(1.6, -0.06);

/// Where the logo is at one moment.
#[derive(Clone, Copy)]
struct View {
    centre: Pos2,
    /// One measure of the logo, in points.
    scale: f32,
    turn: f32,
    /// How far the goal has come to the middle of the window, from 0 to 1.
    near: f32,
    start: f32,
}

impl View {
    fn at(seconds: f32, window: Rect) -> View {
        let start = window.height().min(window.width()) * 0.052;
        let along = (seconds / LONG).clamp(0.0, 1.0);
        // It turns all along, slower and slower, and ends straight.
        let turn = -0.85 * (1.0 - along) * (1.0 - along);
        let away = (seconds / AWAY).clamp(0.0, 1.0);
        let through = ((seconds - AWAY) / THROUGH).clamp(0.0, 1.0);
        let scale = if through <= 0.0 {
            start * (1.0 + 0.55 * (1.0 - egui::emath::easing::cubic_out(away)))
        } else {
            // As many times nearer at each moment: that is how coming near looks.
            let end = (window.width().max(window.height()) * 2.6).max(start * 2.0);
            start * (end / start).powf(through.powf(1.9))
        };
        let near = through * through * (3.0 - 2.0 * through);
        View { centre: window.center(), scale, turn, near: near.max(0.0), start: scale.min(start * 1.55) }
    }

    fn place(&self, point: Vec2) -> Pos2 {
        let held = (point - GOAL) * self.scale + GOAL * self.start * (1.0 - self.near);
        self.centre + egui::emath::Rot2::from_angle(self.turn) * held
    }
}

/// The outline all around a convex shape, `by` away from it: its corners become round.
fn around(shape: &[Vec2], by: f32) -> Vec<Vec2> {
    let turning = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    let mut edge = Vec::new();
    for (at, here) in shape.iter().enumerate() {
        let (before, after) = (shape[(at + shape.len() - 1) % shape.len()], shape[(at + 1) % shape.len()]);
        let (come, go) = ((*here - before).normalized(), (after - *here).normalized());
        let turn = turning(come, go).atan2(come.dot(go));
        let steps = (turn.abs() / 0.1).ceil().max(1.0) as i32;
        let out = if turn > 0.0 { -1.0 } else { 1.0 } * std::f32::consts::FRAC_PI_2;
        for step in 0..=steps {
            edge.push(*here + by * Vec2::angled(come.angle() + out + turn * step as f32 / steps as f32));
        }
    }
    edge
}

/// How round the hexagon's corners are, then those of its openings.
const SOFT: f32 = 0.75;
const SOFT_HOLE: f32 = 0.15;

/// The hexagon's edge, all the way round.
fn hexagon() -> Vec<Vec2> {
    // The corners of the one inside, its sides `SOFT` nearer to the middle.
    let reach = REACH - SOFT / (std::f32::consts::PI / 6.0).cos();
    let inside: Vec<Vec2> = (0..6).map(|n| reach * Vec2::angled(std::f32::consts::FRAC_PI_3 * n as f32)).collect();
    around(&inside, SOFT)
}

/// Which opening is the door: the one on the right, lit, gone through at the start.
const DOOR: usize = 1;

/// The four openings: each a bar two long, one of its corners rounded whole.
/// They come near each other at the middle without touching.
fn openings() -> [Vec<Vec2>; 4] {
    let (side, end, bend) = (0.5 - SOFT_HOLE, 2.5 - SOFT_HOLE, 1.0 - SOFT_HOLE);
    let mut inside = vec![vec2(-side, -end), vec2(side, -end)];
    let last = std::f32::consts::PI;
    let first = (side - 0.5).atan2((bend * bend - (side - 0.5) * (side - 0.5)).sqrt()).abs() + std::f32::consts::FRAC_PI_2;
    inside.extend((0..=40).map(|step| vec2(0.5, -1.5) + bend * Vec2::angled(first + (last - first) * step as f32 / 40.0)));
    let up = around(&inside, SOFT_HOLE);
    let right = up.iter().map(|p| vec2(-p.y, -p.x)).collect::<Vec<_>>();
    // The other two face them across the middle.
    let across = |shape: &[Vec2]| shape.iter().map(|p| -*p).collect::<Vec<_>>();
    let (down, left) = (across(&up), across(&right));
    [up, right, down, left]
}

/// Where an outline stands at `x`: its highest and its lowest point there.
fn span(outline: &[Vec2], x: f32) -> Option<(f32, f32)> {
    let mut found: Option<(f32, f32)> = None;
    for (at, a) in outline.iter().enumerate() {
        let b = outline[(at + 1) % outline.len()];
        if x < a.x.min(b.x) || x > a.x.max(b.x) {
            continue;
        }
        let ys = if (b.x - a.x).abs() < 1e-6 { [a.y, b.y] } else { [a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x); 2] };
        for y in ys {
            found = Some(found.map_or((y, y), |(low, high)| (low.min(y), high.max(y))));
        }
    }
    found
}

/// The white of the logo, the hexagon without its openings, as upright slices:
/// each one the four corners of a piece with nothing cut out of it.
fn slices() -> Vec<[Vec2; 4]> {
    let (edge, holes) = (hexagon(), openings());
    let mut cuts: Vec<f32> = edge.iter().chain(holes.iter().flatten()).map(|p| p.x).collect();
    cuts.sort_by(f32::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    let mut pieces = Vec::new();
    for pair in cuts.windows(2) {
        // Read just inside the slice: an upright side belongs to one slice only.
        let inset = (pair[1] - pair[0]) * 1e-3;
        let (from, to) = (pair[0] + inset, pair[1] - inset);
        let (Some(a), Some(b)) = (span(&edge, from), span(&edge, to)) else { continue };
        let mut cut: Vec<_> = holes.iter().filter_map(|hole| Some((span(hole, from)?, span(hole, to)?))).collect();
        cut.sort_by(|x, y| x.0.0.total_cmp(&y.0.0));
        let mut top = (a.0, b.0);
        for (left, right) in cut.into_iter().chain([((a.1, a.1), (b.1, b.1))]) {
            pieces.push([vec2(pair[0], top.0), vec2(pair[1], top.1), vec2(pair[1], right.0), vec2(pair[0], left.0)]);
            top = (left.1, right.1);
        }
    }
    pieces
}

/// Draws the opening over the window, `seconds` after it began.
pub fn draw(painter: &egui::Painter, window: Rect, seconds: f32) {
    let view = View::at(seconds, window);
    let through = ((seconds - AWAY) / THROUGH).clamp(0.0, 1.0);
    let seen = (seconds / 0.3).clamp(0.0, 1.0);
    // Around the logo: the night, with a little of the main colour near it.
    let edge: Vec<Pos2> = hexagon().into_iter().map(|p| view.place(p)).collect();
    let middle = view.place(Vec2::ZERO);
    let far = window.width() + window.height();
    let halo = theme::mix(NIGHT, theme::ACCENT(), 0.34 * seen * (1.0 - through));
    let mut night = egui::Mesh::default();
    for point in &edge {
        let out = (*point - middle).normalized();
        night.colored_vertex(*point, halo);
        night.colored_vertex(*point + out * view.start * 1.7, theme::mix(NIGHT, halo, 0.38));
        night.colored_vertex(*point + out * view.start * 5.5, NIGHT);
        night.colored_vertex(*point + out * far, NIGHT);
    }
    let count = edge.len() as u32;
    for at in 0..count {
        let (a, b) = (at * 4, (at + 1) % count * 4);
        for ring in 0..3 {
            night.add_triangle(a + ring, b + ring, a + ring + 1);
            night.add_triangle(b + ring, b + ring + 1, a + ring + 1);
        }
    }
    painter.add(Shape::mesh(night));
    // In its openings the night fades: the window shows through them.
    let dark = NIGHT.gamma_multiply(1.0 - (through / 0.55).clamp(0.0, 1.0));
    let holes: Vec<Vec<Pos2>> = openings().iter().map(|hole| hole.iter().map(|p| view.place(*p)).collect()).collect();
    if dark.a() > 0 {
        for (at, hole) in holes.iter().enumerate() {
            if at != DOOR {
                painter.add(Shape::convex_polygon(hole.clone(), dark, Stroke::NONE));
            }
        }
    }
    // The white goes into the shade as it comes near: never a flash.
    let gone = ((through - 0.2) / 0.6).clamp(0.0, 1.0);
    let shade = theme::mix(Color32::from_rgb(250, 249, 247), theme::mix(NIGHT, theme::ACCENT(), 0.16), gone * gone * (3.0 - 2.0 * gone));
    let white = theme::mix(NIGHT, shade, seen);
    body(painter, &view, white);
    // The door: it lights up while the logo backs away, then opens on the window.
    if dark.a() > 0 {
        let door = theme::mix(NIGHT, theme::ACCENT(), lit(seconds)).gamma_multiply(dark.a() as f32 / 255.0);
        painter.add(Shape::convex_polygon(holes[DOOR].clone(), door, Stroke::NONE));
    }
}

/// How lit the door is, from 0 to 1: fully when the player goes to it.
fn lit(seconds: f32) -> f32 {
    let along = ((seconds - 0.3) / (AWAY - 0.35)).clamp(0.0, 1.0);
    along * along * (3.0 - 2.0 * along)
}

/// The logo by itself, standing at a place: its door is lit in the player's colour, its other
/// openings show what is behind it.
pub fn logo(painter: &egui::Painter, centre: Pos2, size: f32, turn: f32, colour: Color32) {
    let scale = size / (2.0 * REACH);
    let view = View { centre, scale, turn, near: 0.0, start: scale };
    body(painter, &view, colour);
    let door = openings()[DOOR].iter().map(|p| view.place(*p)).collect();
    painter.add(Shape::convex_polygon(door, theme::ACCENT(), Stroke::NONE));
}

/// The hexagon without its openings, its edges smoothed.
fn body(painter: &egui::Painter, view: &View, white: Color32) {
    let mut body = egui::Mesh::default();
    for piece in slices() {
        let first = body.vertices.len() as u32;
        // Each a little over the next: no crack between two.
        let over = vec2(0.3 / view.scale, 0.0);
        for point in [piece[0], piece[1] + over, piece[2] + over, piece[3]] {
            body.colored_vertex(view.place(point), white);
        }
        body.add_triangle(first, first + 1, first + 2);
        body.add_triangle(first, first + 2, first + 3);
    }
    painter.add(Shape::mesh(body));
    // A fine line on every edge smooths it.
    let fine = (view.scale * 0.1).clamp(0.5, 1.6);
    for line in std::iter::once(hexagon()).chain(openings()) {
        painter.add(Shape::closed_line(line.into_iter().map(|p| view.place(p)).collect(), Stroke::new(fine, white)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    fn area(shape: &[Vec2]) -> f32 {
        shape.iter().enumerate().map(|(at, a)| { let b = shape[(at + 1) % shape.len()]; a.x * b.y - b.x * a.y }).sum::<f32>().abs() / 2.0
    }

    #[test]
    fn the_white_is_the_hexagon_without_its_openings() {
        let white: f32 = slices().iter().map(|piece| area(piece)).sum();
        let holes: f32 = openings().iter().map(|hole| area(hole)).sum();
        // A bar of two by one, less what its round corners leave out, four times.
        assert!(holes < 4.0 * (1.0 + std::f32::consts::FRAC_PI_4) && holes > 6.8, "{holes}");
        assert!((white - (area(&hexagon()) - holes)).abs() < 0.02, "{white}");
    }

    #[test]
    fn it_ends_inside_the_opening_whatever_the_window() {
        for size in [vec2(900.0, 560.0), vec2(1400.0, 860.0), vec2(3840.0, 1080.0), vec2(700.0, 1600.0)] {
            let window = Rect::from_min_size(pos2(0.0, 0.0), size);
            let view = View::at(LONG, window);
            let hole: Vec<Pos2> = openings()[1].iter().map(|p| view.place(*p)).collect();
            for corner in [window.left_top(), window.right_top(), window.right_bottom(), window.left_bottom()] {
                let sides: Vec<bool> = (0..hole.len()).filter_map(|at| {
                    let (a, b) = (hole[at], hole[(at + 1) % hole.len()]);
                    ((b - a).length() > 0.01).then(|| (b.x - a.x) * (corner.y - a.y) - (b.y - a.y) * (corner.x - a.x) > 0.0)
                }).collect();
                assert!(sides.iter().all(|side| *side == sides[0]), "{size:?}: {corner:?} still covered");
            }
        }
    }

    #[test]
    fn its_openings_do_not_touch() {
        let holes = openings();
        for (at, one) in holes.iter().enumerate() {
            for other in &holes[at + 1..] {
                let gap = one.iter().flat_map(|a| other.iter().map(|b| (*a - *b).length())).fold(f32::MAX, f32::min);
                assert!(gap > 0.05, "{gap}");
            }
        }
    }

    #[test]
    fn the_door_is_lit_before_it_is_gone_through() {
        assert_eq!(lit(0.0), 0.0);
        assert_eq!(lit(AWAY), 1.0);
    }

    #[test]
    fn it_never_jumps() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 860.0));
        let mut last = View::at(0.0, window);
        for step in 1..=(LONG * 240.0) as i32 {
            let now = View::at(step as f32 / 240.0, window);
            assert!((now.scale / last.scale - 1.0).abs() < 0.12, "a jump in size at {step}");
            assert!((now.turn - last.turn).abs() < 0.02, "a jump in its turn at {step}");
            let (a, b) = (now.place(GOAL), last.place(GOAL));
            assert!(a.distance(b) < 8.0, "the goal jumps at {step}: {a:?} {b:?}");
            last = now;
        }
    }
}
