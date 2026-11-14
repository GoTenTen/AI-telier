//! How the window looks: its colours, its fonts, its icons.
//!
//! The fonts are Windows' own (Segoe UI, Cascadia Mono, Segoe Fluent Icons), read
//! from its fonts folder: nothing to ship. On a PC without one of them, egui's own
//! font takes its place and the icons are left out.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle, vec2};

/// Backgrounds, from the deepest to the nearest.
pub const DEEP: Color32 = Color32::from_rgb(14, 16, 20);
pub const PANEL: Color32 = Color32::from_rgb(20, 23, 29);
pub const SIDE: Color32 = Color32::from_rgb(17, 19, 24);
pub const CARD: Color32 = Color32::from_rgb(26, 30, 38);
pub const EDGE: Color32 = Color32::from_rgb(40, 45, 56);
/// What can be clicked, at rest, under the pointer, held.
pub const IDLE: Color32 = Color32::from_rgb(34, 39, 50);
pub const HOVER: Color32 = Color32::from_rgb(44, 50, 64);
pub const HELD: Color32 = Color32::from_rgb(54, 61, 78);
/// The one colour that says "here": the main buttons, the selection, the session in use.
pub const ACCENT: Color32 = Color32::from_rgb(108, 140, 255);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(128, 158, 255);
pub const TEXT: Color32 = Color32::from_rgb(226, 230, 237);
pub const WEAK: Color32 = Color32::from_rgb(138, 145, 160);

/// Segoe Fluent Icons, or Segoe MDL2 Assets on Windows 10: the same code points.
pub mod icon {
    pub const FOLDER: char = '\u{E8B7}';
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
    pub const SYNC: char = '\u{E895}';
    pub const VOLUME: char = '\u{E767}';
    pub const CHEVRON_LEFT: char = '\u{E76B}';
    pub const CHEVRON_RIGHT: char = '\u{E76C}';
    pub const CHECK: char = '\u{E73E}';
    pub const GAME: char = '\u{E7FC}';
    pub const CLOUD: char = '\u{E753}';
    pub const LINK: char = '\u{E71B}';
    pub const CUBE: char = '\u{F158}';
    pub const SETTINGS: char = '\u{E713}';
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
    fonts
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

    let visuals = &mut style.visuals;
    *visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = CARD;
    visuals.window_stroke = Stroke::new(1.0, EDGE);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.faint_bg_color = CARD;
    visuals.extreme_bg_color = DEEP;
    visuals.code_bg_color = DEEP;
    visuals.override_text_color = None;
    visuals.weak_text_color = Some(WEAK);
    visuals.hyperlink_color = ACCENT;
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(110) };
    visuals.popup_shadow = egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(90) };
    let radius = CornerRadius::same(6);
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = CARD;
    widgets.noninteractive.weak_bg_fill = CARD;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, EDGE);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    widgets.noninteractive.corner_radius = radius;
    for (state, fill, text) in [(&mut widgets.inactive, IDLE, TEXT), (&mut widgets.hovered, HOVER, Color32::WHITE), (&mut widgets.active, HELD, Color32::WHITE), (&mut widgets.open, HOVER, Color32::WHITE)] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(70, 78, 98));
}

/// Dresses the window. Called once, before the first frame.
pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(style);
}
