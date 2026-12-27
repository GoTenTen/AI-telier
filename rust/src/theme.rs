//! How the window looks: its colours, its fonts, its icons.
//!
//! The fonts are Windows' own (Segoe UI, Cascadia Mono, Segoe Fluent Icons), read
//! from its fonts folder: nothing to ship. On a PC without one of them, egui's own
//! font takes its place and the icons are left out.

use crate::glass;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle, vec2};

static LIGHT: AtomicBool = AtomicBool::new(false);

/// Whether the light theme is on.
pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

/// How the window is dressed: as always, with glass under its controls, or with
/// nothing that is only there to be pretty.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Finish {
    Usual,
    Glass,
    Plain,
}

/// Their names in the settings, and for the player.
pub const FINISHES: [(&str, &str, Finish); 3] = [("usual", "Classique", Finish::Usual), ("glass", "Verre", Finish::Glass), ("performance", "Performance", Finish::Plain)];

thread_local! {
    /// Of the window drawn by this thread: more than colours depends on it.
    static FINISH: std::cell::Cell<Finish> = const { std::cell::Cell::new(Finish::Usual) };
}

/// The finish a setting names; an unknown one is the usual one.
pub fn finish_named(id: &str) -> Finish {
    FINISHES.iter().find(|f| f.0 == id).map_or(Finish::Usual, |f| f.2)
}

pub fn finish() -> Finish {
    FINISH.get()
}

pub fn is_plain() -> bool {
    finish() == Finish::Plain
}

pub fn is_glass() -> bool {
    finish() == Finish::Glass
}

/// How round a card is, from its usual radius.
pub fn round(usual: f32) -> f32 {
    match finish() {
        Finish::Usual => usual,
        Finish::Glass => usual * 1.6,
        Finish::Plain => usual.min(8.0),
    }
}

/// How long something takes to move, in seconds: no time at all without effects.
pub fn lasts(seconds: f32) -> f32 {
    if is_plain() { 0.0 } else { seconds }
}

/// From 0 to 1 and back, like something held by a spring that does not bounce: turned round on
/// the way, it goes back from where it is, slowing down first. There in about `seconds`.
pub fn spring(ctx: &egui::Context, id: egui::Id, on: bool, seconds: f32) -> f32 {
    let goal = if on { 1.0 } else { 0.0 };
    let (at, speed) = ctx.data(|d| d.get_temp::<(f32, f32)>(id)).unwrap_or((goal, 0.0));
    let (at, speed) = if seconds <= 0.0 { (goal, 0.0) } else { sprung(at, speed, goal, 7.0 / seconds, ctx.input(|i| i.stable_dt).min(0.05)) };
    if at != goal {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, (at, speed)));
    at.clamp(0.0, 1.0)
}

/// Where a spring is `step` seconds later, and how fast it goes.
fn sprung(at: f32, speed: f32, goal: f32, stiff: f32, step: f32) -> (f32, f32) {
    let (off, fade) = (at - goal, (-stiff * step).exp());
    let push = speed + stiff * off;
    let (off, speed) = ((off + push * step) * fade, (speed - stiff * push * step) * fade);
    if off.abs() < 0.002 && speed.abs() < 0.05 { (goal, 0.0) } else { (goal + off, speed) }
}

/// A field on one line: its words away from the round ends, and in the middle of its height
/// (Segoe's letters are raised, see `raise`).
pub fn field(edit: egui::TextEdit<'_>) -> egui::TextEdit<'_> {
    edit.margin(Margin { left: 10, right: 10, top: 4, bottom: 2 })
}

/// A field on several lines.
pub fn text_area(edit: egui::TextEdit<'_>) -> egui::TextEdit<'_> {
    edit.margin(Margin { left: 11, right: 11, top: 9, bottom: 8 })
}

/// How round a button is: as it always was, or a pill in the other finishes.
pub fn pill(rect: egui::Rect, usual: f32) -> f32 {
    if finish() == Finish::Usual { usual } else { rect.height() / 2.0 }
}

/// A shadow, or none without effects.
pub fn shadow(shadow: egui::Shadow) -> egui::Shadow {
    if is_plain() { egui::Shadow::NONE } else { shadow }
}

/// `amount` of the way from a colour to another, as the eye sees them (sRGB):
/// a little of a bright one stays a little.
pub fn mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    let blend = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
    Color32::from_rgb(blend(from.r(), to.r()), blend(from.g(), to.g()), blend(from.b(), to.b()))
}

/// One colour, in the dark theme and in the light one. The light one is soft:
/// warm greys, never a white that dazzles.
macro_rules! colour {
    ($(#[$doc:meta])* $name:ident, $dark:expr, $light:expr) => {
        colour!($(#[$doc])* $name, $dark, $light, 0.0);
    };
    // With a share of the main colour in it.
    ($(#[$doc:meta])* $name:ident, $dark:expr, $light:expr, $share:expr) => {
        $(#[$doc])*
        #[allow(non_snake_case)]
        pub fn $name() -> Color32 {
            let (r, g, b) = if is_light() { $light } else { $dark };
            let own = Color32::from_rgb(r, g, b);
            if $share > 0.0 { mix(own, ACCENT(), $share) } else { own }
        }
    };
}

colour!(/// Backgrounds, from the deepest to the nearest.
        DEEP, (15, 14, 13), (200, 197, 192));
colour!(PANEL, (22, 20, 19), (214, 211, 206));
colour!(SIDE, (14, 13, 12), (206, 203, 197));
colour!(CARD, (29, 27, 25), (223, 220, 214));
colour!(EDGE, (46, 42, 39), (188, 184, 177), 0.12);
colour!(/// What can be clicked, at rest, under the pointer, held.
        IDLE, (38, 35, 32), (202, 198, 191), 0.07);
colour!(HOVER, (50, 46, 42), (192, 188, 180), 0.11);
colour!(HELD, (62, 56, 51), (180, 175, 167), 0.15);
type Rgb = (u8, u8, u8);

/// A main colour and its family, in the dark theme and in the light one:
/// the colour, under the pointer, its neighbour where gradients end, a third
/// light for the background's glows, and the words on a neon box.
pub struct Accent {
    pub id: &'static str,
    pub label: &'static str,
    dark: [Rgb; 5],
    light: [Rgb; 5],
}

/// The main colours the player can choose in the settings; the first is the usual one.
pub const ACCENTS: [Accent; 8] = [
    Accent { id: "orange", label: "Orange", dark: [(255, 138, 61), (255, 158, 92), (240, 92, 104), (236, 184, 72), (255, 238, 226)],
             light: [(204, 98, 30), (220, 114, 44), (196, 70, 84), (196, 146, 44), (150, 66, 16)] },
    Accent { id: "bleu", label: "Bleu", dark: [(108, 140, 255), (128, 158, 255), (160, 116, 255), (64, 196, 196), (232, 236, 255)],
             light: [(84, 112, 214), (100, 128, 226), (132, 98, 222), (70, 170, 178), (64, 84, 186)] },
    Accent { id: "violet", label: "Violet", dark: [(168, 120, 255), (186, 146, 255), (236, 96, 190), (96, 140, 255), (244, 236, 255)],
             light: [(128, 84, 220), (144, 104, 232), (196, 70, 150), (70, 106, 214), (96, 52, 180)] },
    Accent { id: "rose", label: "Rose", dark: [(255, 98, 150), (255, 128, 172), (255, 150, 90), (190, 110, 255), (255, 232, 240)],
             light: [(208, 62, 112), (222, 82, 130), (204, 104, 50), (140, 80, 210), (150, 30, 74)] },
    Accent { id: "rouge", label: "Rouge", dark: [(240, 72, 72), (248, 104, 104), (255, 140, 60), (220, 70, 140), (255, 232, 232)],
             light: [(196, 48, 48), (210, 66, 66), (204, 98, 30), (176, 50, 110), (140, 28, 28)] },
    Accent { id: "or", label: "Or", dark: [(232, 186, 64), (240, 202, 100), (240, 128, 60), (200, 214, 110), (255, 246, 220)],
             light: [(170, 124, 20), (184, 138, 32), (196, 92, 30), (130, 140, 40), (120, 84, 10)] },
    Accent { id: "vert", label: "Vert", dark: [(72, 200, 130), (100, 216, 152), (60, 190, 200), (190, 214, 90), (226, 255, 238)],
             light: [(40, 150, 90), (52, 166, 104), (36, 140, 152), (130, 150, 40), (24, 100, 58)] },
    Accent { id: "cyan", label: "Cyan", dark: [(56, 200, 230), (96, 216, 240), (90, 130, 255), (90, 220, 170), (226, 250, 255)],
             light: [(24, 146, 176), (40, 160, 190), (64, 96, 214), (40, 160, 120), (16, 96, 120)] },
];

static ACCENT_AT: AtomicUsize = AtomicUsize::new(0);

/// The main colour in use: its id in ACCENTS.
pub fn accent_id() -> &'static str {
    ACCENTS[ACCENT_AT.load(Ordering::Relaxed)].id
}

fn family(at: usize) -> Color32 {
    let accent = &ACCENTS[ACCENT_AT.load(Ordering::Relaxed)];
    let (r, g, b) = if is_light() { accent.light[at] } else { accent.dark[at] };
    Color32::from_rgb(r, g, b)
}

/// A main colour and its neighbour, shown in the settings to choose from.
pub fn swatch(id: &str) -> (Color32, Color32) {
    let accent = ACCENTS.iter().find(|a| a.id == id).unwrap_or(&ACCENTS[0]);
    let pick = |rgb: Rgb| Color32::from_rgb(rgb.0, rgb.1, rgb.2);
    if is_light() { (pick(accent.light[0]), pick(accent.light[2])) } else { (pick(accent.dark[0]), pick(accent.dark[2])) }
}

/// The one colour that says "here": the main buttons, the selection, the session in use.
#[allow(non_snake_case)]
pub fn ACCENT() -> Color32 {
    family(0)
}

#[allow(non_snake_case)]
pub fn ACCENT_HOVER() -> Color32 {
    family(1)
}

/// The accent's neighbour, where a gradient ends.
#[allow(non_snake_case)]
pub fn ACCENT2() -> Color32 {
    family(2)
}

/// A third light for the background's glows.
#[allow(non_snake_case)]
pub fn GLOW3() -> Color32 {
    family(3)
}
colour!(TEXT, (234, 229, 223), (52, 47, 42));
colour!(/// Quieter words, still read easily: at least 4.5 times the light of what is behind, or the reverse.
        WEAK, (186, 179, 171), (76, 70, 64));
colour!(/// The text under the pointer or chosen: brighter than TEXT in the dark, darker in the light.
        STRONG, (255, 252, 248), (30, 26, 22));

/// Segoe Fluent Icons, or Segoe MDL2 Assets on Windows 10: the same code points.
pub mod icon {
    pub const FOLDER: char = '\u{E8B7}';
    pub const HOME: char = '\u{E80F}';
    pub const PALETTE: char = '\u{E790}';
    pub const PERSON: char = '\u{E77B}';
    pub const TASK: char = '\u{E9D5}';
    pub const CHAT: char = '\u{E8BD}';
    pub const FLAG: char = '\u{E7C1}';
    pub const ROBOT: char = '\u{E99A}';
    pub const TERMINAL: char = '\u{E756}';
    pub const FOLDER_ADD: char = '\u{E8F4}';
    pub const PERSON_ADD: char = '\u{E8FA}';
    pub const POWER: char = '\u{E7E8}';
    pub const INFO: char = '\u{E946}';
    pub const WARNING: char = '\u{E7BA}';
    pub const PLAY: char = '\u{E768}';
    pub const STOP: char = '\u{E71A}';
    pub const SIGN_IN: char = '\u{E8FA}';
    pub const SIGN_OUT: char = '\u{F3B1}';
    pub const DELETE: char = '\u{E74D}';
    pub const UNDO: char = '\u{E7A7}';
    pub const RENAME: char = '\u{E70F}';
    pub const SYNC: char = '\u{E895}';
    /// A shelf of books: Claude's skills.
    pub const LIBRARY: char = '\u{E8F1}';
    pub const VOLUME: char = '\u{E767}';
    pub const CHEVRON_LEFT: char = '\u{E76B}';
    pub const CHEVRON_DOWN: char = '\u{E70D}';
    pub const CHEVRON_UP: char = '\u{E70E}';
    pub const CHEVRON_RIGHT: char = '\u{E76C}';
    pub const CHECK: char = '\u{E73E}';
    pub const GAME: char = '\u{E7FC}';
    pub const CLOUD: char = '\u{E753}';
    pub const LINK: char = '\u{E71B}';
    pub const CUBE: char = '\u{F158}';
    pub const SETTINGS: char = '\u{E713}';
    pub const COPY: char = '\u{E8C8}';
    pub const SEARCH: char = '\u{E721}';
    pub const SUN: char = '\u{E706}';
    pub const MOON: char = '\u{E708}';
    pub const HISTORY: char = '\u{E81C}';
    pub const DOCUMENT: char = '\u{E8A5}';
    pub const CHART: char = '\u{E9D2}';
    pub const NETWORK: char = '\u{E968}';
    pub const PICTURE: char = '\u{E8B9}';
    pub const VIDEO: char = '\u{E714}';
    pub const SCREEN: char = '\u{E7F4}';
    pub const CLOSE: char = '\u{E711}';
    pub const BIGGER: char = '\u{E740}';
    pub const SMALLER: char = '\u{E73F}';
}

static ICONS: AtomicBool = AtomicBool::new(false);
static BOLD: AtomicBool = AtomicBool::new(false);

/// Whether the icon font was found.
pub fn has_icons() -> bool {
    ICONS.load(Ordering::Relaxed)
}

/// An icon at a size, or None without the icon font.
pub fn icon_font(size: f32) -> Option<FontId> {
    has_icons().then(|| FontId::new(size, FontFamily::Name("icons".into())))
}

/// For titles: Segoe UI Semibold when it is there.
pub fn bold(size: f32) -> FontId {
    if BOLD.load(Ordering::Relaxed) { FontId::new(size, FontFamily::Name("bold".into())) } else { FontId::proportional(size) }
}

fn windows_font(name: &str) -> Option<Vec<u8>> {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    std::fs::read(std::path::Path::new(&windows).join("Fonts").join(name)).ok()
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut first = |family: FontFamily, name: &str, data: Vec<u8>| {
        fonts.font_data.insert(name.to_owned(), FontData::from_owned(data).into());
        fonts.families.entry(family).or_default().insert(0, name.to_owned());
    };
    if let Some(data) = windows_font("segoeui.ttf") {
        first(FontFamily::Proportional, "segoe", data);
    }
    if let Some(data) = windows_font("CascadiaMono.ttf").or_else(|| windows_font("consola.ttf")) {
        first(FontFamily::Monospace, "mono", data);
    }
    // Symbols the programs draw (arrows, boxes, ❯), after the letters.
    if let Some(data) = windows_font("seguisym.ttf") {
        fonts.font_data.insert("symbols".to_owned(), FontData::from_owned(data).into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push("symbols".to_owned());
        }
    }
    let proportional = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if let Some(data) = windows_font("seguisb.ttf") {
        fonts.font_data.insert("semibold".to_owned(), FontData::from_owned(data).into());
        let mut family = vec!["semibold".to_owned()];
        family.extend(proportional.iter().cloned());
        fonts.families.insert(FontFamily::Name("bold".into()), family);
        BOLD.store(true, Ordering::Relaxed);
    }
    if let Some(data) = windows_font("SegoeIcons.ttf").or_else(|| windows_font("segmdl2.ttf")) {
        fonts.font_data.insert("icons".to_owned(), FontData::from_owned(data).into());
        let mut family = vec!["icons".to_owned()];
        family.extend(proportional);
        fonts.families.insert(FontFamily::Name("icons".into()), family);
        ICONS.store(true, Ordering::Relaxed);
    }
    raise(&mut fonts, "segoe");
    raise(&mut fonts, "semibold");
    fonts
}

/// Segoe's letters sit low in their line: a little higher, they are in the
/// middle of the buttons.
fn raise(fonts: &mut FontDefinitions, name: &str) {
    if let Some(data) = fonts.font_data.get_mut(name) {
        std::sync::Arc::make_mut(data).tweak.y_offset_factor = -0.11;
    }
}

fn style(style: &mut egui::Style) {
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Body, FontId::proportional(14.0)),
        (TextStyle::Button, FontId::proportional(14.0)),
        (TextStyle::Heading, bold(19.0)),
        (TextStyle::Monospace, FontId::monospace(13.0)),
    ].into();
    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(8.0, 6.0);
    spacing.button_padding = vec2(10.0, 4.0);
    spacing.interact_size.y = 24.0;
    spacing.menu_margin = Margin::same(6);
    spacing.window_margin = Margin::same(14);

    // Right after one hint, egui shows the next at once: the pointer passing over the buttons
    // made small windows flash. Each now waits for the pointer to rest.
    style.interaction.tooltip_grace_time = 0.0;

    let visuals = &mut style.visuals;
    *visuals = if is_light() { egui::Visuals::light() } else { egui::Visuals::dark() };
    visuals.panel_fill = PANEL();
    visuals.window_fill = CARD();
    visuals.window_stroke = Stroke::new(1.0, EDGE());
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.faint_bg_color = CARD();
    visuals.extreme_bg_color = glass::sunk(DEEP());
    visuals.code_bg_color = DEEP();
    visuals.override_text_color = None;
    visuals.weak_text_color = Some(WEAK());
    visuals.hyperlink_color = ACCENT();
    visuals.selection.bg_fill = ACCENT().gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT());
    visuals.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(110) };
    visuals.popup_shadow = egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(90) };
    let radius = CornerRadius::same(if finish() == Finish::Usual { 7 } else { 12 });
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = CARD();
    widgets.noninteractive.weak_bg_fill = CARD();
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, EDGE());
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT());
    widgets.noninteractive.corner_radius = radius;
    for (state, fill, text) in [(&mut widgets.inactive, IDLE(), TEXT()), (&mut widgets.hovered, HOVER(), STRONG()), (&mut widgets.active, HELD(), STRONG()), (&mut widgets.open, HOVER(), STRONG())] {
        // In glass, fields and lists let what is behind through.
        let fill = if is_glass() { STRONG().gamma_multiply(if fill == IDLE() { 0.09 } else if fill == HOVER() { 0.15 } else { 0.21 }) } else { fill };
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, if is_glass() { STRONG().gamma_multiply(0.20) } else { mix(fill, ACCENT(), 0.22) });
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    widgets.hovered.bg_stroke = Stroke::new(1.0, mix(HOVER(), ACCENT(), 0.75));
    widgets.active.bg_stroke = Stroke::new(1.0, ACCENT());
    if is_light() {
        visuals.window_shadow.color = Color32::from_black_alpha(40);
        visuals.popup_shadow.color = Color32::from_black_alpha(30);
    }
    if is_glass() {
        visuals.window_corner_radius = CornerRadius::same(20);
        visuals.menu_corner_radius = CornerRadius::same(14);
    }
    style.animation_time = lasts(egui::Style::default().animation_time);
    if is_plain() {
        style.visuals.window_shadow = egui::Shadow::NONE;
        style.visuals.popup_shadow = egui::Shadow::NONE;
    }
}

/// A rounded box filled from `left` to `right`, the way the main buttons are.
pub fn gradient_box(painter: &egui::Painter, rect: egui::Rect, radius: f32, left: Color32, right: Color32) {
    use std::f32::consts::FRAC_PI_2;
    let radius = radius.min(rect.height() / 2.0).min(rect.width() / 2.0);
    // The outline, corner by corner: it is convex, so a fan from its middle fills it.
    let corners = [
        (egui::pos2(rect.right() - radius, rect.top() + radius), -FRAC_PI_2),
        (egui::pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (egui::pos2(rect.left() + radius, rect.bottom() - radius), FRAC_PI_2),
        (egui::pos2(rect.left() + radius, rect.top() + radius), 2.0 * FRAC_PI_2),
    ];
    let mut outline = Vec::new();
    for (middle, start) in corners {
        for step in 0..=6 {
            let angle = start + FRAC_PI_2 * step as f32 / 6.0;
            outline.push(middle + radius * egui::vec2(angle.cos(), angle.sin()));
        }
    }
    let colour_at = |x: f32| {
        let t = ((x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        Color32::from(egui::lerp(egui::Rgba::from(left)..=egui::Rgba::from(right), t))
    };
    if is_plain() {
        painter.rect_filled(rect, radius, colour_at(rect.center().x));
        return;
    }
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), colour_at(rect.center().x));
    for point in &outline {
        mesh.colored_vertex(*point, colour_at(point.x));
    }
    let count = outline.len() as u32;
    for at in 0..count {
        mesh.add_triangle(0, 1 + at, 1 + (at + 1) % count);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// A thin line of light down the side of a place: the main colour's three lights
/// going slowly down it.
pub fn light_line(painter: &egui::Painter, rect: egui::Rect, time: f64) {
    if is_plain() {
        painter.rect_filled(rect, 0.0, EDGE());
        return;
    }
    let turn = (time / ROUND).rem_euclid(1.0) as f32;
    let pieces = (rect.height() / 12.0).ceil().max(1.0) as u32;
    let mut mesh = egui::Mesh::default();
    for piece in 0..=pieces {
        let share = piece as f32 / pieces as f32;
        let (y, colour) = (egui::lerp(rect.y_range(), share), lights_at(share - turn).gamma_multiply(0.85));
        mesh.colored_vertex(egui::pos2(rect.left(), y), colour);
        mesh.colored_vertex(egui::pos2(rect.right(), y), colour);
        if piece > 0 {
            let at = piece * 2;
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at + 1, at);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The one button that stays alive: its fill drifts between the main colour's
/// lights, which go round its edge in a soft glow. `lit` from 0 at rest to 1 under
/// the pointer; `spin` adds to where the lights stand (1 is once round).
pub fn living_box(painter: &egui::Painter, rect: egui::Rect, radius: f32, lit: f32, time: f64, spin: f32) {
    let rect = egui::emath::GuiRounding::round_to_pixels(rect, painter.pixels_per_point());
    if is_plain() {
        flat_neon(painter, rect, radius, lit);
        return;
    }
    let strength = if is_light() { 0.24 + 0.14 * lit } else { 0.48 + 0.22 * lit };
    let glow = egui::Shadow { offset: [0, 0], blur: (9.0 + 9.0 * lit) as u8, spread: 0, color: drifting(time, 4.0).gamma_multiply(strength) };
    painter.add(glow.as_shape(rect, radius));
    let base = if is_light() { CARD() } else { DEEP() };
    let amount = if is_light() { 0.14 } else { 0.26 } + 0.10 * lit;
    let through = if glass::worn() {
        glass::pane(painter, rect, radius, base, 0.10);
        0.45
    } else {
        1.0
    };
    gradient_box(painter, rect, radius, mix(base, drifting(time, 0.0), amount).gamma_multiply(through), mix(base, drifting(time, 9.0), amount).gamma_multiply(through));
    let turn = (time / BUTTON_ROUND).rem_euclid(1.0) as f32 + spin;
    ring(painter, rect, radius, 1.5 + 0.3 * lit, |at| lights_at(way_round(rect, at) - turn));
}

/// A main button without effects: one colour and a line round it.
fn flat_neon(painter: &egui::Painter, rect: egui::Rect, radius: f32, lit: f32) {
    let base = if is_light() { CARD() } else { DEEP() };
    painter.rect(rect, radius, mix(base, ACCENT(), 0.22 + 0.10 * lit), Stroke::new(1.0, ACCENT()), egui::StrokeKind::Inside);
}

/// The three lights around a ring: where `turn` (0 to 1) of the way round falls between them.
fn lights_at(turn: f32) -> Color32 {
    let lights = [ACCENT(), ACCENT2(), GLOW3()];
    let along = turn.rem_euclid(1.0) * 3.0;
    let (at, between) = (along.floor() as usize % 3, along.fract());
    let smooth = between * between * (3.0 - 2.0 * between);
    Color32::from(egui::lerp(egui::Rgba::from(lights[at])..=egui::Rgba::from(lights[(at + 1) % 3]), smooth))
}

/// A ring along a rounded box's edge, inside it: as thick everywhere, its two
/// sides smoothed over one screen pixel. `colour_at` colours each point of it.
pub fn ring(painter: &egui::Painter, rect: egui::Rect, radius: f32, width: f32, colour_at: impl Fn(egui::Pos2) -> Color32) {
    use std::f32::consts::FRAC_PI_2;
    let pixel = 1.0 / painter.pixels_per_point();
    let radius = radius.min(rect.height() / 2.0).min(rect.width() / 2.0).max(width + pixel);
    let corners = [
        (egui::pos2(rect.right() - radius, rect.top() + radius), -FRAC_PI_2),
        (egui::pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (egui::pos2(rect.left() + radius, rect.bottom() - radius), FRAC_PI_2),
        (egui::pos2(rect.left() + radius, rect.top() + radius), 2.0 * FRAC_PI_2),
    ];
    // Where it passes: round each corner, then along the side to the next one,
    // close enough together for the colours of a long side to show.
    let steps = 12;
    let mut path = Vec::new();
    for (at, (middle, start)) in corners.iter().enumerate() {
        for step in 0..=steps {
            path.push((*middle, egui::Vec2::angled(start + FRAC_PI_2 * step as f32 / steps as f32)));
        }
        let next = corners[(at + 1) % 4].0;
        let pieces = ((next - *middle).length() / 24.0).ceil() as usize;
        for piece in 1..pieces {
            path.push((middle.lerp(next, piece as f32 / pieces as f32), egui::Vec2::angled(start + FRAC_PI_2)));
        }
    }
    // Four loops at the same places: faded outside, the ring's two sides, faded inside.
    let reaches = [radius + pixel * 0.5, radius - pixel * 0.5, radius - width + pixel * 0.5, radius - width - pixel * 0.5];
    let mut mesh = egui::Mesh::default();
    for (middle, out) in &path {
        let colour = colour_at(*middle + radius * *out);
        for (at, reach) in reaches.iter().enumerate() {
            let seen = if at == 0 || at == 3 { Color32::TRANSPARENT } else { colour };
            mesh.colored_vertex(*middle + reach.max(0.0) * *out, seen);
        }
    }
    let count = path.len() as u32;
    for point in 0..count {
        let (a, b) = (point * 4, ((point + 1) % count) * 4);
        for band in 0..3 {
            mesh.add_triangle(a + band, b + band, a + band + 1);
            mesh.add_triangle(b + band, b + band + 1, a + band + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// How far round a box a point of its edge is, from 0 to 1, from its top left
/// corner and the way a clock turns: as far for each length of the edge.
pub fn way_round(rect: egui::Rect, point: egui::Pos2) -> f32 {
    let (w, h) = (rect.width().max(1.0), rect.height().max(1.0));
    let (x, y) = ((point.x - rect.left()).clamp(0.0, w), (point.y - rect.top()).clamp(0.0, h));
    let sides = [(y, x), (w - x, w + y), (h - y, w + h + w - x), (x, 2.0 * w + h + h - y)];
    let nearest = sides.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default().1;
    (nearest / (2.0 * (w + h))).rem_euclid(1.0)
}

/// How long the lights of a box to write in take to go round it, in seconds.
pub const ROUND: f64 = 24.0;
/// The same round the living button: quicker, it is small.
const BUTTON_ROUND: f64 = 7.0;
/// And round a box to write in.
const EDGE_ROUND: f64 = 8.0;

/// The edge of a box to write in: the main colour's three lights going slowly round it,
/// or a soft rainbow when what is written goes to an agent. Quick enough to be seen moving.
pub fn living_edge(painter: &egui::Painter, rect: egui::Rect, radius: f32, time: f64, agent: bool) {
    if is_plain() {
        painter.rect_stroke(rect, radius, Stroke::new(1.0, if agent { ACCENT2() } else { HELD() }), egui::StrokeKind::Inside);
        return;
    }
    let turn = (time / EDGE_ROUND).rem_euclid(1.0) as f32;
    ring(painter, rect, radius, 1.4, |at| {
        let share = way_round(rect, at) - turn;
        if agent { rainbow(share) } else { lights_at(share).gamma_multiply(0.8) }
    });
}

/// Soft colours of the rainbow, all the way round: 1 is 0 again.
pub fn rainbow(share: f32) -> Color32 {
    const LIGHTS: [(u8, u8, u8); 6] = [(196, 98, 106), (200, 150, 84), (134, 168, 98), (82, 162, 172), (110, 128, 202), (166, 106, 182)];
    let along = share.rem_euclid(1.0) * LIGHTS.len() as f32;
    let light = |n: usize| {
        let (r, g, b) = LIGHTS[n % LIGHTS.len()];
        egui::Rgba::from(Color32::from_rgb(r, g, b))
    };
    let step = along as usize;
    Color32::from(egui::lerp(light(step)..=light(step + 1), along.fract()))
}

/// A quiet button: a soft fill that leans to the main colour's neighbour, under a
/// thin edge. `lit` from 0 at rest to 1 under the pointer wakes its edge and a glow.
pub fn button_box(painter: &egui::Painter, rect: egui::Rect, radius: f32, lit: f32, held: bool) {
    let rect = egui::emath::GuiRounding::round_to_pixels(rect, painter.pixels_per_point());
    if is_plain() {
        let base = if held { HELD() } else { mix(IDLE(), HOVER(), lit) };
        painter.rect(rect, radius, base, Stroke::new(1.0, mix(base, ACCENT(), 0.20 + 0.40 * lit)), egui::StrokeKind::Inside);
        return;
    }
    if lit > 0.0 {
        let glow = egui::Shadow { offset: [0, 0], blur: (10.0 * lit) as u8, spread: 0, color: ACCENT().gamma_multiply(lit * if is_light() { 0.16 } else { 0.22 }) };
        painter.add(glow.as_shape(rect, radius));
    }
    if glass::worn() {
        // Clear glass that takes the accent under the pointer.
        let clear = if is_light() { Color32::WHITE } else { STRONG() };
        let amount = if is_light() { 0.38 } else { 0.11 } + 0.20 * lit + if held { 0.12 } else { 0.0 };
        glass::pane(painter, rect, radius, mix(clear, ACCENT(), lit), amount);
        if lit > 0.0 {
            ring(painter, rect, radius, 1.0, |_| ACCENT().gamma_multiply(0.7 * lit));
        }
        return;
    }
    let base = if held { HELD() } else { mix(IDLE(), HOVER(), lit) };
    gradient_box(painter, rect, radius, mix(base, ACCENT(), 0.03 + 0.05 * lit), mix(base, ACCENT2(), 0.07 + 0.07 * lit));
    let (from, to) = (mix(base, ACCENT(), 0.20 + 0.60 * lit), mix(base, ACCENT2(), 0.20 + 0.60 * lit));
    ring(painter, rect, radius, 1.0, |at| mix(from, to, ((at.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0)));
}

/// A button filled with colour, for the one thing to do or for what takes something
/// away: from `left` to `right`, brighter and glowing under the pointer.
pub fn full_box(painter: &egui::Painter, rect: egui::Rect, radius: f32, (left, right): (Color32, Color32), lit: f32, held: bool) {
    let rect = egui::emath::GuiRounding::round_to_pixels(rect, painter.pixels_per_point());
    let shade = |colour: Color32| if held { mix(colour, Color32::BLACK, 0.18) } else { mix(colour, Color32::WHITE, 0.10 * lit) };
    if is_plain() {
        painter.rect_filled(rect, radius, shade(left));
        return;
    }
    if lit > 0.0 {
        painter.add(egui::Shadow { offset: [0, 0], blur: (16.0 * lit) as u8, spread: 0, color: left.gamma_multiply(0.45 * lit) }.as_shape(rect, radius));
    }
    if glass::worn() {
        // The same colours in the glass: what is behind still lights it.
        glass::pane(painter, rect, radius, shade(mix(left, right, 0.5)), 0.30);
        gradient_box(painter, rect, radius, shade(left).gamma_multiply(0.66), shade(right).gamma_multiply(0.66));
        return;
    }
    gradient_box(painter, rect, radius, shade(left), shade(right));
    ring(painter, rect, radius, 1.0, |at| {
        let down = ((at.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        mix(mix(left, right, ((at.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0)), Color32::WHITE, 0.45 - 0.33 * down)
    });
}

/// A box over a dark fill tinted with the accent, under a thin edge. `edge` from
/// 0 to 1 turns that edge from a quiet line of the accent into the three lights
/// all the way round; `turn` turns those lights round the box (1 is once round);
/// `lit` from 0 at rest to 1 under the pointer brings a soft glow around it.
pub fn neon_box(painter: &egui::Painter, rect: egui::Rect, radius: f32, lit: f32, edge: f32, turn: f32) {
    // On whole screen pixels: the edge falls the same on every side.
    let rect = egui::emath::GuiRounding::round_to_pixels(rect, painter.pixels_per_point());
    if is_plain() {
        flat_neon(painter, rect, radius, lit);
        return;
    }
    if lit > 0.0 {
        let glow = egui::Shadow { offset: [0, 0], blur: (8.0 + 12.0 * lit) as u8, spread: 0,
                                  color: ACCENT().gamma_multiply(lit * if is_light() { 0.25 } else { 0.38 }) };
        painter.add(glow.as_shape(rect, radius));
    }
    let base = if is_light() { CARD() } else { DEEP() };
    let amount = if is_light() { 0.10 + 0.06 * lit } else { 0.17 + 0.08 * lit };
    if glass::worn() {
        glass::pane(painter, rect, radius, mix(base, ACCENT(), 2.0 * amount), 0.5);
    } else {
        painter.rect_filled(rect, radius, mix(base, ACCENT(), amount));
    }
    let quiet = mix(base, ACCENT(), if is_light() { 0.55 } else { 0.5 });
    let centre = rect.center();
    let (half_w, half_h) = (rect.width() / 2.0, rect.height() / 2.0);
    let width = 1.0 + 0.5 * edge;
    ring(painter, rect, radius, width, |point| {
        // Round the box as round a circle: the lights spread evenly on a long button too.
        let angle: f32 = ((point.y - centre.y) / half_h).atan2((point.x - centre.x) / half_w);
        let lights = lights_at(angle / std::f32::consts::TAU - turn);
        Color32::from(egui::lerp(egui::Rgba::from(quiet)..=egui::Rgba::from(lights), edge))
    });
}

#[allow(non_snake_case)]
/// The words on a neon box: light in the dark, the accent in the light.
pub fn NEON_INK() -> Color32 {
    family(4)
}

/// A soft round light, strongest in its middle, gone at `radius`.
pub fn glow(painter: &egui::Painter, middle: egui::Pos2, radius: f32, colour: Color32, strength: f32) {
    halo(painter, middle, egui::Vec2::splat(radius), colour, strength);
}

/// The same, wider than high: `half` is how far it goes each way.
pub fn halo(painter: &egui::Painter, middle: egui::Pos2, half: egui::Vec2, colour: Color32, strength: f32) {
    if is_plain() {
        return;
    }
    let rings = [(0.0, 1.0), (0.35, 0.62), (0.65, 0.26), (1.0, 0.0)];
    let segments = 48;
    let mut mesh = egui::Mesh::default();
    for (distance, power) in rings {
        let tint = colour.gamma_multiply(strength * power);
        for step in 0..segments {
            let angle = std::f32::consts::TAU * step as f32 / segments as f32;
            mesh.colored_vertex(middle + distance * half * egui::vec2(angle.cos(), angle.sin()), tint);
        }
    }
    for ring in 0..rings.len() as u32 - 1 {
        for step in 0..segments {
            let (a, b) = (ring * segments + step, ring * segments + (step + 1) % segments);
            let (c, d) = (a + segments, b + segments);
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(b, d, c);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The background of the pages: three soft lights in the accent's colours, drifting
/// slowly, each on its own course, over a minute or so.
pub fn aurora(painter: &egui::Painter, rect: egui::Rect, time: f64) {
    let t = time as f32;
    let size = rect.width().max(rect.height());
    // Glass needs something to show through it.
    let strength = if is_light() { 0.16 } else { 0.15 } * if is_glass() { 2.4 } else { 1.0 };
    let lights = [
        (ACCENT(), 0.110, 0.081, 0.0, 0.62),
        (ACCENT2(), 0.068, 0.099, 2.1, 0.55),
        (GLOW3(), 0.090, 0.059, 4.2, 0.45),
    ];
    for (colour, speed_x, speed_y, phase, reach) in lights {
        let x = rect.left() + rect.width() * (0.5 + 0.42 * (t * speed_x + phase).sin());
        let y = rect.top() + rect.height() * (0.5 + 0.40 * (t * speed_y + phase * 1.3).cos());
        glow(painter, egui::pos2(x, y), size * reach, colour, strength);
    }
}

/// The background's three lights as one colour drifting from each to the next,
/// at `time`, `offset` seconds along: what the sessions' tabs are edged with.
pub fn drifting(time: f64, offset: f32) -> Color32 {
    let lights = [ACCENT(), ACCENT2(), GLOW3()];
    // A full turn of the three in about forty seconds.
    let turn = ((time as f32 + offset) / 13.0).rem_euclid(3.0);
    let (at, between) = (turn.floor() as usize, turn.fract());
    let smooth = between * between * (3.0 - 2.0 * between);
    let (from, to) = (lights[at % 3], lights[(at + 1) % 3]);
    mix(from, to, smooth)
}

/// Dresses the window. Called once, before the first frame.
pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    set_light(ctx, false);
}

/// Changes the theme, at once.
pub fn set_light(ctx: &egui::Context, light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.all_styles_mut(style);
}

/// Takes another finish, by its name in the settings.
pub fn set_finish(ctx: &egui::Context, finish: Finish) {
    FINISH.set(finish);
    ctx.all_styles_mut(style);
}

/// Takes another main colour, by its id; an unknown one is the usual one.
pub fn set_accent(ctx: &egui::Context, id: &str) {
    ACCENT_AT.store(ACCENTS.iter().position(|a| a.id == id).unwrap_or(0), Ordering::Relaxed);
    ctx.all_styles_mut(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_turned_round_does_not_jump() {
        let (mut at, mut speed, mut top) = (0.0, 0.0, 0.0f32);
        for frame in 0..200 {
            let goal = if frame < 8 { 1.0 } else { 0.0 };
            let (next, fast) = sprung(at, speed, goal, 7.0 / 0.25, 1.0 / 120.0);
            assert!((next - at).abs() < 0.12, "frame {frame}: {at} then {next}");
            (at, speed, top) = (next, fast, top.max(next));
        }
        assert!(at == 0.0 && top > 0.3 && top < 1.0, "{at} {top}");
    }

    #[test]
    fn every_main_colour_has_its_own_id_and_reads_on_its_neon_box() {
        let mut ids: Vec<&str> = ACCENTS.iter().map(|a| a.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), ACCENTS.len(), "no two with the same id");
        assert_eq!(ACCENTS[0].id, "orange", "the usual one first");
        // The words of a neon box stand out from its fill: far in brightness.
        let bright = |c: Rgb| 0.2126 * c.0 as f32 + 0.7152 * c.1 as f32 + 0.0722 * c.2 as f32;
        for accent in &ACCENTS {
            assert!(bright(accent.dark[4]) > 200.0, "{}: light words in the dark", accent.id);
            assert!(bright(accent.light[4]) < 130.0, "{}: dark words in the light", accent.id);
        }
    }

    #[test]
    fn the_lights_of_an_edge_go_all_the_way_round_without_a_jump() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), vec2(600.0, 70.0));
        // The four corners, the way a clock turns.
        let whole = 2.0 * (600.0 + 70.0);
        for (point, wanted) in [(rect.center_top(), 300.0), (rect.right_center(), 635.0), (rect.center_bottom(), 970.0), (rect.left_center(), 1305.0)] {
            assert!((way_round(rect, point) - wanted / whole).abs() < 0.001, "{point:?}");
        }
        assert_eq!(rainbow(0.0), rainbow(1.0), "it closes");
        for colour in [rainbow, lights_at] {
            let mut last = colour(-1.0);
            for step in 1..=4000 {
                let now = colour(-1.0 + step as f32 / 2000.0);
                let gap = [now.r().abs_diff(last.r()), now.g().abs_diff(last.g()), now.b().abs_diff(last.b())];
                assert!(gap.iter().all(|g| *g <= 4), "a jump at {step}: {last:?} to {now:?}");
                last = now;
            }
        }
    }

    #[test]
    fn the_drifting_colour_passes_through_each_light_and_never_jumps() {
        assert_eq!(drifting(0.0, 0.0), ACCENT());
        assert_eq!(drifting(13.0, 0.0), ACCENT2());
        assert_eq!(drifting(0.0, 26.0), GLOW3());
        assert_eq!(drifting(39.0, 0.0), ACCENT(), "a full turn comes back");
        assert_eq!(drifting(-13.0, 0.0), GLOW3(), "before the start, the turn goes on backwards");
        let mut last = drifting(0.0, 0.0);
        for step in 1..=4000 {
            let now = drifting(step as f64 * 0.01, 0.0);
            let gap = [now.r().abs_diff(last.r()), now.g().abs_diff(last.g()), now.b().abs_diff(last.b())];
            assert!(gap.iter().all(|g| *g <= 2), "a jump at {step}: {last:?} to {now:?}");
            last = now;
        }
    }
}
