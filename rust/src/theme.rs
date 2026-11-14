//! How the window looks: its colours, its fonts, its icons.
//!
//! The fonts are Windows' own (Segoe UI, Cascadia Mono, Segoe Fluent Icons), read
//! from its fonts folder: nothing to ship. On a PC without one of them, egui's own
//! font takes its place and the icons are left out.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle, vec2};

static LIGHT: AtomicBool = AtomicBool::new(false);

/// Whether the light theme is on.
pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

/// One colour, in the dark theme and in the light one. The light one is soft: grey
/// blues, never a white that dazzles.
macro_rules! colour {
    ($(#[$doc:meta])* $name:ident, $dark:expr, $light:expr) => {
        $(#[$doc])*
        #[allow(non_snake_case)]
        pub fn $name() -> Color32 {
            let (r, g, b) = if is_light() { $light } else { $dark };
            Color32::from_rgb(r, g, b)
        }
    };
}

colour!(/// Backgrounds, from the deepest to the nearest.
        DEEP, (14, 16, 20), (214, 219, 227));
colour!(PANEL, (20, 23, 29), (226, 230, 236));
colour!(SIDE, (17, 19, 24), (218, 223, 230));
colour!(CARD, (26, 30, 38), (236, 239, 243));
colour!(EDGE, (40, 45, 56), (200, 206, 216));
colour!(/// What can be clicked, at rest, under the pointer, held.
        IDLE, (34, 39, 50), (209, 215, 224));
colour!(HOVER, (44, 50, 64), (198, 205, 216));
colour!(HELD, (54, 61, 78), (186, 194, 207));
colour!(/// The one colour that says "here": the main buttons, the selection, the session in use.
        ACCENT, (108, 140, 255), (84, 112, 214));
colour!(ACCENT_HOVER, (128, 158, 255), (100, 128, 226));
colour!(TEXT, (226, 230, 237), (44, 50, 63));
colour!(WEAK, (138, 145, 160), (104, 112, 128));
colour!(/// The text under the pointer or chosen: brighter than TEXT in the dark, darker in the light.
        STRONG, (255, 255, 255), (22, 26, 36));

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
    pub const SEARCH: char = '\u{E721}';
    pub const SUN: char = '\u{E706}';
    pub const MOON: char = '\u{E708}';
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
    *visuals = if is_light() { egui::Visuals::light() } else { egui::Visuals::dark() };
    visuals.panel_fill = PANEL();
    visuals.window_fill = CARD();
    visuals.window_stroke = Stroke::new(1.0, EDGE());
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.faint_bg_color = CARD();
    visuals.extreme_bg_color = DEEP();
    visuals.code_bg_color = DEEP();
    visuals.override_text_color = None;
    visuals.weak_text_color = Some(WEAK());
    visuals.hyperlink_color = ACCENT();
    visuals.selection.bg_fill = ACCENT().gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT());
    visuals.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(110) };
    visuals.popup_shadow = egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(90) };
    let radius = CornerRadius::same(6);
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = CARD();
    widgets.noninteractive.weak_bg_fill = CARD();
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, EDGE());
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT());
    widgets.noninteractive.corner_radius = radius;
    for (state, fill, text) in [(&mut widgets.inactive, IDLE(), TEXT()), (&mut widgets.hovered, HOVER(), STRONG()), (&mut widgets.active, HELD(), STRONG()), (&mut widgets.open, HOVER(), STRONG())] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    widgets.hovered.bg_stroke = Stroke::new(1.0, if is_light() { Color32::from_rgb(170, 178, 192) } else { Color32::from_rgb(70, 78, 98) });
    if is_light() {
        visuals.window_shadow.color = Color32::from_black_alpha(40);
        visuals.popup_shadow.color = Color32::from_black_alpha(30);
    }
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
