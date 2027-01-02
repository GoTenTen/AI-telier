//! The map of a game's code, as a city: one building per script, in the streets of its
//! subject. High, a long script; wide, one many others use; a green lamp on its roof, one
//! that has its tests. The cars go from a script to one it requires.
//!
//! Everything is laid into one mesh, over one small picture (`atlas`): the whole city is
//! a single drawing for the graphics card.

use std::f32::consts::{FRAC_PI_4, FRAC_PI_8, TAU};

use egui::{Mesh, Pos2, Rect, Shape, Stroke, TextureId, pos2};

use super::insight::{Reading, kind_of, script_symbol, waiting};
use super::pages::open_folder;
use super::*;

/// The page kept for who knows the words: see `secret`.
const SECRET: &str = include_str!("sieste.html");
const SECRET_WORDS: &str = "tue-les";

const YAW: f32 = 0.62;
const PITCH: f32 = 0.66;
/// The card at the right, and its room.
const CARD: f32 = 290.0;
/// How long the city takes to come out of the ground.
const RISES: f64 = 5.0;

/// A building: one script that is not a test.
struct Lot {
    node: usize,
    name: String,
    low: String,
    service: usize,
    x: f32,
    y: f32,
    high: f32,
    wide: f32,
    /// How many scripts use it.
    used: usize,
    /// It runs by itself: a script of the server or of the client.
    runs: bool,
    tested: bool,
    seed: u32,
    chance: f32,
    uses: Vec<usize>,
    users: Vec<usize>,
    tests: Vec<usize>,
}

struct Tree {
    x: f32,
    y: f32,
    r: f32,
    shade: f32,
}

/// The city as it is built, once for each reading of the code.
struct Plan {
    of: Arc<Reading>,
    lots: Vec<Lot>,
    trees: Vec<Tree>,
    /// The requires between two buildings.
    roads: Vec<(usize, usize)>,
    services: Vec<(String, usize)>,
    /// Half its size, in blocks.
    half: (i32, i32),
}

#[derive(Clone, Copy)]
struct Flight {
    zoom: f32,
    offset: egui::Vec2,
    /// The building it goes to; none, back to `offset`.
    to: Option<usize>,
}

struct Car {
    road: usize,
    at: f32,
}

#[derive(Default)]
pub(super) struct CityView {
    project: String,
    plan: Option<Plan>,
    offset: egui::Vec2,
    zoom: f32,
    yaw: f32,
    pitch: f32,
    chosen: Option<usize>,
    search: String,
    fly: Option<Flight>,
    /// Where the eye was before it went to a building.
    home: Option<(egui::Vec2, f32)>,
    born: f64,
    /// The light that leaves the building just chosen: which, and when.
    wave: Option<(usize, f64)>,
    focus: (Option<usize>, f64),
    /// Of each building: how lit it is, how much its name shows and how high over its roof.
    on: Vec<f32>,
    named: Vec<(f32, f32)>,
    cars: Vec<Car>,
    dice: u32,
}

/// The next of a row of numbers in 0..1 that is always the same from the same start.
fn roll(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_add(0x9E37_79B9);
    let mut z = *seed;
    z = (z ^ (z >> 16)).wrapping_mul(0x85EB_CA6B);
    z = (z ^ (z >> 13)).wrapping_mul(0xC2B2_AE35);
    (z ^ (z >> 16)) as f32 / (u32::MAX as f32 + 1.0)
}

fn colour(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The colour of a place of the game, by night and by day.
fn tint(service: &str, at: usize) -> Color32 {
    let (night, day) = match service {
        "ReplicatedStorage" => (0x6c8cff, 0x4059c4),
        "ServerScriptService" => (0xffa24a, 0xb35c08),
        "StarterPlayer" => (0x54d69a, 0x14794c),
        _ => [(0xd678d2, 0x8f3b8b), (0x5ac4c8, 0x1d7377), (0xe8c95a, 0x86690d), (0x9684ff, 0x5140b8)][at % 4],
    };
    colour(if theme::is_light() { day } else { night })
}

impl Plan {
    fn new(of: Arc<Reading>) -> Self {
        let none = Vec::new();
        let map = of.as_ref().as_ref().ok();
        let nodes = map.and_then(|m| m["nodes"].as_array()).unwrap_or(&none);
        let edges: Vec<(usize, usize)> = map.and_then(|m| m["edges"].as_array()).into_iter().flatten()
            .filter_map(|e| Some((e[0].as_u64()? as usize, e[1].as_u64()? as usize))).filter(|(a, b)| *a < nodes.len() && *b < nodes.len()).collect();
        let code: Vec<usize> = (0..nodes.len()).filter(|at| kind_of(&nodes[*at]) != "test").collect();
        let mut services: Vec<(String, usize)> = Vec::new();
        let service_of = |at: usize| nodes[at]["service"].as_str().unwrap_or("");
        for at in &code {
            match services.iter_mut().find(|(name, _)| name == service_of(*at)) {
                Some((_, count)) => *count += 1,
                None => services.push((service_of(*at).to_owned(), 1)),
            }
        }
        services.sort();
        let mut lot_of = vec![None; nodes.len()];
        let mut lots: Vec<Lot> = code.iter().enumerate().map(|(lot, &node)| {
            lot_of[node] = Some(lot);
            let about = &nodes[node];
            let name = about["name"].as_str().unwrap_or("").to_owned();
            let mut seed = name.bytes().fold(11, |s: u32, b| s.wrapping_mul(31).wrapping_add(b as u32));
            let chance = roll(&mut seed);
            Lot { node, low: name.to_lowercase(), name, service: services.iter().position(|(s, _)| s == service_of(node)).unwrap_or(0),
                  x: 0.0, y: 0.0, high: 0.3 + ((about["lines"].as_f64().unwrap_or(0.0) as f32).sqrt() / 10.5).min(3.9), wide: 0.0, used: 0,
                  runs: kind_of(about) != "module", tested: false, seed, chance, uses: Vec::new(), users: Vec::new(), tests: Vec::new() }
        }).collect();
        let mut roads = Vec::new();
        for (from, to) in edges {
            match (lot_of[from], lot_of[to]) {
                (Some(a), Some(b)) => {
                    lots[a].uses.push(b);
                    lots[b].users.push(a);
                    roads.push((a, b));
                }
                (None, Some(b)) => lots[b].tests.push(from),
                _ => {}
            }
        }
        for lot in &mut lots {
            lot.used = lot.users.len();
            lot.tested = !lot.tests.is_empty();
            lot.wide = (0.17 + (lot.used as f32).sqrt() * 0.047).min(0.42);
        }
        // Each on the free block nearest to its place on the map, the most used first.
        let grows = (lots.len() as f32 / 251.0).sqrt();
        let half = (((12.0 * grows).ceil() as i32).max(3), ((7.0 * grows).ceil() as i32).max(2));
        let mut free: Vec<(i32, i32)> = (-half.0..=half.0).flat_map(|x| (-half.1..=half.1).map(move |y| (x, y))).collect();
        let mut order: Vec<usize> = (0..lots.len()).collect();
        order.sort_by_key(|at| std::cmp::Reverse((lots[*at].used, (lots[*at].high * 1000.0) as u32)));
        for at in order {
            let about = &nodes[lots[at].node];
            let side = |name: &str, half: i32| about[name].as_f64().unwrap_or(0.0) as f32 * half as f32;
            let (x, y) = (side("x", half.0), side("y", half.1));
            let far = |p: &(i32, i32)| (p.0 as f32 - x).hypot((p.1 as f32 - y) * 1.1);
            let Some(best) = (0..free.len()).min_by(|a, b| far(&free[*a]).total_cmp(&far(&free[*b]))) else { break };
            let (x, y) = free.remove(best);
            (lots[at].x, lots[at].y) = (x as f32, y as f32);
        }
        // Trees on some of the blocks left.
        let mut seed = 7;
        let mut trees = Vec::new();
        for (x, y) in free {
            if roll(&mut seed) < 0.5 {
                for _ in 0..2 + (roll(&mut seed) * 3.0) as usize {
                    let mut near = |at: i32| at as f32 + (roll(&mut seed) - 0.5) * 0.55;
                    let (x, y) = (near(x), near(y));
                    trees.push(Tree { x, y, r: 0.1 + roll(&mut seed) * 0.09, shade: roll(&mut seed) });
                }
            }
        }
        Plan { of, lots, trees, roads, services, half }
    }

    fn colour(&self, lot: &Lot) -> Color32 {
        tint(&self.services[lot.service].0, lot.service)
    }

    /// The building a search means: the most used of those whose name holds it.
    fn found(&self, wanted: &str) -> Option<usize> {
        (0..self.lots.len()).filter(|at| self.lots[*at].low.contains(wanted)).max_by_key(|at| (self.lots[*at].low == wanted, self.lots[*at].used))
    }
}

/// From where the city is seen: a place of it, and a height, to the screen.
#[derive(Clone, Copy)]
struct Eye {
    middle: Pos2,
    scale: f32,
    turn: (f32, f32),
    tilt: (f32, f32),
}

impl Eye {
    fn new(rect: Rect, half: (i32, i32), view: &CityView) -> Self {
        let tilt = view.pitch.sin_cos();
        // Whole in the map whichever way it is turned.
        let across = 2.0 * (half.0 as f32 + 0.75).hypot(half.1 as f32 + 0.75);
        let fit = (rect.width() / (across + 1.0)).min((rect.height() - 50.0).max(50.0) / (across * tilt.0 + 2.2 * tilt.1));
        Eye { middle: rect.center() + vec2(0.0, 22.0) + view.offset, scale: fit * view.zoom, turn: view.yaw.sin_cos(), tilt }
    }

    fn see(&self, x: f32, y: f32, z: f32) -> Pos2 {
        let ((s, c), (tilt_s, tilt_c)) = (self.turn, self.tilt);
        self.middle + vec2(x * c - y * s, (x * s + y * c) * tilt_s - z * tilt_c) * self.scale
    }

    /// The bigger, the nearer.
    fn depth(&self, x: f32, y: f32) -> f32 {
        x * self.turn.0 + y * self.turn.1
    }

    /// The building under a point of the screen: the nearest to the eye.
    fn pick(&self, lots: &[Lot], p: Pos2) -> Option<usize> {
        (0..lots.len()).filter(|at| {
            let lot = &lots[*at];
            let (foot, top, wide) = (self.see(lot.x, lot.y, 0.0), self.see(lot.x, lot.y, lot.high), lot.wide * 1.3 * self.scale);
            (foot.x - p.x).abs() < wide && p.y < foot.y + wide * self.tilt.0 * 0.8 && p.y > top.y - wide * self.tilt.0 * 0.8
        }).max_by(|a, b| self.depth(lots[*a].x, lots[*a].y).total_cmp(&self.depth(lots[*b].x, lots[*b].y)))
    }
}

// --- The picture everything is drawn with --------------------------------------------

const ATLAS: [usize; 2] = [640, 448];
const WHITE: Rect = Rect { min: pos2(6.0, 6.0), max: pos2(10.0, 10.0) };
const HALO: Rect = Rect { min: pos2(32.0, 0.0), max: pos2(96.0, 64.0) };
const DISC: Rect = Rect { min: pos2(112.0, 0.0), max: pos2(176.0, 64.0) };
const BEAM: Rect = Rect { min: pos2(192.0, 0.0), max: pos2(256.0, 128.0) };
/// The three walls of windows: lit by night, lit in the colour of the place, by day.
const WALLS: [f32; 3] = [0.0, 208.0, 416.0];
const WALLS_TOP: f32 = 144.0;
const PANE: usize = 12;
const COLUMNS: usize = 16;
const ROWS: usize = 24;

/// How strong a glow is at `t` of its reach: soft, and nothing at its edge.
fn halo_at(t: f32) -> f32 {
    ((-t * t * 2.4).exp() * (1.0 - t * t)).clamp(0.0, 1.0)
}

fn atlas(ctx: &egui::Context) -> TextureId {
    let key = egui::Id::new("city-atlas");
    if let Some(texture) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return texture.id();
    }
    let mut image = egui::ColorImage::filled(ATLAS, Color32::TRANSPARENT);
    let mut fill = |area: Rect, at: &dyn Fn(f32, f32) -> f32| {
        for y in area.top() as usize..area.bottom() as usize {
            for x in area.left() as usize..area.right() as usize {
                let (u, v) = ((x as f32 + 0.5 - area.left()) / area.width(), (y as f32 + 0.5 - area.top()) / area.height());
                let a = (at(u, v).clamp(0.0, 1.0) * 255.0).round() as u8;
                image[(x, y)] = Color32::from_rgba_premultiplied(a, a, a, a);
            }
        }
    };
    let round = |u: f32, v: f32| ((u - 0.5).hypot(v - 0.5) * 2.0).min(1.0);
    fill(Rect::from_min_max(pos2(0.0, 0.0), pos2(16.0, 16.0)), &|_, _| 1.0);
    fill(HALO, &|u, v| halo_at(round(u, v)));
    fill(DISC, &|u, v| (1.0 - round(u, v)) * 10.0);
    fill(BEAM, &|u, v| {
        let side = u * 2.0 - 1.0;
        (-side * side * 5.0).exp() * (1.0 - side * side) * v.powf(1.3)
    });
    let mut seed = 977;
    for row in 0..ROWS {
        // A floor where they work late.
        let late = roll(&mut seed) < 0.16;
        for column in 0..COLUMNS {
            let (chance, kind, glow) = (roll(&mut seed), roll(&mut seed), 0.5 + 0.5 * roll(&mut seed));
            let night = if !(late || chance < 0.52) { (0, colour(0x39405c).gamma_multiply(0.55)) }
                else if kind < 0.2 { (1, Color32::WHITE.gamma_multiply(glow)) }
                else { (0, colour(if kind < 0.75 { 0xffd89a } else { 0xfff1d2 }).gamma_multiply(glow)) };
            let day = (2, if chance < 0.3 { Color32::WHITE.gamma_multiply(0.69) } else { colour(0x5d7796).gamma_multiply(0.63) });
            for (wall, paint) in [night, day] {
                for y in 2..PANE - 2 {
                    for x in 3..PANE - 3 {
                        image[(WALLS[wall] as usize + column * PANE + x, WALLS_TOP as usize + row * PANE + y)] = paint;
                    }
                }
            }
        }
    }
    let options = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
    let texture = ctx.load_texture("city-atlas", image, options);
    let id = texture.id();
    ctx.data_mut(|d| d.insert_temp(key, texture));
    id
}

/// All that is drawn, in order, as one mesh.
struct Ink {
    mesh: Mesh,
    /// By night, a light adds to what is under it.
    night: bool,
}

impl Ink {
    fn push(&mut self, points: &[(Pos2, Pos2, Color32)], faces: &[[u32; 3]]) {
        let first = self.mesh.vertices.len() as u32;
        self.mesh.vertices.extend(points.iter().map(|&(pos, uv, color)| egui::epaint::Vertex { pos, uv: pos2(uv.x / ATLAS[0] as f32, uv.y / ATLAS[1] as f32), color }));
        self.mesh.indices.extend(faces.iter().flatten().map(|at| first + at));
    }

    /// A shape with no hollow, in one colour.
    fn shape(&mut self, points: &[Pos2], colour: Color32) {
        let first = self.mesh.vertices.len() as u32;
        let white = WHITE.center();
        let uv = pos2(white.x / ATLAS[0] as f32, white.y / ATLAS[1] as f32);
        self.mesh.vertices.extend(points.iter().map(|&pos| egui::epaint::Vertex { pos, uv, color: colour }));
        for at in 2..points.len() as u32 {
            self.mesh.indices.extend([first, first + at - 1, first + at]);
        }
    }

    /// A piece of the picture on four corners: from its top left, clockwise.
    fn piece(&mut self, corners: [Pos2; 4], part: Rect, colour: Color32) {
        let uv = [part.left_top(), part.right_top(), part.right_bottom(), part.left_bottom()];
        self.push(&[0, 1, 2, 3].map(|k| (corners[k], uv[k], colour)), &[[0, 1, 2], [0, 2, 3]]);
    }

    fn stamp(&mut self, middle: Pos2, half: egui::Vec2, part: Rect, colour: Color32) {
        let r = Rect::from_center_size(middle, half * 2.0);
        self.piece([r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()], part, colour);
    }

    fn disc(&mut self, middle: Pos2, radius: f32, colour: Color32) {
        self.stamp(middle, vec2(radius, radius) * 1.06, DISC, colour);
    }

    fn light(&self, colour: Color32, strength: f32) -> Color32 {
        let lit = colour.gamma_multiply(strength.clamp(0.0, 1.0));
        if self.night { Color32::from_rgba_premultiplied(lit.r(), lit.g(), lit.b(), 0) } else { lit }
    }

    fn glow(&mut self, middle: Pos2, half: egui::Vec2, colour: Color32, strength: f32) {
        if strength > 0.01 {
            self.stamp(middle, half, HALO, self.light(colour, strength));
        }
    }

    /// A line with soft edges.
    fn line(&mut self, a: Pos2, b: Pos2, width: f32, colour: Color32) {
        let way = b - a;
        let long = way.length();
        if long < 0.01 {
            return;
        }
        let side = vec2(-way.y, way.x) / long;
        let (core, edge) = ((width - 1.0).max(0.0) / 2.0, (width + 1.0) / 2.0);
        let colour = colour.gamma_multiply(width.min(1.0));
        let (white, none) = (WHITE.center(), Color32::TRANSPARENT);
        let points = [a, b].map(|p| [(p - side * edge, white, none), (p - side * core, white, colour), (p + side * core, white, colour), (p + side * edge, white, none)]);
        self.push(points.as_flattened(), &[[0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6]]);
    }
}

// --- Drawing -------------------------------------------------------------------------

/// What one building looks like now.
#[derive(Clone, Copy)]
struct Look {
    colour: Color32,
    on: f32,
    power: f32,
    picked: bool,
    eight: bool,
    seed: u32,
}

/// One storey block: its walls that are seen, their windows, its roof and the neon round it.
fn block(ink: &mut Ink, eye: &Eye, (x, y): (f32, f32), wide: f32, (low, high): (f32, f32), look: Look, top: bool) {
    let day = !ink.night;
    let (sides, start, reach) = if look.eight { (8, FRAC_PI_8, wide * 1.08) } else { (4, FRAC_PI_4, wide * std::f32::consts::SQRT_2) };
    let corner = |at: usize| {
        let angle = start + at as f32 * TAU / sides as f32;
        (angle.cos() * reach, angle.sin() * reach)
    };
    let base = if day { theme::mix(colour(0xf4f1ec), look.colour, 0.1) } else { theme::mix(colour(0x141729), look.colour, 0.13) };
    let off = 1.0 - look.on;
    for at in 0..sides {
        let (a, b) = (corner(at), corner(at + 1));
        let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let long = middle.0.hypot(middle.1);
        if (middle.0 * eye.turn.0 + middle.1 * eye.turn.1) / long <= 0.01 {
            continue;
        }
        let side = (middle.0 * eye.turn.1 - middle.1 * eye.turn.0) / long;
        let (left, right) = (eye.see(x + b.0, y + b.1, high), eye.see(x + a.0, y + a.1, high));
        let down = vec2(0.0, (high - low) * eye.tilt.1 * eye.scale);
        let shade = 0.5 - side * 0.5;
        let wall = if day { theme::mix(base, colour(0x8f97b4), shade * 0.5) } else { theme::mix(base, colour(0x05060c), (shade * 0.55 + off * 0.35).min(1.0)) };
        let corners = [left, right, right + down, left + down];
        ink.shape(&corners, wall);
        ink.line(left, left + down, 1.0, wall);
        ink.line(right, right + down, 1.0, wall);
        if down.y > 3.0 {
            let columns = (((a.0 - b.0).hypot(a.1 - b.1) / 0.115).round() as usize).clamp(1, COLUMNS);
            let rows = (((high - low) / 0.17).round() as usize).clamp(1, ROWS);
            let seed = look.seed as usize + at * 5;
            let from = vec2((seed % (COLUMNS - columns + 1)) as f32, (seed / 7 % (ROWS - rows + 1)) as f32) * PANE as f32;
            let size = vec2(columns as f32, rows as f32) * PANE as f32;
            let part = |wall: usize| Rect::from_min_size(pos2(WALLS[wall], WALLS_TOP) + from, size);
            if day {
                ink.piece(corners, part(2), Color32::WHITE.gamma_multiply(0.85 * look.power));
            } else {
                let lit = look.on * look.power * (0.72 + 0.28 * (0.5 + side * 0.5));
                if lit > 0.03 {
                    ink.piece(corners, part(0), Color32::WHITE.gamma_multiply(lit));
                    ink.piece(corners, part(1), theme::mix(look.colour, Color32::WHITE, 0.35).gamma_multiply(lit));
                }
            }
        }
    }
    let roof: Vec<Pos2> = (0..sides).map(|at| corner(at)).map(|(dx, dy)| eye.see(x + dx, y + dy, high)).collect();
    let flat = if day { theme::mix(Color32::WHITE, look.colour, if top { 0.5 } else { 0.15 }) } else { theme::mix(colour(0x20243a), look.colour, 0.16 * look.on) };
    ink.shape(&roof, flat);
    let neon = if day { look.colour } else { theme::mix(look.colour, Color32::WHITE, 0.12) }.gamma_multiply((0.25 + 0.75 * look.on) * look.power);
    for at in 0..roof.len() {
        ink.line(roof[at], roof[(at + 1) % roof.len()], if look.picked { 2.4 } else { 1.3 }, neon);
    }
}

/// How much of a building is out of the ground, and of its power on, `since` its turn came.
fn rising(since: f32) -> (f32, f32) {
    if since <= 0.0 {
        return (0.0, 0.0);
    }
    let x = (since / 1.15).min(1.0);
    (1.0 - (1.0 - x).powi(3) * (x * 5.0).cos(), ((since - 1.1) / 0.5).clamp(0.0, 1.0))
}

fn eased(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(4)
}

/// The sky, in the round corners of the map.
fn sky(painter: &egui::Painter, rect: Rect, night: bool) {
    let stops = if night { [0x0a0b18, 0x11101d, 0x0a090f] } else { [0xbcd3ea, 0xdfe3e6, 0xebe5dc] }.map(colour);
    let at = |p: Pos2| {
        let t = ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        if t < 0.6 { theme::mix(stops[0], stops[1], t / 0.6) } else { theme::mix(stops[1], stops[2], (t - 0.6) / 0.4) }
    };
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), at(rect.center()));
    let r = 10.0;
    let inner = rect.shrink(r);
    let mut count = 0;
    for (corner, middle) in [inner.right_bottom(), inner.left_bottom(), inner.left_top(), inner.right_top()].into_iter().enumerate() {
        for step in 0..=6 {
            let angle = (corner as f32 + step as f32 / 6.0) * std::f32::consts::FRAC_PI_2;
            let p = middle + vec2(angle.cos(), angle.sin()) * r;
            mesh.colored_vertex(p, at(p));
            count += 1;
        }
    }
    for at in 1..=count {
        mesh.add_triangle(0, at, at % count + 1);
    }
    painter.add(Shape::mesh(mesh));
}

impl CityView {
    /// The city and all that moves in it. True while something is on its way somewhere.
    fn draw(&mut self, painter: &egui::Painter, rect: Rect, hovered: Option<usize>, now: f64, step: f32, moves: bool) -> bool {
        let Some(plan) = &self.plan else { return false };
        let night = !theme::is_light();
        let lots = &plan.lots;
        // By how much a thing goes towards its end in this frame, `part` of it in a sixtieth of a second.
        let by = |part: f32| if moves { 1.0 - (1.0 - part).powf(step) } else { 1.0 };
        let mut busy = false;
        let age = if moves { (now - self.born) as f32 } else { 99.0 };
        busy |= (age as f64) < RISES;
        if let Some(fly) = self.fly {
            let k = by(0.07);
            self.zoom += (fly.zoom - self.zoom) * k;
            let to = match fly.to {
                Some(at) => {
                    let eye = Eye::new(rect, plan.half, self);
                    let goal = pos2(rect.center().x - if rect.width() > 2.0 * CARD { CARD / 2.0 } else { 0.0 }, rect.top() + rect.height() * 0.56);
                    self.offset + (goal - eye.see(lots[at].x, lots[at].y, lots[at].high * 0.6))
                }
                None => fly.offset,
            };
            let left = to - self.offset;
            self.offset += left * (k * 1.15).min(1.0);
            if left.length() < 0.5 && (fly.zoom - self.zoom).abs() < 0.002 {
                self.fly = None;
            } else {
                busy = true;
            }
        }
        let eye = Eye::new(rect, plan.half, self);
        let scale = eye.scale;
        let focus = hovered.or(self.chosen);
        if focus != self.focus.0 {
            self.focus = (focus, now);
        }
        let near: HashSet<usize> = focus.map(|f| lots[f].uses.iter().chain(&lots[f].users).copied().filter(|o| *o != f).collect()).unwrap_or_default();
        let wanted = self.search.trim().to_lowercase();
        let found = |at: usize| !wanted.is_empty() && lots[at].low.contains(&wanted);
        let mut rise = vec![(1.0, 1.0); lots.len()];
        for (at, lot) in lots.iter().enumerate() {
            let since = age - 0.3 - lot.x.hypot(lot.y) / 15.0 * 1.7 - lot.chance * 0.35;
            rise[at] = rising(since);
            if (1.1..1.9).contains(&since) && (now as f32 * 50.0 % TAU + at as f32).sin() > 0.55 {
                rise[at].1 *= 0.3; // a tube that starts
            }
            // The power goes off round the chosen one, street after street, and comes back the same way.
            let lit = (focus.is_none() && wanted.is_empty()) || focus == Some(at) || near.contains(&at) || found(at);
            let goal = if lit { 1.0 } else { 0.06 };
            let late = moves && self.wave.is_some_and(|(from, t)| focus == Some(from) && ((now - t) * 17.0) < (lot.x - lots[from].x).hypot(lot.y - lots[from].y) as f64);
            if !late || goal > self.on[at] {
                self.on[at] += (goal - self.on[at]) * by(0.17);
            }
            busy |= (goal - self.on[at]).abs() > 0.01;
        }

        sky(painter, rect, night);
        let mut ink = Ink { mesh: Mesh::with_texture(atlas(painter.ctx())), night };
        // The ground, its blocks, its streets and their lamps.
        let (gx, gy) = plan.half;
        let quad = |x0: f32, y0: f32, x1: f32, y1: f32| [eye.see(x0, y0, 0.0), eye.see(x1, y0, 0.0), eye.see(x1, y1, 0.0), eye.see(x0, y1, 0.0)];
        let (edge_x, edge_y) = (gx as f32 + 0.75, gy as f32 + 0.75);
        let shown = (age / 0.9).min(1.0);
        let ground = quad(-edge_x, -edge_y, edge_x, edge_y);
        if night {
            let reach = edge_x.hypot(edge_y) * 1.5 * scale;
            ink.glow(eye.see(0.0, 0.0, 0.0), vec2(reach, reach * eye.tilt.0), colour(0x4a5cff), 0.16 * shown);
        }
        ink.shape(&ground, colour(if night { 0x15162a } else { 0xc3c4c8 }).gamma_multiply(shown));
        for at in 0..4 {
            ink.line(ground[at], ground[(at + 1) % 4], 1.4, colour(if night { 0x2c3054 } else { 0xaeb0b6 }).gamma_multiply(shown));
        }
        let pavement = colour(if night { 0x0c0d18 } else { 0xdcdad5 }).gamma_multiply(shown);
        for x in -gx..=gx {
            for y in -gy..=gy {
                let (x, y) = (x as f32, y as f32);
                ink.shape(&quad(x - 0.37, y - 0.37, x + 0.37, y + 0.37), pavement);
            }
        }
        if night {
            let lamp = colour(0xffc27a).gamma_multiply(shown * 0.55 * if focus.is_some() { 0.35 } else { 1.0 });
            for x in -gx..=gx + 1 {
                for y in -gy..=gy + 1 {
                    ink.disc(eye.see(x as f32 - 0.5, y as f32 - 0.5, 0.0), (scale * 0.028).max(0.9), lamp);
                }
            }
            for (at, lot) in lots.iter().enumerate() {
                let reach = scale * (0.8 + lot.wide * 1.9);
                ink.glow(eye.see(lot.x, lot.y, 0.0), vec2(reach, reach * eye.tilt.0), plan.colour(lot), 0.3 * self.on[at] * rise[at].1);
            }
        }
        if let Some(f) = focus {
            let reach = scale * 2.6;
            ink.glow(eye.see(lots[f].x, lots[f].y, 0.0), vec2(reach, reach * eye.tilt.0), plan.colour(&lots[f]), 0.55);
        }
        // The traffic: each car goes, by the streets, from a script to one it uses.
        if moves && age > 2.8 {
            for car in &mut self.cars {
                let (a, b) = plan.roads[car.road];
                let (a, b) = (&lots[a], &lots[b]);
                let (x, y, to_x, to_y) = (a.x + 0.5, a.y + 0.5, b.x + 0.5, b.y + 0.5);
                let first = (to_y - y).abs();
                let long = (first + (to_x - x).abs()).max(0.5);
                car.at += 0.035 * step / long;
                if car.at >= 1.0 {
                    // On to what that one uses, when it uses something.
                    let next: Vec<usize> = (0..plan.roads.len()).filter(|r| plan.roads[*r].0 == plan.roads[car.road].1).collect();
                    let pool = if next.is_empty() || roll(&mut self.dice) > 0.7 { None } else { Some(next) };
                    let pick = roll(&mut self.dice);
                    car.road = match pool {
                        Some(next) => next[(pick * next.len() as f32) as usize],
                        None => (pick * plan.roads.len() as f32) as usize,
                    };
                    car.at = 0.0;
                    continue;
                }
                let gone = car.at * long;
                let lane = 0.055;
                let at = if gone < first { eye.see(x + lane * (to_y - y).signum(), y + (to_y - y).signum() * gone, 0.0) }
                    else { eye.see(x + (to_x - x).signum() * (gone - first), to_y + lane, 0.0) };
                let seen = (car.at * 10.0).min((1.0 - car.at) * 10.0).min(1.0) * if focus.is_some() { 0.25 } else { 1.0 };
                let paint = plan.colour(a);
                if night {
                    ink.glow(at, vec2(scale, scale) * 0.2, paint, seen * 0.7);
                }
                ink.disc(at, (scale * 0.05).max(1.3), if night { theme::mix(paint, Color32::WHITE, 0.5) } else { paint }.gamma_multiply(seen));
            }
        }
        if let Some((from, t)) = self.wave {
            let far = ((now - t) * 17.0) as f32;
            if far > 34.0 || !moves {
                self.wave = None;
            } else {
                busy = true;
                let (middle, paint) = (eye.see(lots[from].x, lots[from].y, 0.0), plan.colour(&lots[from]).gamma_multiply((1.0 - far / 34.0) * 0.7));
                let point = |k: usize| middle + vec2((k as f32 / 72.0 * TAU).cos(), (k as f32 / 72.0 * TAU).sin() * eye.tilt.0) * far * scale;
                for k in 0..72 {
                    ink.line(point(k), point(k + 1), 2.0, paint);
                }
            }
        }

        // The buildings and the trees, the farthest first.
        enum Thing { Lot(usize), Tree(usize) }
        let mut things: Vec<(f32, Thing)> = lots.iter().enumerate().map(|(at, l)| (eye.depth(l.x, l.y), Thing::Lot(at)))
            .chain(plan.trees.iter().enumerate().map(|(at, t)| (eye.depth(t.x, t.y), Thing::Tree(at)))).collect();
        things.sort_by(|a, b| a.0.total_cmp(&b.0));
        let seen = rect.expand(40.0);
        let mut tops = vec![0.0; lots.len()];
        for (_, thing) in things {
            let at = match thing {
                Thing::Tree(at) => {
                    let tree = &plan.trees[at];
                    let grown = (age - 1.5).clamp(0.0, 1.0);
                    let (p, r) = (eye.see(tree.x, tree.y, tree.r * 1.5 * grown), tree.r * scale * grown);
                    if grown > 0.0 && seen.contains(p) {
                        let (dark, pale, lit) = if night { (0x12261f, 0x1c3a2b, 0x1f4434) } else { (0x7fae7a, 0xa5c48a, 0xb9d79c) };
                        ink.disc(p, r, theme::mix(colour(dark), colour(pale), tree.shade));
                        ink.disc(p - vec2(r * 0.25, r * 0.3), r * 0.55, colour(lit));
                    }
                    continue;
                }
                Thing::Lot(at) => at,
            };
            let lot = &lots[at];
            let (grown, power) = rise[at];
            let high = lot.high * grown;
            tops[at] = high + if lot.runs || lot.used > 11 { 0.4 } else { 0.0 };
            let foot = eye.see(lot.x, lot.y, 0.0);
            let reach = lot.wide * 1.5 * scale;
            if grown <= 0.01 || !seen.intersects(Rect::from_min_max(eye.see(lot.x, lot.y, tops[at]), foot).expand(reach + 4.0)) {
                continue;
            }
            let on = self.on[at];
            let picked = focus == Some(at);
            if picked && night {
                for (part, strength) in [(1.0, 0.3), (0.5, 0.4)] {
                    let wide = lot.wide * 2.6 * scale * part;
                    let beam = Rect::from_min_max(foot - vec2(wide, scale * 11.0), foot + vec2(wide, 0.0));
                    let light = ink.light(plan.colour(lot), strength);
                    ink.stamp(beam.center(), beam.size() / 2.0, BEAM, light);
                }
            }
            let look = Look { colour: plan.colour(lot), on, power, picked, eight: plan.services[lot.service].0 == "StarterPlayer", seed: lot.seed % 977 };
            let place = (lot.x, lot.y);
            if lot.used >= 8 {
                block(&mut ink, &eye, place, lot.wide, (0.0, high * 0.58), look, false);
                block(&mut ink, &eye, place, lot.wide * 0.74, (high * 0.58, high * 0.86), look, false);
                block(&mut ink, &eye, place, lot.wide * 0.46, (high * 0.86, high), look, true);
            } else if lot.high > 1.8 && lot.seed % 2 == 1 {
                block(&mut ink, &eye, place, lot.wide, (0.0, high * 0.7), look, false);
                block(&mut ink, &eye, place, lot.wide * 0.7, (high * 0.7, high), look, true);
            } else {
                block(&mut ink, &eye, place, lot.wide, (0.0, high), look, true);
            }
            if grown < 0.98 {
                continue;
            }
            if tops[at] > high {
                ink.line(eye.see(lot.x, lot.y, high), eye.see(lot.x, lot.y, tops[at]), 1.3, colour(if night { 0x8b93b8 } else { 0x555c75 }));
            }
            if lot.tested {
                let blink = if moves { 0.72 + 0.28 * ((now as f32 * 2.0) % TAU + lot.chance * 20.0).sin() } else { 1.0 } * (0.3 + 0.7 * on);
                let p = eye.see(lot.x, lot.y, tops[at] + 0.05);
                let reach = (scale * 0.26).max(5.0);
                ink.glow(p, vec2(reach, reach), colour(0x5dffa8), blink * if night { 0.8 } else { 0.32 });
                ink.disc(p, (scale * 0.045).max(1.4), colour(if night { 0xd5ffe8 } else { 0x149a58 }).gamma_multiply(blink));
            }
        }

        // The links of the one looked at: bridges of light from roof to roof.
        if let Some(f) = focus {
            let grown = if moves { eased(((now - self.focus.1) as f32 - 0.1) / 0.9) } else { 1.0 };
            busy |= grown < 1.0;
            for &other in &near {
                let uses = lots[f].uses.contains(&other);
                let (a, b) = if uses { (f, other) } else { (other, f) };
                let paint = if uses { plan.colour(&lots[f]) } else { colour(if night { 0xf1ecff } else { 0x3c3a48 }) };
                let (from, to) = (&lots[a], &lots[b]);
                let arch = 0.7 + (from.x - to.x).hypot(from.y - to.y) * 0.24;
                let at = |u: f32| eye.see(from.x + (to.x - from.x) * u, from.y + (to.y - from.y) * u, tops[a] + (tops[b] - tops[a]) * u + 4.0 * u * (1.0 - u) * arch);
                let part = |k: usize| if uses { k as f32 / 26.0 * grown } else { 1.0 - k as f32 / 26.0 * grown };
                for k in 0..26 {
                    let (p, q) = (at(part(k)), at(part(k + 1)));
                    ink.line(p, q, 6.0, paint.gamma_multiply(if night { 0.2 } else { 0.1 }));
                    ink.line(p, q, 1.8, paint.gamma_multiply(0.95));
                }
                if grown > 0.95 {
                    // What goes from the one that uses to the one used.
                    let u = if moves { ((now * 0.45 + other as f64 * 0.137) % 1.0) as f32 } else { 0.5 };
                    ink.disc(at(u), 3.2, paint.gamma_multiply((u * 8.0).min((1.0 - u) * 8.0).min(1.0)));
                }
            }
        }
        // A thin rain, by night.
        if night && moves {
            let drop = colour(0xb8c6ff).gamma_multiply(0.13);
            for i in 0..110 {
                let side = |at: f64, of: f32| (at % of as f64) as f32;
                let k = i as f64;
                let p = rect.left_top() + vec2(side(k * 137.5 + now * 60.0, rect.width() + 40.0) - 20.0, side(k * k * 31.7 + now * (620.0 + (i % 7) as f64 * 60.0), rect.height() + 60.0) - 30.0);
                ink.line(p, p + vec2(-2.0, 15.0), 1.0, drop);
            }
        }
        painter.add(Shape::mesh(ink.mesh));

        // The names, where there is room for them: the most used first.
        let mut taken = vec![Rect::NOTHING; 0];
        if self.chosen.is_some() {
            taken.push(rect.with_min_x(rect.right() - CARD));
        }
        let mut order: Vec<usize> = (0..lots.len()).collect();
        order.sort_by_key(|at| std::cmp::Reverse((Some(*at) == focus, found(*at), lots[*at].used)));
        let picky = focus.is_some() || !wanted.is_empty();
        let mut left = if picky { 60 } else { (26.0 * self.zoom * self.zoom).round() as usize };
        let mut said: Vec<Option<(Arc<egui::Galley>, f32)>> = vec![None; lots.len()];
        let font = |at: usize| {
            let used = lots[at].used;
            let size = if Some(at) == focus { 14.5 } else if used > 20 { 13.8 } else if used > 11 { 12.8 } else { 11.8 };
            if Some(at) == focus || used > 11 { theme::bold(size) } else { egui::FontId::proportional(size) }
        };
        let ink_of = theme::TEXT();
        for at in order {
            if left == 0 {
                break;
            }
            if picky && !(Some(at) == focus || near.contains(&at) || found(at)) || rise[at].0 < 0.97 {
                continue;
            }
            let p = eye.see(lots[at].x, lots[at].y, tops[at] + 0.12);
            if !rect.contains(p) {
                continue;
            }
            let words = painter.layout_no_wrap(lots[at].name.clone(), font(at), ink_of);
            for up in [14.0, 32.0, 50.0] {
                let place = Rect::from_center_size(p - vec2(0.0, up), vec2(words.size().x + 12.0, 19.0));
                if rect.shrink(4.0).with_max_y(rect.bottom() - 30.0).contains_rect(place) && !taken.iter().any(|t| t.intersects(place)) {
                    taken.push(place);
                    said[at] = Some((words, up));
                    left -= 1;
                    break;
                }
            }
        }
        for at in 0..lots.len() {
            let goal = if said[at].is_some() { 1.0 } else { 0.0 };
            let (seen, up) = &mut self.named[at];
            *seen += (goal - *seen) * by(0.16);
            busy |= (goal - *seen).abs() > 0.03;
            if let Some((_, now_up)) = &said[at] {
                *up = *now_up;
            }
            if *seen < 0.03 {
                continue;
            }
            let words = said[at].take().map(|(words, _)| words).unwrap_or_else(|| painter.layout_no_wrap(lots[at].name.clone(), font(at), ink_of));
            let p = eye.see(lots[at].x, lots[at].y, tops[at] + 0.12);
            let place = Rect::from_center_size(p - vec2(0.0, *up), vec2(words.size().x + 12.0, 19.0));
            let paint = plan.colour(&lots[at]);
            painter.line_segment([p - vec2(0.0, 1.0), pos2(p.x, place.bottom())], Stroke::new(1.2, paint.gamma_multiply(*seen * 0.6)));
            painter.rect(place, 6.0, colour(if night { 0x0c0d18 } else { 0xf6f3ee }).gamma_multiply(*seen * 0.86), Stroke::new(1.0, paint.gamma_multiply(*seen * 0.55)), egui::StrokeKind::Inside);
            painter.galley_with_override_text_color(place.center() - words.size() / 2.0, words, ink_of.gamma_multiply(*seen));
        }
        painter.rect_stroke(rect, 10.0, Stroke::new(1.0, theme::EDGE()), egui::StrokeKind::Inside);
        busy
    }

    fn choose(&mut self, lot: Option<usize>, now: f64) {
        if lot == self.chosen {
            return;
        }
        match lot {
            Some(at) => {
                if self.chosen.is_none() {
                    self.home = Some((self.offset, self.zoom));
                }
                self.fly = Some(Flight { zoom: self.zoom.max(1.5), offset: egui::Vec2::ZERO, to: Some(at) });
                self.wave = Some((at, now));
            }
            None => {
                if let Some((offset, zoom)) = self.home.take() {
                    self.fly = Some(Flight { zoom, offset, to: None });
                }
            }
        }
        self.chosen = lot;
    }

    /// The whole city again, as it was first seen.
    fn recentre(&mut self) {
        (self.chosen, self.home, self.yaw, self.pitch) = (None, None, YAW, PITCH);
        self.fly = Some(Flight { zoom: 1.0, offset: egui::Vec2::ZERO, to: None });
    }

    /// Takes a new reading of the code; what was chosen stays so if it is still there.
    fn build(&mut self, answer: &Arc<Reading>) {
        if self.plan.as_ref().is_some_and(|plan| Arc::ptr_eq(&plan.of, answer)) {
            return;
        }
        let path = |plan: &Plan, lot: usize| plan.of.as_ref().as_ref().ok().map(|m| m["nodes"][plan.lots[lot].node]["path"].clone());
        let was = self.chosen.and_then(|at| path(self.plan.as_ref()?, at));
        let plan = Plan::new(answer.clone());
        self.chosen = was.and_then(|was| (0..plan.lots.len()).find(|at| path(&plan, *at).as_ref() == Some(&was)));
        (self.fly, self.wave, self.focus) = (None, None, (None, 0.0));
        self.on.resize(plan.lots.len(), 1.0);
        self.named.resize(plan.lots.len(), (0.0, 14.0));
        let roads = plan.roads.len();
        self.cars = (0..if roads == 0 { 0 } else { 90.min(roads * 2) }).map(|i| Car { road: i * 53 % roads, at: roll(&mut self.dice) }).collect();
        self.plan = Some(plan);
    }
}

/// The page kept for who knows the words, with this project's own scripts in it.
fn secret(map: &Value, light: bool) -> String {
    let none = Vec::new();
    let nodes: Vec<Value> = map["nodes"].as_array().unwrap_or(&none).iter().map(|n| {
        let place = match n["service"].as_str().unwrap_or("") {
            "ServerScriptService" | "ServerStorage" => "server",
            service if service.starts_with("Starter") => "client",
            _ => "shared",
        };
        let inside: Vec<&str> = n["group"].as_str().unwrap_or("").split('.').skip(2).collect();
        serde_json::json!({"n": n["name"], "s": place, "g": inside, "k": kind_of(n), "l": n["lines"]})
    }).collect();
    let data = serde_json::json!({"nodes": nodes, "edges": map["edges"], "light": light}).to_string().replace("</", "<\\/");
    SECRET.replacen("__DATA__", &data, 1)
}

impl App {
    /// Opens the page kept for who knows the words. It closes back onto the map.
    fn open_secret(&mut self, map: &Value) {
        let folder = self.atelier.paths.data.join("sieste");
        let file = folder.join("sieste.html");
        let written = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&file, secret(map, theme::is_light())));
        if let Err(problem) = written {
            self.notice = format!("La page ne s'ouvre pas : {problem}");
            return;
        }
        let back = self.tab;
        self.open_mockup(file, "La sieste".to_owned());
        if let Some(open) = &mut self.mockup {
            open.whole(back);
        }
    }

    pub(super) fn map_tab(&mut self, ui: &mut egui::Ui, name: &str) {
        let Some(answer) = self.insights.map_of(&self.atelier, ui.ctx(), name) else { return waiting(ui) };
        let Ok(map) = answer.as_ref() else {
            ui.label(RichText::new("Pas de carte : ce projet n'a pas de default.project.json (Rojo).").color(theme::WEAK()));
            return;
        };
        let (now, step) = ui.input(|i| (i.time, (i.stable_dt * 60.0).clamp(0.05, 4.0)));
        let moves = self.moving();
        let view = &mut self.insights.map;
        if view.project != name {
            *view = CityView { project: name.to_owned(), zoom: 1.0, yaw: YAW, pitch: PITCH, born: now, dice: 5, ..Default::default() };
        }
        let fresh = view.plan.is_none();
        view.build(&answer);
        // A probe can show the city turned, zoomed, searched, or one of its buildings chosen:
        // ATELIER_PROBE_TURN="turn,tilt[,zoom]", ATELIER_PROBE_MAP_SEARCH, ATELIER_PROBE_MAP_CHOSEN.
        let mut entered = false;
        if fresh && self.probe.is_some() {
            if let Ok(angles) = std::env::var("ATELIER_PROBE_TURN") {
                let angles: Vec<f32> = angles.split(',').filter_map(|a| a.trim().parse().ok()).collect();
                if let [turn, tilt, ..] = angles[..] {
                    (view.yaw, view.pitch, view.zoom) = (turn, tilt, angles.get(2).copied().unwrap_or(1.0));
                }
            }
            if let Ok(wanted) = std::env::var("ATELIER_PROBE_MAP_SEARCH") {
                view.search = wanted;
            }
            if let Ok(wanted) = std::env::var("ATELIER_PROBE_MAP_CHOSEN") {
                view.search = wanted;
                entered = true;
            }
        }
        let Some(plan) = &view.plan else { return };
        let total = map["nodes"].as_array().map_or(0, Vec::len);
        let tests = total - plan.lots.len();
        // The row over the map: what each colour is, and a search.
        let (mut recentre, mut again) = (false, false);
        ui.horizontal(|ui| {
            for (at, (service, count)) in plan.services.iter().enumerate() {
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                ui.painter().rect_filled(Rect::from_center_size(dot.center(), vec2(9.0, 9.0)), 2.0, tint(service, at));
                ui.label(RichText::new(format!("{service} · {count}")).size(12.0).color(theme::TEXT()));
                ui.add_space(8.0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                recentre = tiny(ui, "Recentrer").clicked();
                again = moves && tiny(ui, "Reconstruire").on_hover_text("Revoir la ville sortir de terre").clicked();
                let field = ui.add(theme::field(egui::TextEdit::singleline(&mut view.search).hint_text("Chercher un script").desired_width(180.0)));
                entered |= field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
        });
        ui.label(RichText::new(format!("Un immeuble par script · haut : script long · large : très utilisé · lampe verte : il a ses tests ({tests} en tout)")).size(12.0).color(theme::WEAK()));
        let mut asked = false;
        if entered {
            let wanted = view.search.trim().to_lowercase();
            asked = wanted == SECRET_WORDS && !plan.lots.is_empty();
            let found = if wanted.is_empty() { None } else { plan.found(&wanted) };
            if asked || found.is_some() {
                view.search.clear();
            }
            if found.is_some() {
                view.choose(found, now);
            }
        }
        if recentre {
            view.recentre();
        }
        if again {
            view.choose(None, now);
            view.born = now;
            view.named.iter_mut().for_each(|n| n.0 = 0.0);
        }
        ui.add_space(6.0);
        let height = (ui.clip_rect().bottom() - ui.cursor().top() - 12.0).max(460.0);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, format!("Carte du code : {total} scripts")));
        let Some(half) = view.plan.as_ref().map(|plan| plan.half) else { return };
        let delta = response.drag_delta();
        if delta != egui::Vec2::ZERO {
            view.fly = None;
            if response.dragged_by(egui::PointerButton::Primary) {
                view.yaw -= delta.x * 0.006;
                view.pitch = (view.pitch + delta.y * 0.005).clamp(0.3, 1.45);
            } else {
                view.offset += delta;
            }
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                // Zoomed around the pointer; the page does not scroll meanwhile.
                view.fly = None;
                let before = view.zoom;
                view.zoom = (view.zoom * (scroll * 0.003).exp()).clamp(0.5, 7.0);
                if let Some(pointer) = response.hover_pos() {
                    let from_middle = pointer - rect.center() - vec2(0.0, 22.0) - view.offset;
                    view.offset -= from_middle * (view.zoom / before - 1.0);
                }
                ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }
        let card = Rect::from_min_size(rect.right_top() + vec2(-CARD, 10.0), vec2(CARD - 10.0, (rect.height() - 20.0).min(460.0)));
        let eye = Eye::new(rect, half, view);
        let over = response.hover_pos().filter(|_| !response.dragged()).and_then(|p| eye.pick(&view.plan.as_ref()?.lots, p));
        if over.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if response.clicked() {
            view.choose(over, now);
        }
        // With one chosen, the others are not lit in passing.
        let hovered = over.filter(|_| view.chosen.is_none());
        let still = hovered.is_none() && view.chosen.is_none() && view.search.trim().is_empty() && !response.is_pointer_button_down_on();
        if moves && still {
            view.yaw += 0.00055 * step;
        }
        let painter = ui.painter_at(rect);
        let busy = view.draw(&painter, rect, hovered, now, step, moves);
        painter.text(rect.left_bottom() + vec2(12.0, -10.0), egui::Align2::LEFT_BOTTOM,
                     "Glisse pour tourner la ville · clic droit glissé pour te déplacer · molette pour zoomer · clique un immeuble",
                     egui::FontId::proportional(11.0), theme::WEAK());
        if moves && busy {
            ui.ctx().request_repaint();
        } else if moves && ui.input(|i| i.viewport().focused) != Some(false) {
            // The city lives on by itself: sixty pictures a second are enough for that.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
        self.building_card(ui, name, map, card, now);
        if asked {
            self.open_secret(map);
        }
    }

    /// The card of the script chosen, over the corner of the map.
    fn building_card(&mut self, ui: &mut egui::Ui, name: &str, map: &Value, card: Rect, now: f64) {
        let view = &mut self.insights.map;
        let (Some(plan), Some(chosen)) = (&view.plan, view.chosen) else { return };
        let lot = &plan.lots[chosen];
        let node = &map["nodes"][lot.node];
        let text = |what: &str| node[what].as_str().unwrap_or("");
        let mut next = None;
        let folder = self.state["project_list"].as_array().and_then(|l| l.iter().find(|p| p["name"] == name)).and_then(|p| p["path"].as_str()).unwrap_or("");
        ui.scope_builder(egui::UiBuilder::new().max_rect(card).layout(Layout::top_down(Align::Min)), |ui| {
            egui::Frame::new().fill(theme::CARD()).stroke(Stroke::new(1.0, theme::EDGE())).corner_radius(10).inner_margin(12)
                .shadow(egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(if theme::is_light() { 30 } else { 90 }) })
                .glazed(ui, |ui| {
                    ui.set_width(card.width() - 24.0);
                    ui.horizontal(|ui| {
                        let (shown, _) = elide(ui, &lot.name, &theme::bold(16.0), ui.available_width() - 34.0);
                        ui.label(RichText::new(shown).font(theme::bold(16.0)).color(theme::TEXT()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if tiny(ui, "✕").on_hover_text("Fermer").clicked() {
                                next = Some(None);
                            }
                        });
                    });
                    let kind = match kind_of(node) { "server" => "Script serveur", "client" => "Script client", _ => "Module" };
                    ui.horizontal(|ui| {
                        let (place, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
                        script_symbol(ui.painter(), place.center(), 14.0, kind_of(node), theme::WEAK());
                        ui.label(RichText::new(format!("{kind} · {} lignes", node["lines"])).size(12.0).color(theme::WEAK()));
                    });
                    ui.label(RichText::new(text("group")).size(11.5).color(theme::WEAK()));
                    ui.label(RichText::new(text("path")).monospace().size(11.0).color(theme::WEAK()));
                    ui.horizontal(|ui| {
                        if tiny(ui, "Ouvrir le fichier").clicked() {
                            open_folder(&format!("{folder}/{}", text("path")));
                        }
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().id_salt("map card").auto_shrink([false, true]).show(ui, |ui| {
                        let title = |ui: &mut egui::Ui, title: &str, count: usize| {
                            ui.label(RichText::new(format!("{title} · {count}")).font(theme::bold(12.5)).color(theme::TEXT()));
                            if count == 0 {
                                ui.label(RichText::new("rien").small().color(theme::WEAK()));
                            }
                        };
                        for (name, list) in [("Utilise", &lot.uses), ("Utilisé par", &lot.users)] {
                            title(ui, name, list.len());
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                for &other in list {
                                    if tiny(ui, plan.lots[other].name.as_str()).clicked() {
                                        next = Some(Some(other));
                                    }
                                }
                            });
                            ui.add_space(6.0);
                        }
                        title(ui, "Testé par", lot.tests.len());
                        for &test in &lot.tests {
                            ui.label(RichText::new(map["nodes"][test]["name"].as_str().unwrap_or("")).size(12.0).color(theme::WEAK()));
                        }
                    });
                });
        });
        if let Some(next) = next {
            view.choose(next, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn city(count: usize) -> Plan {
        let nodes: Vec<Value> = (0..count).map(|i| json!({"name": format!("Script{i}"), "service": if i % 2 == 0 { "ReplicatedStorage" } else { "ServerScriptService" },
            "group": "ReplicatedStorage.Shared", "kind": if i == 1 { "test" } else { "module" }, "path": format!("src/{i}.luau"), "lines": 40 * i, "x": 0.0, "y": 0.0})).collect();
        // All use the first; the second is a test of it.
        let edges: Vec<Value> = (1..count).map(|i| json!([i, 0])).collect();
        Plan::new(Arc::new(Ok(json!({"nodes": nodes, "edges": edges}))))
    }

    #[test]
    fn each_script_has_its_own_block_and_the_tests_are_lamps_not_buildings() {
        for count in [0, 1, 3, 40, 600] {
            let plan = city(count);
            assert_eq!(plan.lots.len(), if count > 1 { count - 1 } else { count }, "a test is no building");
            let blocks: HashSet<(i32, i32)> = plan.lots.iter().map(|l| (l.x as i32, l.y as i32)).collect();
            assert_eq!(blocks.len(), plan.lots.len(), "no two on one block, even wanted at the same place");
            assert!(blocks.iter().all(|(x, y)| x.abs() <= plan.half.0 && y.abs() <= plan.half.1));
        }
        let plan = city(40);
        let first = &plan.lots[0];
        assert_eq!((first.used, first.tested, &first.tests), (38, true, &vec![1]));
        assert_eq!((first.x, first.y), (0.0, 0.0), "the most used has the place it wants");
        assert!(first.wide > plan.lots[1].wide, "the more used, the wider");
        assert!(plan.lots[30].high > plan.lots[2].high, "the longer, the higher");
        assert!(!plan.lots[1].tested);
        assert_eq!(plan.found("script12"), plan.lots.iter().position(|l| l.name == "Script12"));
        assert_eq!(plan.found("script"), Some(0), "the most used of those found");
        assert_eq!(plan.found("nothing"), None);
    }

    #[test]
    fn a_building_is_picked_where_it_is_seen_from_any_side() {
        let plan = city(60);
        let rect = Rect::from_min_size(pos2(40.0, 90.0), vec2(1100.0, 700.0));
        for (yaw, pitch, zoom) in [(YAW, PITCH, 1.0), (2.4, 0.3, 1.0), (-4.0, 1.45, 3.0)] {
            let view = CityView { yaw, pitch, zoom, ..Default::default() };
            let eye = Eye::new(rect, plan.half, &view);
            // Its roof may be behind a nearer one: then that one is picked.
            for (at, lot) in plan.lots.iter().enumerate() {
                let picked = eye.pick(&plan.lots, eye.see(lot.x, lot.y, lot.high)).expect("something is there");
                assert!(picked == at || eye.depth(plan.lots[picked].x, plan.lots[picked].y) > eye.depth(lot.x, lot.y), "{at} {picked}");
            }
            assert_eq!(eye.pick(&plan.lots, pos2(-9000.0, 0.0)), None);
        }
    }

    #[test]
    fn the_whole_ground_stays_in_the_map_whichever_way_it_turns() {
        let (plan, rect) = (city(250), Rect::from_min_size(pos2(40.0, 90.0), vec2(1040.0, 560.0)));
        for turn in 0..40 {
            for pitch in [0.3, PITCH, 1.45] {
                let eye = Eye::new(rect, plan.half, &CityView { yaw: turn as f32 * 0.17, pitch, zoom: 1.0, ..Default::default() });
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let p = eye.see(x * (plan.half.0 as f32 + 0.75), y * (plan.half.1 as f32 + 0.75), 0.0);
                    assert!(rect.contains(p), "{turn} {pitch}: {p:?}");
                }
            }
        }
    }

    #[test]
    fn a_building_comes_out_of_the_ground_then_its_light_comes() {
        assert_eq!(rising(-1.0), (0.0, 0.0));
        let (high, power) = rising(0.9);
        assert!(high > 0.5 && power == 0.0, "built before it is lit");
        assert_eq!(rising(9.0), (1.0, 1.0));
        assert_eq!((halo_at(0.0), halo_at(1.0)), (1.0, 0.0));
    }

    #[test]
    fn the_page_behind_the_words_holds_this_project_s_scripts_and_no_other() {
        let map = json!({"nodes": [{"name": "Arena</script>", "service": "ServerScriptService", "group": "ServerScriptService.Server.Fight", "kind": "server", "lines": 3, "path": "C:/secret"}], "edges": []});
        let page = secret(&map, true);
        assert!(page.contains(r#""n":"Arena<\/script>","s":"server","g":["Fight"],"k":"server","l":3"#), "its scripts, unable to close the script they are in");
        assert!(page.contains(r#""light":true"#) && !page.contains("__DATA__") && !page.contains("C:/secret"));
        assert!(!SECRET.contains("http://") && !SECRET.contains("https://"), "it asks nothing of anyone");
    }
}
