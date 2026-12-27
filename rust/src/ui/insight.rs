//! The tabs of a project's page besides its discussions: its tests, its commits,
//! its docs, its numbers, and for a game the map of its code and its art.
//!
//! Each is read from the project's folder in the background, and again now and then.

use std::collections::{HashMap, HashSet};

use super::pages::{chip, day_of, fact, open_folder, section};
use super::*;
use crate::insights::{ART_KINDS, local_date};

/// What a project's page shows under its head.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Shown {
    #[default]
    Discussions,
    Checks,
    Commits,
    Docs,
    Metrics,
    Map,
    Art(&'static str),
}

impl Shown {
    fn label(self) -> &'static str {
        match self {
            Shown::Discussions => "Discussions",
            Shown::Checks => "Tests & diagnostics",
            Shown::Commits => "Commits",
            Shown::Docs => "Docs",
            Shown::Metrics => "Métriques",
            Shown::Map => "Carte du code",
            Shown::Art(kind) => ART_KINDS.iter().find(|(k, _)| *k == kind).map(|(_, l)| *l).unwrap_or(""),
        }
    }

    /// For a probe: `ATELIER_PROBE_INSIGHT=map`.
    pub(super) fn named(name: &str) -> Option<Shown> {
        Some(match name {
            "discussions" => Shown::Discussions,
            "checks" => Shown::Checks,
            "commits" => Shown::Commits,
            "docs" => Shown::Docs,
            "metrics" => Shown::Metrics,
            "map" => Shown::Map,
            other => Shown::Art(ART_KINDS.iter().find(|(k, _)| *k == other)?.0),
        })
    }
}

/// The tabs of a project: the same for all, and a game's own after them.
pub(super) fn tabs_for(game: bool) -> Vec<Shown> {
    let mut tabs = vec![Shown::Discussions, Shown::Checks, Shown::Commits, Shown::Docs, Shown::Metrics];
    if game {
        tabs.push(Shown::Map);
        tabs.extend(ART_KINDS.iter().map(|(kind, _)| Shown::Art(kind)));
    }
    tabs
}

type Reading = Result<Value, String>;

#[derive(Default)]
pub(super) struct Insights {
    pub shown: Shown,
    /// Shared, not copied: a frame reads it without cloning a whole map or history.
    read: Arc<Mutex<HashMap<String, (Instant, Arc<Reading>)>>>,
    asked: Arc<Mutex<HashSet<String>>>,
    /// The note read, the commit opened, the piece of art chosen.
    doc: Option<String>,
    commit: Option<String>,
    art: Option<String>,
    search: String,
    commits_kind: u8,
    map: MapView,
    pictures: Pictures,
}

#[derive(Default)]
struct MapView {
    project: String,
    offset: egui::Vec2,
    zoom: f32,
    /// How far the map is turned round, left and right, then up and down.
    turn: f32,
    tilt: f32,
    chosen: Option<usize>,
    search: String,
    /// Points the player put elsewhere, by hand: for this time only.
    moved: HashMap<usize, [f32; 3]>,
    /// The points being carried, while the pointer is down.
    held: Vec<usize>,
}

/// How far the eye stands from the middle of the map: nearer points look bigger.
const EYE: f32 = 3.5;

/// A point of the map once turned: x to the right, y down, z towards the viewer.
pub(super) fn turned(p: [f32; 3], turn: f32, tilt: f32) -> [f32; 3] {
    let (s, c) = turn.sin_cos();
    let (x, z) = (p[0] * c + p[2] * s, -p[0] * s + p[2] * c);
    let (s, c) = tilt.sin_cos();
    [x, p[1] * c - z * s, p[1] * s + z * c]
}

/// The other way round: a move seen on the screen, back into the map.
pub(super) fn unturned(p: [f32; 3], turn: f32, tilt: f32) -> [f32; 3] {
    let (s, c) = tilt.sin_cos();
    let (y, z) = (p[1] * c + p[2] * s, -p[1] * s + p[2] * c);
    let (s, c) = turn.sin_cos();
    [p[0] * c - z * s, y, p[0] * s + z * c]
}

/// How much bigger a point at this depth looks.
pub(super) fn nearness(depth: f32) -> f32 {
    EYE / (EYE - depth).max(0.8)
}

/// A light that adds to what is under it, as neon does on a dark wall; on a
/// light theme, a plain see-through colour.
fn neon(colour: Color32, strength: f32) -> Color32 {
    let lit = colour.gamma_multiply(strength);
    if theme::is_light() { lit } else { Color32::from_rgba_premultiplied(lit.r(), lit.g(), lit.b(), 0) }
}

/// How much more a point shines while a search is typed: the scripts found a
/// tenth more, all the others a tenth less.
pub(super) fn search_shine(searching: bool, found: bool) -> f32 {
    match (searching, found) {
        (false, _) => 1.0,
        (true, true) => 1.1,
        (true, false) => 0.9,
    }
}

/// How strong a point's glow is at `t` of its reach (0 the middle, 1 the edge):
/// soft, and nothing at the edge, so no square shows round it.
pub(super) fn halo_at(t: f32) -> f32 {
    ((-t * t * 2.4).exp() * (1.0 - t * t)).clamp(0.0, 1.0)
}

/// One small picture of a glow, made once and drawn under every point: four
/// corners each, where three circles took hundreds of points.
fn halo_texture(ctx: &egui::Context) -> egui::TextureId {
    let key = egui::Id::new("map-halo");
    if let Some(texture) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return texture.id();
    }
    const SIDE: usize = 64;
    let pixels: Vec<Color32> = (0..SIDE * SIDE).map(|i| {
        let (x, y) = ((i % SIDE) as f32 + 0.5, (i / SIDE) as f32 + 0.5);
        let t = ((x - SIDE as f32 / 2.0).hypot(y - SIDE as f32 / 2.0) / (SIDE as f32 / 2.0)).min(1.0);
        // Stored as the screen shows it: a texture is read back in light, not in shades.
        let a = (halo_at(t).powf(1.0 / 2.2) * 255.0).round() as u8;
        Color32::from_rgba_premultiplied(a, a, a, a)
    }).collect();
    let texture = ctx.load_texture("map-halo", egui::ColorImage::new([SIDE, SIDE], pixels), egui::TextureOptions::LINEAR);
    let id = texture.id();
    ctx.data_mut(|d| d.insert_temp(key, texture));
    id
}

/// The kinds of script, as the map and its legend name them.
pub(super) const SCRIPT_KINDS: [(&str, &str); 4] = [("server", "Serveur"), ("client", "Client"), ("module", "Module"), ("test", "Test")];

/// A script's kind as the map reads it: anything unknown is a module.
fn kind_of(node: &Value) -> &'static str {
    match node["kind"].as_str() {
        Some("server") => "server",
        Some("client") => "client",
        Some("test") => "test",
        _ => "module",
    }
}

/// The symbol of a kind of script, in thin lines in a square of `size`:
/// a server is two stacked racks, a client a screen, a module a hexagon
/// holding a dot, a test a flask.
pub(super) fn script_symbol(painter: &egui::Painter, centre: egui::Pos2, size: f32, kind: &str, colour: Color32) {
    let at = |x: f32, y: f32| centre + vec2(x, y) * size;
    let stroke = egui::Stroke::new((size * 0.085).max(1.1), colour);
    let line = |points: Vec<egui::Pos2>, closed: bool| {
        if closed {
            painter.add(egui::Shape::closed_line(points, stroke));
        } else {
            painter.add(egui::Shape::line(points, stroke));
        }
    };
    let round = (size * 0.08).max(1.0);
    match kind {
        "server" => {
            for top in [-0.42, 0.04] {
                painter.rect_stroke(egui::Rect::from_min_max(at(-0.44, top), at(0.44, top + 0.38)), round, stroke, egui::StrokeKind::Middle);
                painter.circle_filled(at(-0.24, top + 0.19), (size * 0.06).max(1.0), colour);
                line(vec![at(0.0, top + 0.19), at(0.27, top + 0.19)], false);
            }
        }
        "client" => {
            painter.rect_stroke(egui::Rect::from_min_max(at(-0.46, -0.38), at(0.46, 0.2)), round, stroke, egui::StrokeKind::Middle);
            line(vec![at(0.0, 0.2), at(0.0, 0.38)], false);
            line(vec![at(-0.22, 0.4), at(0.22, 0.4)], false);
        }
        "test" => {
            line(vec![at(-0.12, -0.42), at(-0.12, -0.1), at(-0.42, 0.4), at(0.42, 0.4), at(0.12, -0.1), at(0.12, -0.42)], false);
            line(vec![at(-0.22, -0.42), at(0.22, -0.42)], false);
            line(vec![at(-0.27, 0.15), at(0.27, 0.15)], false);
        }
        _ => {
            let corners: Vec<egui::Pos2> = (0..6).map(|k| {
                let angle = std::f32::consts::FRAC_PI_3 * k as f32 - std::f32::consts::FRAC_PI_2;
                at(angle.cos() * 0.46, angle.sin() * 0.46)
            }).collect();
            line(corners, true);
            painter.circle_filled(centre, (size * 0.11).max(1.0), colour);
        }
    }
}

/// A point of the map in the shape of its kind: a module round, a server
/// square, a client a diamond, a test a triangle.
fn script_point(painter: &egui::Painter, centre: egui::Pos2, size: f32, kind: &str, colour: Color32) {
    let at = |x: f32, y: f32| centre + vec2(x, y) * size;
    match kind {
        "server" => {
            painter.rect_filled(egui::Rect::from_center_size(centre, vec2(size * 1.8, size * 1.8)), size * 0.3, colour);
        }
        "client" => {
            painter.add(egui::Shape::convex_polygon(vec![at(0.0, -1.25), at(1.25, 0.0), at(0.0, 1.25), at(-1.25, 0.0)], colour, egui::Stroke::NONE));
        }
        "test" => {
            painter.add(egui::Shape::convex_polygon(vec![at(0.0, -1.25), at(1.15, 0.8), at(-1.15, 0.8)], colour, egui::Stroke::NONE));
        }
        _ => {
            painter.circle_filled(centre, size, colour);
        }
    }
}

/// Pictures read from files in the background, then drawn: path → when it changed.
/// Once on the graphics card, a picture's pixels leave the memory; the pictures
/// not seen for a while leave the card too, past PICTURES_KEPT.
#[derive(Default)]
struct Pictures {
    decoded: Arc<Mutex<HashMap<String, (f64, u32, u32, Vec<u8>)>>>,
    asked: Arc<Mutex<HashSet<String>>>,
    textures: HashMap<String, (f64, egui::TextureHandle, Instant)>,
}

/// How many pictures stay on the graphics card at most.
const PICTURES_KEPT: usize = 64;

/// The longest side a picture keeps: more is never seen on the page, and a big
/// render would hold four bytes a pixel for nothing.
pub(super) const PICTURE_SIDE: u32 = 1024;

/// Halved (each pixel the mean of four) until its longest side is PICTURE_SIDE or less.
pub(super) fn shrunk(mut width: u32, mut height: u32, mut pixels: Vec<u8>) -> (u32, u32, Vec<u8>) {
    while width.max(height) > PICTURE_SIDE && width >= 2 && height >= 2 {
        let (half_w, half_h) = (width / 2, height / 2);
        let mut half = vec![0u8; (half_w * half_h * 4) as usize];
        for y in 0..half_h {
            for x in 0..half_w {
                for c in 0..4 {
                    let at = |dx: u32, dy: u32| pixels[(((y * 2 + dy) * width + x * 2 + dx) * 4 + c) as usize] as u32;
                    half[((y * half_w + x) * 4 + c) as usize] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
                }
            }
        }
        (width, height, pixels) = (half_w, half_h, half);
    }
    (width, height, pixels)
}

impl Pictures {
    fn get(&mut self, ctx: &egui::Context, path: &str, updated: f64) -> Option<egui::TextureHandle> {
        if let Some((at, texture, seen)) = self.textures.get_mut(path)
            && *at == updated {
            *seen = Instant::now();
            return Some(texture.clone());
        }
        let decoded = {
            let mut decoded = self.decoded.lock().unwrap();
            match decoded.get(path) {
                Some(d) if d.0 == updated => decoded.remove(path),
                _ => None,
            }
        };
        match decoded {
            Some((at, width, height, pixels)) => {
                let image = egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &pixels);
                drop(pixels);
                let texture = ctx.load_texture(format!("art:{path}"), image, egui::TextureOptions::LINEAR);
                self.textures.insert(path.to_owned(), (at, texture.clone(), Instant::now()));
                while self.textures.len() > PICTURES_KEPT {
                    let Some(oldest) = self.textures.iter().min_by_key(|(_, (_, _, seen))| *seen).map(|(p, _)| p.clone()) else { break };
                    // Read again from its file if it is wanted later.
                    if let Some((at, _, _)) = self.textures.remove(&oldest) {
                        self.asked.lock().unwrap().remove(&format!("{oldest}\u{1f}{at}"));
                    }
                }
                Some(texture)
            }
            None => {
                let key = format!("{path}\u{1f}{updated}");
                if self.asked.lock().unwrap().insert(key) {
                    let (decoded, path, ctx) = (self.decoded.clone(), path.to_owned(), ctx.clone());
                    std::thread::spawn(move || {
                        if let Some((width, height, pixels)) = std::fs::read(&path).ok().and_then(|b| crate::blender::rgba(&b).ok()) {
                            let (width, height, pixels) = shrunk(width, height, pixels);
                            decoded.lock().unwrap().insert(path, (updated, width, height, pixels));
                            ctx.request_repaint();
                        }
                    });
                }
                None
            }
        }
    }
}

impl Insights {
    /// What the Atelier answers about a project, read in the background; again once
    /// `fresh` seconds old. Nothing until the first answer.
    fn get(&self, atelier: &Arc<Atelier>, ctx: &egui::Context, project: &str, what: &str, detail: &str, fresh: u64) -> Option<Arc<Reading>> {
        let key = format!("{project}\u{1f}{what}\u{1f}{detail}");
        let known = self.read.lock().unwrap().get(&key).cloned();
        let stale = known.as_ref().is_none_or(|(at, _)| at.elapsed().as_secs() >= fresh);
        if stale && self.asked.lock().unwrap().insert(key.clone()) {
            let (atelier, read, asked, ctx) = (atelier.clone(), self.read.clone(), self.asked.clone(), ctx.clone());
            let (project, what, detail) = (project.to_owned(), what.to_owned(), detail.to_owned());
            std::thread::spawn(move || {
                let answer = atelier.insight(&project, &what, &detail).map_err(|p| p.to_string());
                read.lock().unwrap().insert(key.clone(), (Instant::now(), Arc::new(answer)));
                asked.lock().unwrap().remove(&key);
                ctx.request_repaint();
            });
        }
        known.map(|(_, answer)| answer)
    }
}

pub(super) const MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
const DAYS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];

/// "26 décembre à 12:32", on the player's clock.
pub(super) fn day_and_hour(at: f64) -> String {
    let Some([_, month, day, hour, minute]) = crate::system::local_time(at) else { return "?".to_owned() };
    format!("{day} {} à {hour}:{minute:02}", MONTHS[usize::from(month).clamp(1, 12) - 1])
}

/// "Aujourd'hui", "Hier", "samedi 14 novembre", with the year when it is not this one.
pub(super) fn day_title(time: f64, offset: f64) -> String {
    let now = crate::system::now();
    let (year, month, day, weekday, _, _) = local_date(time, offset);
    let today = local_date(now, offset);
    let yesterday = local_date(now - 86_400.0, offset);
    if (year, month, day) == (today.0, today.1, today.2) {
        return "Aujourd'hui".to_owned();
    }
    if (year, month, day) == (yesterday.0, yesterday.1, yesterday.2) {
        return "Hier".to_owned();
    }
    let words = format!("{} {day} {}", DAYS[weekday as usize], MONTHS[month as usize - 1]);
    if year == today.0 { words } else { format!("{words} {year}") }
}

fn waiting(ui: &mut egui::Ui) {
    ui.add_space(20.0);
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(RichText::new("Lecture du projet…").color(theme::WEAK()));
    });
}

fn thousands(number: u64) -> String {
    let digits: Vec<char> = number.to_string().chars().collect();
    let mut grouped = String::new();
    for (at, digit) in digits.iter().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            grouped.push('\u{202f}');
        }
        grouped.push(*digit);
    }
    grouped
}

/// A card with a big number and what it counts.
fn number_card(ui: &mut egui::Ui, width: f32, number: &str, label: &str, under: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 86.0), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("{label} : {number}")));
    let painter = ui.painter();
    glass::slab(painter, rect, 10.0, theme::CARD(), egui::Stroke::new(1.0, theme::EDGE()));
    painter.text(rect.left_top() + vec2(14.0, 12.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(12.0), theme::WEAK());
    painter.text(rect.left_top() + vec2(14.0, 32.0), egui::Align2::LEFT_TOP, number, theme::bold(24.0), theme::TEXT());
    if !under.is_empty() {
        painter.text(rect.left_bottom() + vec2(14.0, -10.0), egui::Align2::LEFT_BOTTOM, under, egui::FontId::proportional(11.0), theme::WEAK());
    }
}

/// The colours of the map's places, one each, in order.
fn place_colour(at: usize) -> Color32 {
    let colours = [theme::ACCENT(), Color32::from_rgb(98, 160, 255), Color32::from_rgb(110, 196, 132), Color32::from_rgb(214, 120, 210),
                   theme::GLOW3(), Color32::from_rgb(150, 132, 255), Color32::from_rgb(90, 196, 200)];
    colours[at % colours.len()]
}

// --- A little Markdown ------------------------------------------------------

/// One line's words with **bold**, `code` and [links](...) shown as such.
fn inline(text: &str, size: f32, colour: Color32, strong: bool) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let plain = |strong: bool| egui::TextFormat { font_id: if strong { theme::bold(size) } else { egui::FontId::proportional(size) }, color: colour, ..Default::default() };
    let code = egui::TextFormat { font_id: egui::FontId::monospace(size - 1.0), color: theme::TEXT(), background: theme::IDLE(), ..Default::default() };
    let mut bold = strong;
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("**") {
            if !strong {
                bold = !bold;
            }
            rest = after;
            continue;
        }
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`') {
            job.append(&after[..end], 0.0, code.clone());
            rest = &after[end + 1..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('[')
            && let Some(end) = after.find("](")
            && let Some(close) = after[end..].find(')') {
            job.append(&after[..end], 0.0, egui::TextFormat { underline: egui::Stroke::new(1.0, theme::ACCENT().gamma_multiply(0.6)), ..plain(bold) });
            rest = &after[end + close + 1..];
            continue;
        }
        let next = rest.char_indices().skip(1).find(|(_, c)| *c == '*' || *c == '`' || *c == '[').map(|(i, _)| i).unwrap_or(rest.len());
        let (piece, after) = rest.split_at(next);
        job.append(piece, 0.0, plain(bold));
        rest = after;
    }
    job.wrap.max_width = f32::INFINITY;
    job
}

/// Markdown as the notes use it: headings, lists, quotes, code blocks, tables.
pub(super) fn markdown(ui: &mut egui::Ui, text: &str) {
    let width = ui.available_width();
    let mut in_code = false;
    let mut code = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            if in_code {
                egui::Frame::new().fill(theme::DEEP()).corner_radius(6).inner_margin(8).show(ui, |ui| {
                    ui.set_width(width - 16.0);
                    ui.add(egui::Label::new(RichText::new(code.trim_end()).monospace().size(12.0).color(theme::TEXT())).wrap());
                });
                ui.add_space(4.0);
                code.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code.push_str(line);
            code.push('\n');
            continue;
        }
        let trimmed = line.trim();
        let wrapped = |ui: &mut egui::Ui, job: egui::text::LayoutJob| {
            let mut job = job;
            job.wrap.max_width = ui.available_width();
            ui.add(egui::Label::new(job).wrap());
        };
        if trimmed.is_empty() {
            ui.add_space(6.0);
        } else if let Some(title) = trimmed.strip_prefix("# ") {
            ui.add_space(6.0);
            wrapped(ui, inline(title, 21.0, theme::TEXT(), true));
            ui.add_space(2.0);
        } else if let Some(title) = trimmed.strip_prefix("## ") {
            ui.add_space(8.0);
            wrapped(ui, inline(title, 17.0, theme::TEXT(), true));
            let (rule, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(rule, 0.0, theme::EDGE());
        } else if let Some(title) = trimmed.strip_prefix("### ").or_else(|| trimmed.strip_prefix("#### ")) {
            ui.add_space(4.0);
            wrapped(ui, inline(title, 14.5, theme::TEXT(), true));
        } else if trimmed.starts_with('|') {
            if !trimmed.chars().all(|c| "|-: ".contains(c)) {
                let cells: Vec<&str> = trimmed.trim_matches('|').split('|').map(str::trim).collect();
                ui.horizontal(|ui| {
                    let each = (ui.available_width() / cells.len().max(1) as f32 - 8.0).max(40.0);
                    for cell in cells {
                        ui.allocate_ui(vec2(each, 10.0), |ui| {
                            ui.set_width(each);
                            wrapped(ui, inline(cell, 12.5, theme::TEXT(), false));
                        });
                    }
                });
                let (rule, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().rect_filled(rule, 0.0, theme::EDGE().gamma_multiply(0.6));
            }
        } else if let Some(quote) = trimmed.strip_prefix('>') {
            ui.horizontal(|ui| {
                let (bar, _) = ui.allocate_exact_size(vec2(3.0, 18.0), Sense::hover());
                ui.painter().rect_filled(bar, 1.5, theme::ACCENT().gamma_multiply(0.7));
                wrapped(ui, inline(quote.trim(), 13.0, theme::WEAK(), false));
            });
        } else {
            let depth = (line.len() - line.trim_start().len()) / 2;
            let bullet = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")).map(|t| ("•".to_owned(), t))
                .or_else(|| {
                    let (number, rest) = trimmed.split_once(". ")?;
                    number.chars().all(|c| c.is_ascii_digit()).then(|| (format!("{number}."), rest))
                });
            match bullet {
                Some((mark, words)) => {
                    ui.horizontal_top(|ui| {
                        ui.add_space(6.0 + 16.0 * depth as f32);
                        ui.label(RichText::new(mark).size(13.0).color(theme::ACCENT()));
                        let words = words.strip_prefix("[ ] ").map(|w| format!("☐ {w}"))
                            .or_else(|| words.strip_prefix("[x] ").map(|w| format!("☑ {w}"))).unwrap_or_else(|| words.to_owned());
                        wrapped(ui, inline(&words, 13.0, theme::TEXT(), false));
                    });
                }
                None => wrapped(ui, inline(trimmed, 13.0, theme::TEXT(), false)),
            }
        }
    }
    if in_code && !code.is_empty() {
        ui.add(egui::Label::new(RichText::new(code.trim_end()).monospace().size(12.0)).wrap());
    }
}

/// A tab: its word alone, on a soft light when it is the one shown.
fn tab_word(ui: &mut egui::Ui, tab: Shown, chosen: bool) -> egui::Response {
    let word = if tab == Shown::Checks { "Tests" } else { tab.label() };
    let font = if chosen { theme::bold(14.0) } else { egui::FontId::proportional(14.0) };
    let width = ui.painter().layout_no_wrap(word.to_owned(), font.clone(), theme::TEXT()).size().x + 28.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, chosen, tab.label()));
    let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
    if chosen {
        ui.painter().rect_filled(rect, theme::pill(rect, 8.0), theme::ACCENT().gamma_multiply(0.32));
    } else if lit > 0.0 {
        ui.painter().rect_filled(rect, theme::pill(rect, 8.0), theme::HOVER().gamma_multiply(0.6 * lit));
    }
    let ink = if chosen { theme::STRONG() } else { theme::mix(theme::mix(theme::WEAK(), theme::TEXT(), 0.6), theme::TEXT(), lit) };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, word, font, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl App {
    /// The tabs' row of a project's page. The tab shown, kept if this project has it.
    pub(super) fn insight_tabs(&mut self, ui: &mut egui::Ui, game: bool) -> Shown {
        let tabs = tabs_for(game);
        if !tabs.contains(&self.insights.shown) {
            self.insights.shown = Shown::Discussions;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for tab in &tabs {
                // A thin line between what every project has and a game's own.
                if game && *tab == Shown::Map {
                    let (rule, _) = ui.allocate_exact_size(vec2(17.0, 32.0), Sense::hover());
                    ui.painter().vline(rule.center().x, rule.y_range().shrink(6.0), egui::Stroke::new(1.0, theme::HELD()));
                }
                if tab_word(ui, *tab, self.insights.shown == *tab).clicked() {
                    self.insights.shown = *tab;
                }
            }
        });
        ui.add_space(12.0);
        self.insights.shown
    }

    /// The body of a tab other than the discussions.
    pub(super) fn insight_body(&mut self, ui: &mut egui::Ui, name: &str, path: &str, shown: Shown) {
        match shown {
            Shown::Discussions => {}
            Shown::Checks => self.checks_tab(ui, name, path),
            Shown::Commits => self.commits_tab(ui, name),
            Shown::Docs => self.docs_tab(ui, name),
            Shown::Metrics => self.metrics_tab(ui, name),
            Shown::Map => self.map_tab(ui, name),
            Shown::Art(kind) => self.art_tab(ui, name, kind),
        }
    }

    // --- Tests & diagnostics --------------------------------------------------

    fn checks_tab(&mut self, ui: &mut egui::Ui, name: &str, _path: &str) {
        let view = self.project_views.lock().unwrap().get(name).cloned().unwrap_or(Value::Null);
        let test = self.atelier.config()["projects"][name].get("test").cloned();
        let command = crate::projects::command_of(test.as_ref());
        let run = self.atelier.projects.run_view(name);
        let state = run["state"].as_str().unwrap_or("");
        if state == "running" {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
        section(ui, "Tests", if command.is_empty() { "" } else { "La suite de tests du projet, lancée ici, sur sa branche actuelle." });
        if command.is_empty() {
            ui.label(RichText::new("Aucune commande de tests pour ce projet.").color(theme::WEAK()));
            ui.add_space(6.0);
        }
        egui::Frame::new().fill(theme::CARD()).stroke(egui::Stroke::new(1.0, theme::EDGE())).corner_radius(10).inner_margin(14).glazed(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (colour, words) = match state {
                    "running" => (RUN, "En cours…".to_owned()),
                    "passed" => (OK, "Réussis".to_owned()),
                    "failed" => (BAD, "En échec".to_owned()),
                    _ => (theme::WEAK(), "Pas encore lancés depuis l'ouverture de l'app".to_owned()),
                };
                let (dot, _) = ui.allocate_exact_size(vec2(14.0, 20.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 6.0, colour);
                ui.label(RichText::new(words).font(theme::bold(16.0)).color(theme::TEXT()));
                if !run["summary"].as_str().unwrap_or("").is_empty() {
                    ui.label(RichText::new(run["summary"].as_str().unwrap_or("")).color(theme::WEAK()));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !command.is_empty() {
                        let label = if state == "running" { "En cours…" } else { "Lancer les tests" };
                        let enabled = state != "running";
                        let button = ui.add_enabled_ui(enabled, |ui| icon_button(ui, Some(icon::PLAY), label, Look::Main, None)).inner;
                        if button.on_hover_text(command.join(" ")).clicked()
                            && let Err(problem) = self.atelier.run_project_tests(name) {
                            self.notice = problem.to_string();
                        }
                    }
                });
            });
            if let Some(started) = run["started"].as_f64() {
                ui.label(RichText::new(format!("{} · {} s · {}", day_of(started), run["seconds"], command.join(" "))).small().color(theme::WEAK()));
            }
        });
        let output = self.atelier.projects.output_of(name);
        let problems = crate::insights::problems(&output, 60);
        if state == "failed" || !problems.is_empty() {
            ui.add_space(12.0);
            section(ui, "Ce qui ne va pas", "Les lignes de la sortie qui parlent d'un échec ou d'une erreur.");
            egui::Frame::new().fill(theme::DEEP()).corner_radius(8).inner_margin(10).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if problems.is_empty() {
                    ui.label(RichText::new("Aucune ligne claire : regarde la sortie complète.").color(theme::WEAK()));
                }
                for line in &problems {
                    ui.add(egui::Label::new(RichText::new(line).monospace().size(12.0).color(BAD)).wrap());
                }
            });
        }
        if !output.is_empty() {
            ui.add_space(8.0);
            egui::CollapsingHeader::new("Sortie complète").id_salt(("output", name)).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("test output").max_height(320.0).stick_to_bottom(true).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(crate::system::tail(&output, 20_000)).monospace().size(11.5)).wrap());
                });
            });
        }
        ui.add_space(16.0);
        section(ui, "État", "");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            match (view["branch"].as_str(), view["changes"].as_i64().unwrap_or(0)) {
                (None, _) => fact(ui, "lecture…"),
                (Some(""), _) => fact(ui, "pas sous git"),
                (Some(branch), 0) => fact(ui, &format!("branche {branch} · rien en attente")),
                (Some(branch), n) => fact(ui, &format!("branche {branch} · {n} fichier{} modifié{} pas encore commité{}", if n > 1 { "s" } else { "" }, if n > 1 { "s" } else { "" }, if n > 1 { "s" } else { "" })),
            }
            if view["roblox"] == true {
                fact(ui, if view["rojo"]["running"] == true { "Rojo lancé" } else { "Rojo arrêté" });
                fact(ui, if view["studio"] == true { "Roblox Studio ouvert" } else { "Roblox Studio fermé" });
            }
        });
    }

    // --- Commits ---------------------------------------------------------------

    fn commits_tab(&mut self, ui: &mut egui::Ui, name: &str) {
        let Some(answer) = self.insights.get(&self.atelier, ui.ctx(), name, "history", "", 20) else { return waiting(ui) };
        let none = Vec::new();
        let commits = match answer.as_ref() {
            Ok(list) => list.as_array().unwrap_or(&none),
            Err(_) => {
                ui.label(RichText::new("Ce projet n'est pas sous git : il n'a pas d'historique.").color(theme::WEAK()));
                return;
            }
        };
        ui.horizontal(|ui| {
            for (at, label) in ["Tous", "Fusions", "Avec Claude"].iter().enumerate() {
                if chip(ui, label, self.insights.commits_kind == at as u8).clicked() {
                    self.insights.commits_kind = at as u8;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(theme::field(egui::TextEdit::singleline(&mut self.insights.search).hint_text("Chercher un commit").desired_width(200.0)));
            });
        });
        ui.add_space(8.0);
        let search = self.insights.search.trim().to_lowercase();
        let shown: Vec<&Value> = commits.iter().filter(|c| match self.insights.commits_kind {
            1 => c["merge"] == true,
            2 => c["claude"] == true,
            _ => true,
        }).filter(|c| search.is_empty() || c["subject"].as_str().unwrap_or("").to_lowercase().contains(&search)
            || c["body"].as_str().unwrap_or("").to_lowercase().contains(&search) || c["short"].as_str().unwrap_or("").starts_with(&search)).take(200).collect();
        if shown.is_empty() {
            ui.label(RichText::new("Aucun commit ici.").color(theme::WEAK()));
        }
        let mut last_day = String::new();
        for commit in shown {
            let (time, offset) = (commit["time"].as_f64().unwrap_or(0.0), commit["offset"].as_f64().unwrap_or(0.0));
            let day = day_title(time, offset);
            if day != last_day {
                ui.add_space(if last_day.is_empty() { 0.0 } else { 10.0 });
                ui.label(RichText::new(&day).font(theme::bold(13.0)).color(theme::WEAK()));
                ui.add_space(2.0);
                last_day = day;
            }
            self.commit_row(ui, name, commit);
        }
    }

    fn commit_row(&mut self, ui: &mut egui::Ui, name: &str, commit: &Value) {
        let hash = commit["hash"].as_str().unwrap_or("").to_owned();
        let open = self.insights.commit.as_deref() == Some(hash.as_str());
        let subject = commit["subject"].as_str().unwrap_or("").to_owned();
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Commit : {subject}")));
        let painter = ui.painter();
        let fill = if open { theme::HOVER() } else if response.hovered() { theme::IDLE() } else { theme::CARD() };
        glass::slab(painter, rect, 8.0, fill, egui::Stroke::new(1.0, if open { theme::ACCENT().gamma_multiply(0.7) } else { theme::EDGE() }));
        let mark = egui::pos2(rect.left() + 18.0, rect.center().y);
        if commit["merge"] == true {
            painter.circle(mark, 5.5, theme::ACCENT(), egui::Stroke::new(2.0, theme::ACCENT().gamma_multiply(0.4)));
        } else {
            painter.circle_stroke(mark, 4.5, egui::Stroke::new(1.5, theme::WEAK()));
        }
        let right = format!("+{}  −{}  ·  {} fichier{}", commit["added"], commit["removed"], commit["files"], if commit["files"].as_u64().unwrap_or(0) > 1 { "s" } else { "" });
        let right_width = ui.painter().layout_no_wrap(right.clone(), egui::FontId::proportional(12.0), theme::WEAK()).size().x;
        let (shown, cut) = elide(ui, &subject, &theme::bold(13.5), (rect.width() - 50.0 - right_width - 20.0).max(80.0));
        let (_, _, _, _, hour, minute) = local_date(commit["time"].as_f64().unwrap_or(0.0), commit["offset"].as_f64().unwrap_or(0.0));
        let mut under = format!("{} · {} · {hour:02}:{minute:02}", commit["short"].as_str().unwrap_or(""), commit["author"].as_str().unwrap_or(""));
        if commit["claude"] == true {
            under.push_str(" · avec Claude");
        }
        if let Some(branch) = commit["branch"].as_str().filter(|b| !b.is_empty()) {
            under.push_str(&format!(" · fusion de {branch}"));
        }
        let painter = ui.painter();
        painter.text(egui::pos2(rect.left() + 34.0, rect.top() + 15.0), egui::Align2::LEFT_CENTER, shown, theme::bold(13.5), theme::TEXT());
        painter.text(egui::pos2(rect.left() + 34.0, rect.top() + 32.0), egui::Align2::LEFT_CENTER, under, egui::FontId::proportional(11.5), theme::WEAK());
        let mut job = egui::text::LayoutJob::default();
        let format = |colour: Color32| egui::TextFormat { font_id: egui::FontId::proportional(12.0), color: colour, ..Default::default() };
        if commit["merge"] == true && commit["files"] == 0 {
            job.append("fusion", 0.0, format(theme::ACCENT()));
        } else {
            job.append(&format!("+{}", commit["added"]), 0.0, format(OK));
            job.append(&format!("  −{}", commit["removed"]), 0.0, format(BAD));
            job.append(&format!("  ·  {} fichier{}", commit["files"], if commit["files"].as_u64().unwrap_or(0) > 1 { "s" } else { "" }), 0.0, format(theme::WEAK()));
        }
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(egui::pos2(rect.right() - 14.0 - galley.size().x, rect.center().y - galley.size().y / 2.0), galley, theme::WEAK());
        if cut {
            whole_on_rest(&response, &subject);
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.insights.commit = if open { None } else { Some(hash.clone()) };
        }
        if open {
            egui::Frame::new().inner_margin(egui::Margin { left: 34, right: 14, top: 6, bottom: 8 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(body) = commit["body"].as_str().filter(|b| !b.is_empty()) {
                    ui.add(egui::Label::new(RichText::new(body).size(12.5).color(theme::TEXT())).wrap());
                    ui.add_space(6.0);
                }
                match self.insights.get(&self.atelier, ui.ctx(), name, "commit", &hash, 3600).as_deref() {
                    None => {
                        ui.spinner();
                    }
                    Some(Err(problem)) => {
                        ui.label(RichText::new(problem).color(BAD));
                    }
                    Some(Ok(files)) => {
                        for file in files.as_array().into_iter().flatten().take(80) {
                            ui.horizontal(|ui| {
                                let numbers = match (file["added"].as_u64(), file["removed"].as_u64()) {
                                    (Some(a), Some(r)) => format!("+{a} −{r}"),
                                    _ => "binaire".to_owned(),
                                };
                                ui.add_sized([86.0, 16.0], egui::Label::new(RichText::new(numbers).monospace().size(11.5).color(theme::WEAK())));
                                ui.label(RichText::new(file["path"].as_str().unwrap_or("")).monospace().size(11.5).color(theme::TEXT()));
                            });
                        }
                    }
                }
                if tiny(ui, "Copier l'identifiant").on_hover_text(&hash).clicked() {
                    ui.ctx().copy_text(hash.clone());
                }
            });
        }
        ui.add_space(4.0);
    }

    // --- Docs --------------------------------------------------------------------

    fn docs_tab(&mut self, ui: &mut egui::Ui, name: &str) {
        let Some(answer) = self.insights.get(&self.atelier, ui.ctx(), name, "docs", "", 30) else { return waiting(ui) };
        let none = Vec::new();
        let notes = answer.as_ref().as_ref().ok().and_then(|v| v.as_array()).unwrap_or(&none);
        if notes.is_empty() {
            ui.label(RichText::new("Aucune note : les fichiers .md à la racine du projet et dans docs/ apparaîtront ici.").color(theme::WEAK()));
            return;
        }
        if self.insights.doc.as_ref().is_none_or(|d| !notes.iter().any(|n| n["path"] == d.as_str())) {
            let first = notes.iter().find(|n| n["path"] == "README.md").or(notes.first());
            self.insights.doc = first.and_then(|n| n["path"].as_str().map(str::to_owned));
        }
        let height = (ui.clip_rect().bottom() - ui.cursor().top() - 12.0).max(420.0);
        let area = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
        ui.allocate_rect(area, Sense::hover());
        let list = egui::Rect::from_min_size(area.min, vec2(260.0, height));
        let page = egui::Rect::from_min_max(egui::pos2(list.right() + 14.0, area.top()), area.max);
        {
            let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
            ui.add(theme::field(egui::TextEdit::singleline(&mut self.insights.search).hint_text("Chercher une note").desired_width(f32::INFINITY)));
            ui.add_space(6.0);
            let search = self.insights.search.trim().to_lowercase();
            egui::ScrollArea::vertical().id_salt("notes").auto_shrink([false, false]).show(ui, |ui| {
                let mut group = None;
                for note in notes.iter().filter(|n| search.is_empty() || n["title"].as_str().unwrap_or("").to_lowercase().contains(&search)
                    || n["path"].as_str().unwrap_or("").to_lowercase().contains(&search)) {
                    let here = note["group"].as_str().unwrap_or("");
                    if group != Some(here) {
                        ui.add_space(6.0);
                        ui.label(RichText::new(if here.is_empty() { "Racine du projet" } else { here }).small().color(theme::WEAK()));
                        group = Some(here);
                    }
                    let place = note["path"].as_str().unwrap_or("");
                    let chosen = self.insights.doc.as_deref() == Some(place);
                    let title = note["title"].as_str().unwrap_or("");
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, chosen, format!("Note : {title}")));
                    if chosen {
                        ui.painter().rect_filled(rect, 6.0, theme::ACCENT().gamma_multiply(0.2));
                    } else if response.hovered() {
                        ui.painter().rect_filled(rect, 6.0, theme::IDLE());
                    }
                    let (shown, cut) = elide(ui, title, &egui::FontId::proportional(13.0), rect.width() - 16.0);
                    ui.painter().text(egui::pos2(rect.left() + 8.0, rect.center().y), egui::Align2::LEFT_CENTER, shown, egui::FontId::proportional(13.0),
                                      if chosen { theme::STRONG() } else { theme::TEXT() });
                    if cut {
                        whole_on_rest(&response, title);
                    }
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.insights.doc = Some(place.to_owned());
                    }
                }
            });
        }
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(page).layout(Layout::top_down(Align::Min)));
        let Some(place) = self.insights.doc.clone() else { return };
        egui::Frame::new().fill(theme::CARD()).stroke(egui::Stroke::new(1.0, theme::EDGE())).corner_radius(10).inner_margin(18).glazed(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(page.height() - 38.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(&place).small().color(theme::WEAK()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if tiny(ui, "Ouvrir").on_hover_text("Dans ton éditeur de texte").clicked() {
                        let path = self.state["project_list"].as_array().and_then(|l| l.iter().find(|p| p["name"] == name))
                            .and_then(|p| p["path"].as_str()).map(|p| format!("{p}/{place}")).unwrap_or_default();
                        open_folder(&path);
                    }
                });
            });
            egui::ScrollArea::vertical().id_salt(("note", &place)).auto_shrink([false, false]).show(ui, |ui| {
                match self.insights.get(&self.atelier, ui.ctx(), name, "doc", &place, 10).as_deref() {
                    None => {
                        ui.spinner();
                    }
                    Some(Err(problem)) => {
                        ui.label(RichText::new(problem).color(BAD));
                    }
                    Some(Ok(text)) => markdown(ui, text.as_str().unwrap_or("")),
                }
            });
        });
    }

    // --- Métriques ------------------------------------------------------------------

    fn metrics_tab(&mut self, ui: &mut egui::Ui, name: &str) {
        let Some(answer) = self.insights.get(&self.atelier, ui.ctx(), name, "metrics", "", 60) else { return waiting(ui) };
        let Ok(numbers) = answer.as_ref() else { return };
        let number = |key: &str| numbers[key].as_u64().unwrap_or(0);
        let width = ui.available_width();
        let columns = ((width + 10.0) / 200.0).floor().clamp(2.0, 4.0);
        let card = (width - 10.0 * (columns - 1.0)) / columns;
        let commits = number("commits");
        let share = if commits > 0 { (number("with_claude") as f64 / commits as f64 * 100.0).round() as u64 } else { 0 };
        let since = numbers["first"].as_f64().map(|t| {
            let (year, month, day, ..) = local_date(t, 0.0);
            format!("depuis le {day} {} {year}", MONTHS[month as usize - 1])
        }).unwrap_or_default();
        let cards = [
            (thousands(number("lines")), "Lignes de code", format!("dans {} fichiers", thousands(number("scripts")))),
            (thousands(number("tests")), "Fichiers de tests", String::new()),
            (thousands(commits), "Commits", since),
            (thousands(number("week")), "Commits cette semaine", String::new()),
            (format!("{share} %"), "Écrits avec Claude", format!("{} commits", thousands(number("with_claude")))),
            (thousands(number("docs")), "Notes (.md)", String::new()),
        ];
        for row in cards.chunks(columns as usize) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (big, label, under) in row {
                    number_card(ui, card, big, label, under);
                }
            });
            ui.add_space(10.0);
        }
        // The languages, as one bar of their lines.
        let languages: Vec<Value> = numbers["languages"].as_array().cloned().unwrap_or_default();
        let total: u64 = languages.iter().map(|l| l["lines"].as_u64().unwrap_or(0)).sum();
        if total > 0 {
            ui.add_space(6.0);
            section(ui, "Langages", "");
            let (bar, _) = ui.allocate_exact_size(vec2(width, 12.0), Sense::hover());
            let mut sorted = languages.clone();
            sorted.sort_by_key(|l| std::cmp::Reverse(l["lines"].as_u64().unwrap_or(0)));
            let mut left = bar.left();
            for (at, language) in sorted.iter().enumerate() {
                let part = language["lines"].as_u64().unwrap_or(0) as f32 / total as f32 * bar.width();
                let piece = egui::Rect::from_min_size(egui::pos2(left, bar.top()), vec2(part, bar.height()));
                ui.painter().rect_filled(piece, 0.0, place_colour(at));
                left += part;
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (at, language) in sorted.iter().enumerate() {
                    let (dot, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, place_colour(at));
                    let lines = language["lines"].as_u64().unwrap_or(0);
                    ui.label(RichText::new(format!(".{} · {} lignes · {} %", language["ext"].as_str().unwrap_or(""), thousands(lines), lines * 100 / total)).size(12.0).color(theme::TEXT()));
                    ui.add_space(8.0);
                }
            });
        }
        ui.add_space(14.0);
        section(ui, "Les plus gros fichiers", "Souvent les premiers à découper quand ils grossissent encore.");
        for file in numbers["biggest"].as_array().into_iter().flatten() {
            ui.horizontal(|ui| {
                ui.add_sized([90.0, 18.0], egui::Label::new(RichText::new(format!("{} lignes", thousands(file["lines"].as_u64().unwrap_or(0)))).size(12.0).color(theme::WEAK())));
                ui.label(RichText::new(file["path"].as_str().unwrap_or("")).monospace().size(12.0).color(theme::TEXT()));
            });
        }
        ui.add_space(14.0);
        section(ui, "Art du jeu", "");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            for art in numbers["art"].as_array().into_iter().flatten() {
                fact(ui, &format!("{} · {}", art["label"].as_str().unwrap_or(""), art["count"]));
            }
        });
    }

    // --- Carte du code ------------------------------------------------------------------

    fn map_tab(&mut self, ui: &mut egui::Ui, name: &str) {
        let Some(answer) = self.insights.get(&self.atelier, ui.ctx(), name, "map", "", 60) else { return waiting(ui) };
        let map = match answer.as_ref() {
            Ok(map) => map,
            Err(_) => {
                ui.label(RichText::new("Pas de carte : ce projet n'a pas de default.project.json (Rojo).").color(theme::WEAK()));
                return;
            }
        };
        if self.insights.map.project != name {
            self.insights.map = MapView { project: name.to_owned(), zoom: 1.0, ..Default::default() };
            // A probe can show the map turned, and zoomed: ATELIER_PROBE_TURN="turn,tilt[,zoom]".
            if self.probe.is_some() && let Ok(angles) = std::env::var("ATELIER_PROBE_TURN") {
                let angles: Vec<f32> = angles.split(',').filter_map(|a| a.trim().parse().ok()).collect();
                if let [turn, tilt, ..] = angles[..] {
                    (self.insights.map.turn, self.insights.map.tilt) = (turn, tilt);
                }
                if let Some(zoom) = angles.get(2) {
                    self.insights.map.zoom = *zoom;
                }
            }
            if self.probe.is_some() && let Ok(wanted) = std::env::var("ATELIER_PROBE_MAP_SEARCH") {
                self.insights.map.search = wanted;
            }
        }
        let none = Vec::new();
        let nodes = map["nodes"].as_array().unwrap_or(&none);
        let edges: Vec<(usize, usize)> = map["edges"].as_array().into_iter().flatten()
            .filter_map(|e| Some((e[0].as_u64()? as usize, e[1].as_u64()? as usize))).filter(|(a, b)| *a < nodes.len() && *b < nodes.len()).collect();
        let mut services: Vec<String> = nodes.iter().map(|n| n["service"].as_str().unwrap_or("").to_owned()).collect();
        services.sort();
        services.dedup();
        let colour_of = |node: &Value| place_colour(services.iter().position(|s| s == node["service"].as_str().unwrap_or("")).unwrap_or(0));
        let mut used_by = vec![0usize; nodes.len()];
        for (_, to) in &edges {
            used_by[*to] += 1;
        }
        // The most used scripts keep their name on the map: the landmarks.
        let mut ranked: Vec<usize> = (0..nodes.len()).filter(|at| used_by[*at] >= 5).collect();
        ranked.sort_by_key(|at| std::cmp::Reverse(used_by[*at]));
        let landmarks: HashSet<usize> = ranked.into_iter().take(10).collect();
        // The row over the map: what each colour is, and a search.
        ui.horizontal(|ui| {
            for (at, service) in services.iter().enumerate() {
                let count = nodes.iter().filter(|n| n["service"] == service.as_str()).count();
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.5, place_colour(at));
                ui.label(RichText::new(format!("{service} · {count}")).size(12.0).color(theme::TEXT()));
                ui.add_space(8.0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tiny(ui, "Recentrer").clicked() {
                    let view = &mut self.insights.map;
                    (view.offset, view.zoom, view.turn, view.tilt) = (egui::Vec2::ZERO, 1.0, 0.0, 0.0);
                }
                if !self.insights.map.moved.is_empty() && tiny(ui, "Remettre les points").clicked() {
                    self.insights.map.moved.clear();
                }
                let field = ui.add(theme::field(egui::TextEdit::singleline(&mut self.insights.map.search).hint_text("Chercher un script").desired_width(180.0)));
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let wanted = self.insights.map.search.trim().to_lowercase();
                    self.insights.map.chosen = nodes.iter().position(|n| n["name"].as_str().unwrap_or("").to_lowercase().contains(&wanted));
                }
            });
        });
        // Under the colours, the shape of each kind of script there is.
        ui.horizontal(|ui| {
            for (kind, label) in SCRIPT_KINDS {
                let count = nodes.iter().filter(|n| kind_of(n) == kind).count();
                if count == 0 {
                    continue;
                }
                let (place, response) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                script_symbol(ui.painter(), place.center(), 15.0, kind, theme::TEXT());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, format!("Symbole : {label}")));
                ui.label(RichText::new(format!("{label} · {count}")).size(12.0).color(theme::TEXT()));
                ui.add_space(10.0);
            }
        });
        ui.add_space(6.0);
        let height = (ui.clip_rect().bottom() - ui.cursor().top() - 12.0).max(460.0);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, format!("Carte du code : {} scripts", nodes.len())));
        let view = &mut self.insights.map;
        view.moved.retain(|at, _| *at < nodes.len());
        let place_of = |view: &MapView, at: usize| view.moved.get(&at).copied().unwrap_or_else(|| {
            let node = &nodes[at];
            ["x", "y", "z"].map(|side| node[side].as_f64().unwrap_or(0.0) as f32)
        });
        let scale = rect.width().min(rect.height()) / 2.0 * 0.82 * view.zoom;
        // Each point on the screen: where, how deep, how much nearer it looks.
        let project = |view: &MapView| -> Vec<(egui::Pos2, f32, f32)> {
            (0..nodes.len()).map(|at| {
                let p = turned(place_of(view, at), view.turn, view.tilt);
                let near = nearness(p[2]);
                (rect.center() + view.offset + vec2(p[0], p[1]) * scale * near, p[2], near)
            }).collect()
        };
        let radius = |at: usize, near: f32, zoom: f32| (3.0 + (nodes[at]["lines"].as_f64().unwrap_or(0.0) as f32).sqrt() / 4.0).clamp(3.0, 13.0) * zoom.sqrt() * near;
        let zoom = view.zoom;
        let under = |spots: &[(egui::Pos2, f32, f32)], p: egui::Pos2| (0..nodes.len()).filter(|at| spots[*at].0.distance(p) <= radius(*at, spots[*at].2, zoom) + 4.0)
            .min_by(|a, b| spots[*a].0.distance(p).total_cmp(&spots[*b].0.distance(p)));
        let spots = project(view);
        // Pressed on a point, it is carried; with Maj, its whole folder; with Ctrl, all of its colour.
        if response.drag_started_by(egui::PointerButton::Primary) {
            let (origin, modifiers) = ui.input(|i| (i.pointer.press_origin(), i.modifiers));
            view.held = match origin.and_then(|p| under(&spots, p)) {
                Some(at) if modifiers.shift => (0..nodes.len()).filter(|o| nodes[*o]["group"] == nodes[at]["group"]).collect(),
                Some(at) if modifiers.command => (0..nodes.len()).filter(|o| nodes[*o]["service"] == nodes[at]["service"]).collect(),
                Some(at) => vec![at],
                None => Vec::new(),
            };
        }
        let delta = response.drag_delta();
        if response.dragged_by(egui::PointerButton::Primary) && delta != egui::Vec2::ZERO {
            if view.held.is_empty() {
                view.turn += delta.x * 0.008;
                view.tilt = (view.tilt + delta.y * 0.008).clamp(-1.4, 1.4);
            } else {
                for at in view.held.clone() {
                    let near = spots[at].2;
                    let step = unturned([delta.x / (scale * near), delta.y / (scale * near), 0.0], view.turn, view.tilt);
                    let was = place_of(view, at);
                    view.moved.insert(at, [was[0] + step[0], was[1] + step[1], was[2] + step[2]]);
                }
            }
        }
        if response.dragged_by(egui::PointerButton::Secondary) || response.dragged_by(egui::PointerButton::Middle) {
            view.offset += delta;
        }
        if response.drag_stopped() {
            view.held.clear();
        }
        if response.double_clicked() {
            (view.offset, view.zoom, view.turn, view.tilt) = (egui::Vec2::ZERO, 1.0, 0.0, 0.0);
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                // Zoomed around the pointer; the page does not scroll meanwhile.
                let before = view.zoom;
                view.zoom = (view.zoom * (scroll * 0.003).exp()).clamp(0.4, 8.0);
                if let Some(pointer) = response.hover_pos() {
                    let from_middle = pointer - rect.center() - view.offset;
                    view.offset -= from_middle * (view.zoom / before - 1.0);
                }
                ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }
        let scale = rect.width().min(rect.height()) / 2.0 * 0.82 * view.zoom;
        let spots: Vec<(egui::Pos2, f32, f32)> = (0..nodes.len()).map(|at| {
            let p = turned(place_of(view, at), view.turn, view.tilt);
            let near = nearness(p[2]);
            (rect.center() + view.offset + vec2(p[0], p[1]) * scale * near, p[2], near)
        }).collect();
        let zoom = view.zoom;
        let radius = |at: usize| radius(at, spots[at].2, zoom);
        let pointer = response.hover_pos();
        let hovered = if view.held.is_empty() { pointer.and_then(|p| under(&spots, p)) } else { view.held.first().copied() };
        if response.clicked() {
            view.chosen = hovered;
        }
        let focus = hovered.or(view.chosen);
        let near: HashSet<usize> = focus.map(|f| edges.iter().filter(|(a, b)| *a == f || *b == f).flat_map(|(a, b)| [*a, *b]).collect()).unwrap_or_default();
        let wanted = view.search.trim().to_lowercase();
        // Far points fade into the dark, as in fog.
        let fog = |depth: f32| (0.35 + 0.65 * ((depth + 1.6) / 3.2)).clamp(0.3, 1.0);
        let painter = ui.painter_at(rect);
        painter.rect(rect, 10.0, theme::DEEP(), egui::Stroke::new(1.0, theme::EDGE()), egui::StrokeKind::Inside);
        for (a, b) in &edges {
            let lit = focus.is_some_and(|f| f == *a || f == *b);
            let depth = fog((spots[*a].1 + spots[*b].1) / 2.0);
            let colour = if lit { colour_of(&nodes[*a]).gamma_multiply(0.85) } else if focus.is_some() { theme::EDGE().gamma_multiply(0.35 * depth) } else { theme::WEAK().gamma_multiply(0.22 * depth) };
            let (from, to) = (spots[*a].0, spots[*b].0);
            painter.line_segment([from, to], egui::Stroke::new(if lit { 1.6 } else { 0.8 }, colour));
            if lit && from.distance(to) > radius(*b) + 8.0 {
                // An arrow head at the script that is used.
                let way = (to - from).normalized();
                let tip = to - way * (radius(*b) + 1.0);
                let side = vec2(-way.y, way.x) * 3.5;
                painter.add(egui::Shape::convex_polygon(vec![tip, tip - way * 7.0 + side, tip - way * 7.0 - side], colour, egui::Stroke::NONE));
            }
        }
        let halo = halo_texture(ui.ctx());
        // The farthest first, so the nearest cover them.
        let mut order: Vec<usize> = (0..nodes.len()).collect();
        order.sort_by(|a, b| spots[*a].1.total_cmp(&spots[*b].1));
        let mut names = Vec::new();
        for &at in &order {
            let node = &nodes[at];
            let place = spots[at].0;
            if !rect.expand(30.0).contains(place) {
                continue;
            }
            let found = !wanted.is_empty() && node["name"].as_str().unwrap_or("").to_lowercase().contains(&wanted);
            // A script found by the search is never dimmed, even beside the one looked at.
            let dim = focus.is_some() && focus != Some(at) && !near.contains(&at) && !found;
            let shine = search_shine(!wanted.is_empty(), found);
            let light = if dim { 0.25 } else { fog(spots[at].1) } * shine;
            let colour = colour_of(node).gamma_multiply(light);
            let size = radius(at);
            // A soft glow round each point, brighter round the one looked at.
            let glow = if Some(at) == focus || view.held.contains(&at) { 1.6 } else { 1.0 } * shine;
            painter.image(halo, egui::Rect::from_center_size(place, vec2(size * 6.0, size * 6.0)),
                          egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), neon(colour, 0.36 * glow));
            script_point(&painter, place, size, kind_of(node), colour);
            if size >= 9.0 {
                // Big enough, it shows its symbol, dark on its light.
                script_symbol(&painter, place, size * 1.15, kind_of(node), theme::DEEP().gamma_multiply(0.9));
            } else if !dim {
                // Its heart, near white: the neon tube itself.
                painter.circle_filled(place, size * 0.4, neon(Color32::WHITE, 0.4 * light));
            }
            let named = Some(at) == focus || near.contains(&at) || found || view.zoom >= 2.2 || (landmarks.contains(&at) && focus.is_none());
            if named && !(dim && focus.is_some()) {
                names.push((at, place, size));
            }
        }
        // The names over all the points, so none hides behind one nearer.
        for (at, place, size) in names {
            let font = if Some(at) == focus { theme::bold(13.0) } else { egui::FontId::proportional(11.5) };
            let galley = painter.layout_no_wrap(nodes[at]["name"].as_str().unwrap_or("").to_owned(), font, theme::TEXT());
            let at_text = place + vec2(size + 4.0, -galley.size().y / 2.0);
            painter.rect_filled(egui::Rect::from_min_size(at_text - vec2(3.0, 1.0), galley.size() + vec2(6.0, 2.0)), 4.0, theme::DEEP().gamma_multiply(0.85));
            painter.galley(at_text, galley, theme::TEXT());
        }
        if view.held.len() > 1 {
            // What is carried, when it is more than one point.
            let first = &nodes[view.held[0]];
            let what = if ui.input(|i| i.modifiers.command) { first["service"].as_str().unwrap_or("") } else { first["group"].as_str().unwrap_or("") };
            painter.text(rect.left_top() + vec2(12.0, 12.0), egui::Align2::LEFT_TOP, format!("{what} · {} scripts", view.held.len()),
                         theme::bold(12.5), theme::TEXT());
        }
        painter.text(rect.left_bottom() + vec2(12.0, -10.0), egui::Align2::LEFT_BOTTOM,
                     "Glisse pour tourner · clic droit glissé pour te déplacer · molette pour zoomer · glisse un point pour le bouger, avec Maj tout son dossier, avec Ctrl toute sa couleur",
                     egui::FontId::proportional(11.0), theme::WEAK());
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(if view.held.is_empty() { egui::CursorIcon::Grab } else { egui::CursorIcon::Grabbing });
        }
        // The chosen script's card, over the map's corner.
        let Some(chosen) = view.chosen.filter(|c| *c < nodes.len()) else { return };
        let node = nodes[chosen].clone();
        let uses: Vec<usize> = edges.iter().filter(|(a, _)| *a == chosen).map(|(_, b)| *b).collect();
        let users: Vec<usize> = edges.iter().filter(|(_, b)| *b == chosen).map(|(a, _)| *a).collect();
        let card = egui::Rect::from_min_size(rect.right_top() + vec2(-290.0, 10.0), vec2(280.0, (rect.height() - 20.0).min(460.0)));
        let mut next = None;
        let path = self.state["project_list"].as_array().and_then(|l| l.iter().find(|p| p["name"] == name)).and_then(|p| p["path"].as_str()).unwrap_or("").to_owned();
        ui.scope_builder(egui::UiBuilder::new().max_rect(card).layout(Layout::top_down(Align::Min)), |ui| {
            egui::Frame::new().fill(theme::CARD()).stroke(egui::Stroke::new(1.0, theme::EDGE())).corner_radius(10).inner_margin(12)
                .shadow(egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(if theme::is_light() { 30 } else { 90 }) })
                .glazed(ui, |ui| {
                    ui.set_width(card.width() - 24.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(node["name"].as_str().unwrap_or("")).font(theme::bold(16.0)).color(theme::TEXT()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if tiny(ui, "✕").on_hover_text("Fermer").clicked() {
                                next = Some(None);
                            }
                        });
                    });
                    let kind = match kind_of(&node) { "server" => "Script serveur", "client" => "Script client", "test" => "Test", _ => "Module" };
                    ui.horizontal(|ui| {
                        let (place, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
                        script_symbol(ui.painter(), place.center(), 14.0, kind_of(&node), theme::WEAK());
                        ui.label(RichText::new(format!("{kind} · {} lignes", node["lines"])).size(12.0).color(theme::WEAK()));
                    });
                    ui.label(RichText::new(node["group"].as_str().unwrap_or("")).size(11.5).color(theme::WEAK()));
                    ui.label(RichText::new(node["path"].as_str().unwrap_or("")).monospace().size(11.0).color(theme::WEAK()));
                    ui.horizontal(|ui| {
                        if tiny(ui, "Ouvrir le fichier").clicked() {
                            open_folder(&format!("{path}/{}", node["path"].as_str().unwrap_or("")));
                        }
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().id_salt("map card").auto_shrink([false, true]).show(ui, |ui| {
                        for (title, list) in [("Utilise", &uses), ("Utilisé par", &users)] {
                            ui.label(RichText::new(format!("{title} · {}", list.len())).font(theme::bold(12.5)).color(theme::TEXT()));
                            if list.is_empty() {
                                ui.label(RichText::new("rien").small().color(theme::WEAK()));
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                for other in list.iter() {
                                    if tiny(ui, nodes[*other]["name"].as_str().unwrap_or("")).clicked() {
                                        next = Some(Some(*other));
                                    }
                                }
                            });
                            ui.add_space(6.0);
                        }
                    });
                });
        });
        if let Some(next) = next {
            self.insights.map.chosen = next;
        }
    }

    // --- Art -------------------------------------------------------------------------------

    fn art_tab(&mut self, ui: &mut egui::Ui, name: &str, kind: &'static str) {
        let label = ART_KINDS.iter().find(|(k, _)| *k == kind).map(|(_, l)| *l).unwrap_or("");
        let what = match kind {
            "miniatures" => "Icônes et vignettes du jeu : ce que Claude dessine ou rend dans Blender, une image par pièce.",
            "animations" => "Les animations faites dans Blender, chacune dans son dossier avec un aperçu.",
            _ => "Les maquettes d'interfaces du jeu : menus, HUD, boutiques, en images.",
        };
        ui.label(RichText::new(format!("{what} Rangé dans art/{kind} du projet.")).size(12.0).color(theme::WEAK()));
        ui.add_space(8.0);
        let Some(answer) = self.insights.get(&self.atelier, ui.ctx(), name, "art", kind, 5) else { return waiting(ui) };
        let none = Vec::new();
        let pieces = answer.as_ref().as_ref().ok().and_then(|v| v.as_array()).unwrap_or(&none);
        if pieces.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(format!("Rien dans {} pour l'instant.", label.to_lowercase())).color(theme::WEAK()));
                ui.label(RichText::new(format!("Demande-en à Claude pour ce projet : il les rangera dans art/{kind}.")).small().color(theme::WEAK()));
            });
            return;
        }
        let chosen = self.insights.art.clone().and_then(|c| pieces.iter().find(|p| p["path"] == c.as_str()).cloned()).unwrap_or_else(|| pieces[0].clone());
        let detail = 280.0;
        let gap = 12.0;
        let width = ui.available_width();
        let grid = (width - detail - gap).max(180.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(grid, 10.0), Layout::top_down(Align::Min), |ui| {
                let size = 150.0;
                let columns = ((grid + gap) / (size + gap)).floor().max(1.0) as usize;
                for row in pieces.chunks(columns) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for piece in row {
                            let lit = piece["path"] == chosen["path"];
                            if self.art_tile(ui, piece, size, lit).clicked() {
                                self.insights.art = piece["path"].as_str().map(str::to_owned);
                            }
                        }
                    });
                    ui.add_space(gap);
                }
            });
            ui.add_space(gap);
            ui.allocate_ui_with_layout(vec2(detail, 10.0), Layout::top_down(Align::Min), |ui| self.art_detail(ui, &chosen, kind));
        });
    }

    fn art_tile(&mut self, ui: &mut egui::Ui, piece: &Value, size: f32, lit: bool) -> egui::Response {
        let title = piece["title"].as_str().unwrap_or("").to_owned();
        let (rect, response) = ui.allocate_exact_size(vec2(size, size + 40.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, lit, format!("Pièce : {title}")));
        let rise = ui.ctx().animate_bool_with_time(response.id.with("rise"), response.hovered(), theme::lasts(0.12));
        let rect = rect.translate(vec2(0.0, -2.0 * rise));
        let edge = if lit { theme::ACCENT() } else { Color32::from(egui::lerp(egui::Rgba::from(theme::EDGE())..=egui::Rgba::from(theme::ACCENT()), rise * 0.7)) };
        glass::slab(ui.painter(), rect, 10.0, theme::CARD(), egui::Stroke::new(if lit { 1.5 } else { 1.0 }, edge));
        let frame = egui::Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(size - 12.0, size - 12.0));
        ui.painter().rect_filled(frame, 7.0, theme::IDLE());
        let picture = piece["preview"].as_str().and_then(|p| self.insights.pictures.get(ui.ctx(), p, piece["updated"].as_f64().unwrap_or(0.0)));
        match picture {
            Some(texture) => {
                let fit = fit_in(texture.size_vec2(), frame.shrink(4.0));
                ui.painter().image(texture.id(), fit, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => if let Some(font) = theme::icon_font(28.0) {
                ui.painter().text(frame.center(), egui::Align2::CENTER_CENTER, icon::GAME, font, theme::WEAK());
            },
        }
        let (shown, cut) = elide(ui, &title, &theme::bold(13.0), size - 16.0);
        ui.painter().text(egui::pos2(rect.left() + 8.0, rect.bottom() - 26.0), egui::Align2::LEFT_CENTER, shown, theme::bold(13.0), theme::TEXT());
        ui.painter().text(egui::pos2(rect.left() + 8.0, rect.bottom() - 11.0), egui::Align2::LEFT_CENTER, day_of(piece["updated"].as_f64().unwrap_or(0.0)),
                          egui::FontId::proportional(11.0), theme::WEAK());
        if cut {
            whole_on_rest(&response, &title);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn art_detail(&mut self, ui: &mut egui::Ui, piece: &Value, kind: &str) {
        egui::Frame::new().fill(theme::CARD()).stroke(egui::Stroke::new(1.0, theme::EDGE())).corner_radius(10).inner_margin(12).glazed(ui, |ui| {
            ui.set_width(ui.available_width());
            let side = ui.available_width();
            let (frame, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
            ui.painter().rect_filled(frame, 8.0, theme::IDLE());
            if let Some(texture) = piece["preview"].as_str().and_then(|p| self.insights.pictures.get(ui.ctx(), p, piece["updated"].as_f64().unwrap_or(0.0))) {
                let fit = fit_in(texture.size_vec2(), frame.shrink(6.0));
                ui.painter().image(texture.id(), fit, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(piece["title"].as_str().unwrap_or("")).font(theme::bold(16.0)).color(theme::TEXT())).wrap());
            ui.label(RichText::new(format!("art/{kind}/{}", piece["name"].as_str().unwrap_or(""))).size(11.5).color(theme::WEAK()));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                for file in piece["files"].as_array().into_iter().flatten().take(12) {
                    fact(ui, file.as_str().unwrap_or(""));
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let path = piece["path"].as_str().unwrap_or("").to_owned();
                if push(ui, "Dossier").clicked() {
                    let folder = if std::path::Path::new(&path).is_dir() { path.clone() } else { std::path::Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() };
                    open_folder(&folder);
                }
                if push(ui, "Copier le chemin").clicked() {
                    ui.ctx().copy_text(path.replace('/', "\\"));
                }
            });
        });
    }
}

/// A picture's place in a frame, whole and centred.
fn fit_in(size: egui::Vec2, frame: egui::Rect) -> egui::Rect {
    let scale = (frame.width() / size.x.max(1.0)).min(frame.height() / size.y.max(1.0));
    egui::Rect::from_center_size(frame.center(), size * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_has_its_own_tabs_after_the_common_ones_and_each_has_a_name() {
        let plain = tabs_for(false);
        let game = tabs_for(true);
        assert_eq!(plain, [Shown::Discussions, Shown::Checks, Shown::Commits, Shown::Docs, Shown::Metrics]);
        assert_eq!(&game[..plain.len()], &plain[..]);
        assert_eq!(&game[plain.len()..], [Shown::Map, Shown::Art("miniatures"), Shown::Art("animations"), Shown::Art("ecrans")]);
        for tab in game {
            assert!(!tab.label().is_empty());
        }
        assert_eq!(Shown::named("map"), Some(Shown::Map));
        assert_eq!(Shown::named("ecrans"), Some(Shown::Art("ecrans")));
        assert_eq!(Shown::named("nothing"), None);
    }

    #[test]
    fn days_are_named_as_on_a_calendar() {
        let now = crate::system::now();
        assert_eq!(day_title(now, 0.0), "Aujourd'hui");
        assert_eq!(day_title(now - 86_400.0, 0.0), "Hier");
        // 2026-11-07 12:00 UTC was a Saturday; another year shows its year.
        assert!(day_title(1_794_052_800.0, 0.0).starts_with("samedi 7 novembre"));
        assert_eq!(day_title(951_825_600.0, 0.0), "mardi 29 février 2000");
        assert_eq!(thousands(1234567), "1\u{202f}234\u{202f}567");
        assert_eq!(thousands(12), "12");
    }

    #[test]
    fn a_big_picture_is_shrunk_by_halves_and_a_small_one_kept_as_it_is() {
        let small = vec![7u8; 4 * 300 * 200];
        assert_eq!(shrunk(300, 200, small.clone()), (300, 200, small));
        let (width, height) = (4096u32, 2050u32);
        let pixels: Vec<u8> = (0..width * height).flat_map(|i| if (i % width) % 2 == 0 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect();
        let (w, h, out) = shrunk(width, height, pixels);
        assert_eq!((w, h), (1024, 512), "halved twice: the longest side is no more than {PICTURE_SIDE}");
        assert_eq!(out.len(), (w * h * 4) as usize);
        // Red and blue side by side become their mean.
        assert_eq!(&out[0..4], &[128, 0, 128, 255]);
        assert!(out.chunks(4).all(|p| p == [128, 0, 128, 255]));
        let (w, h, _) = shrunk(1025, 1, vec![0; 1025 * 4]);
        assert_eq!((w, h), (1025, 1), "a line one pixel high cannot be halved");
    }

    #[test]
    fn a_glow_fades_from_its_middle_to_nothing_at_its_edge() {
        assert_eq!(halo_at(0.0), 1.0);
        assert_eq!(halo_at(1.0), 0.0, "no edge to see");
        let mut before = 1.0;
        for step in 1..=20 {
            let now = halo_at(step as f32 / 20.0);
            assert!(now < before, "always fading: {now} after {before}");
            before = now;
        }
    }

    #[test]
    fn a_search_lights_what_it_finds_a_tenth_more_and_the_rest_a_tenth_less() {
        assert_eq!(search_shine(false, false), 1.0);
        assert_eq!(search_shine(false, true), 1.0, "no search, no difference");
        assert_eq!(search_shine(true, true), 1.1);
        assert_eq!(search_shine(true, false), 0.9);
    }

    #[test]
    fn the_map_turns_and_turns_back_and_near_points_look_bigger() {
        let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-5);
        let p = [0.3, -0.7, 0.5];
        assert!(close(turned(p, 0.0, 0.0), p), "unturned, the map is as laid out");
        for (turn, tilt) in [(0.4, 0.0), (0.0, -1.2), (2.5, 0.9), (-6.0, 1.4)] {
            assert!(close(unturned(turned(p, turn, tilt), turn, tilt), p), "{turn} {tilt}");
            let length = |q: [f32; 3]| (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt();
            assert!((length(turned(p, turn, tilt)) - length(p)).abs() < 1e-5, "turning keeps sizes");
        }
        // A quarter turn brings the right side to the front.
        assert!(close(turned([1.0, 0.0, 0.0], std::f32::consts::FRAC_PI_2, 0.0), [0.0, 0.0, -1.0]));
        assert!(close(turned([0.0, 0.0, 1.0], std::f32::consts::FRAC_PI_2, 0.0), [1.0, 0.0, 0.0]));
        // Tilted forward, the top comes towards the viewer.
        assert!(turned([0.0, -1.0, 0.0], 0.0, -0.5)[2] > 0.4);
        assert_eq!(nearness(0.0), 1.0);
        assert!(nearness(1.0) > 1.0 && nearness(-1.0) < 1.0);
        assert!(nearness(50.0).is_finite() && nearness(50.0) <= EYE / 0.8, "a point pulled very near stays drawable");
    }

    #[test]
    fn a_picture_fits_whole_in_its_frame() {
        let frame = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(100.0, 100.0));
        let wide = fit_in(vec2(200.0, 100.0), frame);
        assert_eq!((wide.width(), wide.height()), (100.0, 50.0));
        assert_eq!(wide.center(), frame.center());
    }
}
