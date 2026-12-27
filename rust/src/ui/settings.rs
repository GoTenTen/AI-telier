//! The settings: a tile for each subject, and each subject as panels that
//! arrange themselves in as many columns as the window has room for. Also the
//! switches, choices and previews they are made of.

use super::*;

/// What a page of settings is about: its id (kept in the history of pages),
/// its name, its icon and the two colours of its tile.
struct Subject {
    id: &'static str,
    name: &'static str,
    glyph: char,
    colours: [(u8, u8, u8); 2],
}

const SUBJECTS: [Subject; 6] = [
    Subject { id: "look", name: "Apparence", glyph: icon::PALETTE, colours: [(110, 140, 255), (167, 139, 250)] },
    Subject { id: "accounts", name: "Comptes", glyph: icon::PERSON, colours: [(79, 183, 196), (106, 190, 120)] },
    Subject { id: "agents", name: "Agents", glyph: icon::FLAG, colours: [(217, 119, 87), (229, 180, 84)] },
    Subject { id: "sounds", name: "Sons et alertes", glyph: icon::VOLUME, colours: [(224, 106, 154), (167, 139, 250)] },
    Subject { id: "skills", name: "Skills", glyph: icon::LIBRARY, colours: [(143, 111, 240), (92, 120, 240)] },
    Subject { id: "updates", name: "Mises à jour", glyph: icon::SYNC, colours: [(106, 190, 120), (79, 183, 196)] },
];

/// One panel of a subject.
enum Panel {
    Style,
    Theme,
    Accent,
    Medals,
    TextSize,
    Motion,
    Talks,
    Account(Account, Value),
    NewAccount,
    Supers,
    Locals,
    Sounds,
    Alerts,
    Skills,
    App,
    Claude,
    Antigravity,
}

/// The widest the settings go, the narrowest column of panels, and what is between two.
pub(super) const WIDEST: f32 = 1180.0;
const COLUMN: f32 = 320.0;
const GAP: f32 = 14.0;

/// How many columns of at least `least` fit in `width`.
fn columns(width: f32, least: f32, most: usize) -> usize {
    (((width + GAP) / (least + GAP)).floor() as usize).clamp(1, most)
}

/// Draws `count` things in columns, each under the one before it in its column:
/// a thing always keeps its column, whatever the others' heights do.
pub(super) fn in_columns(ui: &mut egui::Ui, count: usize, mut add: impl FnMut(&mut egui::Ui, usize)) {
    let room = ui.available_width();
    let many = columns(room, COLUMN, 3).min(count.max(1));
    let width = (room - GAP * (many as f32 - 1.0)) / many as f32;
    let start = ui.cursor().min;
    let mut ends = vec![start.y; many];
    for at in 0..count {
        let column = at % many;
        let place = egui::Rect::from_min_size(egui::pos2(start.x + column as f32 * (width + GAP), ends[column]), vec2(width, 4000.0));
        let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(("panel", at)).max_rect(place).layout(Layout::top_down(Align::Min)));
        inner.set_width(width);
        add(&mut inner, at);
        ends[column] = inner.min_rect().bottom() + GAP;
    }
    let end = ends.into_iter().fold(start.y, f32::max);
    ui.allocate_rect(egui::Rect::from_min_max(start, egui::pos2(start.x + room, end)), Sense::hover());
}

/// A panel of the settings or of a project's page.
pub(super) fn panel(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(theme::CARD()).stroke(egui::Stroke::new(1.0, theme::EDGE())).corner_radius(theme::round(11.0)).inner_margin(15).glazed(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// The words under a panel's title.
pub(super) fn under(ui: &mut egui::Ui, words: &str) {
    ui.add(egui::Label::new(RichText::new(words).size(12.5).color(theme::WEAK())).wrap());
    ui.add_space(6.0);
}

/// The knob of a switch, in `rect`; `on` from 0 to 1.
fn knob(painter: &egui::Painter, rect: egui::Rect, on: f32, enabled: bool) {
    let round = rect.height() / 2.0;
    let fade = if enabled { 1.0 } else { 0.45 };
    let off = theme::HELD().gamma_multiply(fade);
    if on > 0.0 && !theme::is_plain() {
        theme::gradient_box(painter, rect, round, theme::mix(theme::HELD(), theme::ACCENT(), on).gamma_multiply(fade), theme::mix(theme::HELD(), theme::ACCENT2(), on).gamma_multiply(fade));
    } else {
        painter.rect_filled(rect, round, if on > 0.5 { theme::ACCENT().gamma_multiply(fade) } else { off });
    }
    painter.rect_stroke(rect, round, egui::Stroke::new(1.0, theme::TEXT().gamma_multiply(0.14 * fade)), egui::StrokeKind::Inside);
    let middle = egui::pos2(egui::lerp(rect.left() + round..=rect.right() - round, on), rect.center().y);
    painter.circle_filled(middle, round - 3.0, Color32::WHITE.gamma_multiply(fade));
}

/// A line that turns something on or off: its name, what it does, and its switch at the right.
pub(super) fn switch(ui: &mut egui::Ui, on: &mut bool, label: &str, words: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let room = ui.available_width() - 60.0;
    let name = ui.painter().layout(label.to_owned(), egui::FontId::proportional(13.5), if enabled { theme::TEXT() } else { theme::WEAK() }, room);
    let more = (!words.is_empty()).then(|| ui.painter().layout(words.to_owned(), egui::FontId::proportional(12.0), theme::WEAK(), room));
    let tall = name.size().y + more.as_ref().map_or(0.0, |m| m.size().y + 1.0);
    let (rect, mut response) = ui.allocate_exact_size(vec2(ui.available_width(), (tall + 14.0).max(36.0)), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, *on, label));
    let along = ui.ctx().animate_bool_with_time(response.id.with("on"), *on, theme::lasts(0.16));
    let painter = ui.painter();
    if response.hovered() && enabled {
        painter.rect_filled(rect.expand2(vec2(6.0, 0.0)), theme::round(7.0), theme::IDLE());
    }
    let top = rect.center().y - tall / 2.0;
    let below = top + name.size().y + 1.0;
    painter.galley(egui::pos2(rect.left(), top), name, theme::TEXT());
    if let Some(more) = more {
        painter.galley(egui::pos2(rect.left(), below), more, theme::WEAK());
    }
    knob(painter, egui::Rect::from_center_size(egui::pos2(rect.right() - 21.0, rect.center().y), vec2(40.0, 23.0)), along, enabled);
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// What a dialog or a card turns on or off: a box to tick, or a small switch
/// before its words when the window is not dressed as usual.
pub(super) fn tick(ui: &mut egui::Ui, on: &mut bool, label: &str) -> egui::Response {
    if theme::finish() == Finish::Usual {
        return ui.checkbox(on, label);
    }
    let words = ui.painter().layout(label.to_owned(), egui::FontId::proportional(13.0), theme::TEXT(), (ui.available_width() - 42.0).max(60.0));
    let (rect, mut response) = ui.allocate_exact_size(vec2(words.size().x + 40.0, words.size().y.max(20.0) + 4.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, *on, label));
    let along = ui.ctx().animate_bool_with_time(response.id.with("on"), *on, theme::lasts(0.16));
    knob(ui.painter(), egui::Rect::from_center_size(egui::pos2(rect.left() + 16.0, rect.center().y), vec2(30.0, 17.0)), along, enabled);
    ui.painter().galley(egui::pos2(rect.left() + 40.0, rect.center().y - words.size().y / 2.0), words, theme::TEXT());
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A line with a few choices side by side, the chosen one lit. Under its name where they do not fit beside it.
fn segments(ui: &mut egui::Ui, label: &str, value: &str, options: &[(&'static str, &str)]) -> Option<&'static str> {
    let font = egui::FontId::proportional(12.5);
    let widths: Vec<f32> = options.iter().map(|o| ui.painter().layout_no_wrap(o.1.to_owned(), font.clone(), theme::TEXT()).size().x + 22.0).collect();
    let wide = widths.iter().sum::<f32>() + 6.0;
    let named = ui.painter().layout_no_wrap(label.to_owned(), egui::FontId::proportional(13.5), theme::TEXT());
    let beside = named.size().x + 12.0 + wide <= ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), if beside { 40.0 } else { 58.0 }), Sense::hover());
    let track = egui::Rect::from_min_size(if beside { egui::pos2(row.right() - wide, row.center().y - 15.0) } else { egui::pos2(row.left(), row.top() + 24.0) }, vec2(wide, 30.0));
    let line = if beside { row.center().y } else { row.top() + 12.0 };
    ui.painter().galley(egui::pos2(row.left(), line - named.size().y / 2.0), named, theme::TEXT());
    ui.painter().rect(track, 15.0, if theme::is_glass() { theme::STRONG().gamma_multiply(0.07) } else { theme::IDLE() }, egui::Stroke::new(1.0, theme::EDGE()), egui::StrokeKind::Inside);
    let mut left = track.left() + 3.0;
    let mut picked = None;
    for ((id, name), width) in options.iter().zip(widths) {
        let place = egui::Rect::from_min_size(egui::pos2(left, track.top() + 3.0), vec2(width, 24.0));
        left += width;
        let chosen = *id == value;
        let response = ui.interact(place, ui.id().with((label, *id)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, chosen, format!("{label} : {name}")));
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), chosen, theme::lasts(0.15));
        if lit > 0.0 {
            ui.painter().rect_filled(place, 12.0, theme::ACCENT().gamma_multiply(0.30 * lit));
        } else if response.hovered() {
            ui.painter().rect_filled(place, 12.0, theme::HOVER());
        }
        ui.painter().text(place.center(), egui::Align2::CENTER_CENTER, name, font.clone(), if chosen { theme::STRONG() } else { theme::TEXT() });
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !chosen {
            picked = Some(*id);
        }
    }
    picked
}

/// Choices shown as small pictures of what they give, side by side.
fn previews(ui: &mut egui::Ui, options: &[(&'static str, &str, &str)], value: &str, draw: impl Fn(&egui::Painter, egui::Rect, &str)) -> Option<&'static str> {
    let gap = 9.0;
    let width = ((ui.available_width() - gap * (options.len() as f32 - 1.0)) / options.len() as f32).min(170.0);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 98.0), Sense::hover());
    let mut picked = None;
    for (at, (id, name, hint)) in options.iter().enumerate() {
        let rect = egui::Rect::from_min_size(row.min + vec2(at as f32 * (width + gap), 0.0), vec2(width, 98.0));
        let chosen = *id == value;
        let response = ui.interact(rect, ui.id().with(("preview", *id)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, chosen, *name));
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
        let painter = ui.painter();
        let edge = if chosen { theme::ACCENT() } else { theme::mix(theme::EDGE(), theme::ACCENT(), 0.7 * lit) };
        let fill = if chosen { theme::ACCENT().gamma_multiply(0.13) } else { theme::IDLE().gamma_multiply(lit) };
        painter.rect(rect, theme::round(9.0), fill, egui::Stroke::new(if chosen { 1.6 } else { 1.0 }, edge), egui::StrokeKind::Inside);
        draw(painter, egui::Rect::from_min_max(rect.min + vec2(7.0, 7.0), egui::pos2(rect.right() - 7.0, rect.top() + 68.0)), id);
        painter.text(egui::pos2(rect.center().x, rect.top() + 83.0), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(12.5), if chosen { theme::STRONG() } else { theme::TEXT() });
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let response = if hint.is_empty() { response } else { response.on_hover_text(*hint) };
        if response.clicked() && !chosen {
            picked = Some(*id);
        }
    }
    picked
}

/// A window in little, for each style.
fn style_picture(painter: &egui::Painter, rect: egui::Rect, id: &str) {
    let light = theme::is_light();
    let grey = |level: u8| if light { Color32::from_gray(255 - level / 2) } else { Color32::from_gray(level) };
    let side = egui::Rect::from_min_max(rect.min + vec2(6.0, 6.0), egui::pos2(rect.left() + rect.width() * 0.3, rect.bottom() - 6.0));
    let body = egui::Rect::from_min_max(egui::pos2(side.right() + 7.0, rect.top() + 11.0), rect.max - vec2(7.0, 11.0));
    match id {
        "glass" => {
            theme::gradient_box(painter, rect, 9.0, Color32::from_rgb(28, 100, 94), Color32::from_rgb(92, 78, 170));
            let glass = |place: egui::Rect, round: f32, dark: bool| {
                let fill = if dark { Color32::from_black_alpha(120) } else { Color32::from_white_alpha(38) };
                painter.rect(place, round, fill, egui::Stroke::new(1.0, Color32::from_white_alpha(110)), egui::StrokeKind::Inside);
            };
            glass(side, 6.0, true);
            glass(egui::Rect::from_min_max(egui::pos2(body.left(), body.bottom() - 13.0), body.max), 7.0, false);
        }
        "usual" => {
            painter.rect_filled(rect, 9.0, grey(20));
            painter.rect_filled(side, 4.0, grey(42));
            painter.rect(body, 4.0, grey(32), egui::Stroke::new(1.0, theme::ACCENT()), egui::StrokeKind::Inside);
        }
        _ => {
            painter.rect_filled(rect, 9.0, grey(16));
            painter.rect_filled(side, 2.0, grey(30));
            painter.rect_filled(body, 2.0, grey(30));
        }
    }
}

fn theme_picture(painter: &egui::Painter, rect: egui::Rect, id: &str) {
    let (back, line, mine) = if id == "light" {
        (Color32::from_rgb(222, 218, 211), Color32::from_rgb(246, 243, 238), Color32::from_rgb(176, 182, 212))
    } else {
        (Color32::from_rgb(17, 16, 20), Color32::from_rgb(64, 62, 72), Color32::from_rgb(56, 72, 128))
    };
    painter.rect_filled(rect, 9.0, back);
    painter.rect_filled(egui::Rect::from_min_size(rect.min + vec2(9.0, 11.0), vec2(rect.width() * 0.52, 9.0)), 4.5, line);
    painter.rect_filled(egui::Rect::from_min_size(rect.min + vec2(9.0, 25.0), vec2(rect.width() * 0.36, 6.0)), 3.0, line.gamma_multiply(0.7));
    let size = vec2(rect.width() * 0.46, 13.0);
    painter.rect_filled(egui::Rect::from_min_size(rect.max - size - vec2(9.0, 9.0), size), 6.5, mine);
}

fn medals_picture(painter: &egui::Painter, rect: egui::Rect, id: &str) {
    painter.rect_filled(rect, 9.0, theme::DEEP());
    let y = rect.bottom() - 18.0;
    if id == "bar" {
        let bar = egui::Rect::from_center_size(egui::pos2(rect.center().x, y), vec2(rect.width() * 0.68, 21.0));
        painter.rect(bar, 10.5, theme::STRONG().gamma_multiply(0.10), egui::Stroke::new(1.0, theme::STRONG().gamma_multiply(0.35)), egui::StrokeKind::Inside);
    }
    let orange = Color32::from_rgb(217, 119, 87);
    for (side, round) in [(-1.0, 5.0), (0.0, 7.0), (1.0, 5.0)] {
        painter.circle_filled(egui::pos2(rect.center().x + side * rect.width() * 0.2, y), round, if side == 0.0 { orange } else { orange.gamma_multiply(0.7) });
    }
}

impl App {
    /// The settings: the tiles, or the subject opened.
    pub(super) fn settings_page(&mut self, ui: &mut egui::Ui) {
        // While they are open, a login finished in a panel shows by itself.
        if self.logins_read_at.is_none_or(|at| at.elapsed().as_secs() >= 15) {
            self.logins_read_at = Some(Instant::now());
            let atelier = self.atelier.clone();
            std::thread::spawn(move || atelier.refresh_logins());
        }
        // Looked for once, when the settings are first opened.
        if self.atelier.app_source().is_some() && self.atelier.app_update_state().is_null() {
            self.atelier.check_app_update();
        }
        let open = self.project_open.clone().and_then(|id| SUBJECTS.iter().find(|s| s.id == id));
        egui::ScrollArea::vertical().id_salt(("settings", open.map(|s| s.id))).auto_shrink([false, false]).show(ui, |ui| {
            let width = (ui.available_width() - 28.0).min(WIDEST);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - width) / 2.0).max(10.0));
                ui.vertical(|ui| {
                    ui.set_width(width);
                    match open {
                        None => self.tiles(ui),
                        Some(subject) => self.subject(ui, subject),
                    }
                });
            });
            ui.add_space(16.0);
        });
    }

    fn tiles(&mut self, ui: &mut egui::Ui) {
        pages::page_head(ui, "Paramètres", "Choisis un sujet : il s'ouvre en grand.");
        ui.add_space(8.0);
        let room = ui.available_width();
        let many = columns(room, 250.0, 3);
        let size = vec2((room - GAP * (many as f32 - 1.0)) / many as f32, 138.0);
        let rows = SUBJECTS.len().div_ceil(many) as f32;
        let (area, _) = ui.allocate_exact_size(vec2(room, rows * (size.y + GAP) - GAP), Sense::hover());
        for (at, subject) in SUBJECTS.iter().enumerate() {
            let rect = egui::Rect::from_min_size(area.min + vec2((at % many) as f32 * (size.x + GAP), (at / many) as f32 * (size.y + GAP)), size);
            let response = ui.interact(rect, ui.id().with(("subject", subject.id)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Réglages : {}", subject.name)));
            let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.16));
            let rect = rect.translate(vec2(0.0, -3.0 * lit));
            let painter = ui.painter();
            let round = theme::round(12.0);
            if lit > 0.0 && !theme::is_plain() {
                painter.add(egui::Shadow { offset: [0, 0], blur: (18.0 * lit) as u8, spread: 0, color: theme::ACCENT().gamma_multiply(0.22 * lit) }.as_shape(rect, round));
            }
            glass::slab(painter, rect, round, theme::mix(theme::CARD(), theme::HOVER(), 0.35 * lit), egui::Stroke::new(1.0, theme::mix(theme::EDGE(), theme::ACCENT(), 0.8 * lit)));
            let spot = egui::Rect::from_min_size(rect.min + vec2(17.0, 17.0), vec2(40.0, 40.0));
            let [from, to] = subject.colours.map(|(r, g, b)| Color32::from_rgb(r, g, b));
            theme::gradient_box(painter, spot, theme::round(8.0), from, to);
            if let Some(font) = theme::icon_font(18.0) {
                painter.text(spot.center(), egui::Align2::CENTER_CENTER, subject.glyph, font, Color32::WHITE);
            }
            let arrow = egui::pos2(rect.right() - 22.0 + 3.0 * lit, spot.center().y);
            painter.text(arrow, egui::Align2::CENTER_CENTER, "›", egui::FontId::proportional(20.0), theme::mix(theme::WEAK(), theme::ACCENT(), lit));
            painter.text(egui::pos2(rect.left() + 17.0, rect.top() + 82.0), egui::Align2::LEFT_CENTER, subject.name, theme::bold(16.0), theme::TEXT());
            let (words, colour) = self.summary(subject.id);
            let font = egui::FontId::proportional(12.5);
            let (words, _) = elide(ui, &words, &font, size.x - 34.0);
            ui.painter().text(egui::pos2(rect.left() + 17.0, rect.top() + 106.0), egui::Align2::LEFT_CENTER, words, font, colour);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.go(Tab::Settings, Some(subject.id.to_owned()));
            }
        }
    }

    /// How a subject stands, in a few words under its name.
    fn summary(&self, subject: &str) -> (String, Color32) {
        let settings = &self.state["settings"];
        let words = match subject {
            "look" => {
                let finish = theme::FINISHES.iter().find(|f| f.2 == self.finish()).map_or("", |f| f.1);
                let accent = theme::ACCENTS.iter().find(|a| a.id == theme::accent_id()).map_or("", |a| a.label);
                format!("{finish} · {} · {accent}", if theme::is_light() { "Clair" } else { "Sombre" })
            }
            "accounts" => {
                let logins = self.atelier.logins();
                let inside = logins.iter().filter(|(_, login)| login["connected"] == true).count();
                if logins.iter().any(|(_, login)| login.is_null()) { "Vérification…".to_owned() } else { format!("{inside} sur {} connecté{}", logins.len(), if inside > 1 { "s" } else { "" }) }
            }
            "agents" => format!("{} super agents au plus", settings["super_limit"].as_str().unwrap_or("2")),
            "sounds" => format!("Volume {} % · Icône {}", settings["sound_volume"].as_str().unwrap_or("100"), if settings["flash"] == "off" { "fixe" } else { "qui clignote" }),
            "skills" => "Ce que Claude et Antigravity savent faire".to_owned(),
            _ => match self.atelier.app_update_state()["step"].as_str() {
                Some("news") => return ("Une nouvelle version de l'Ai-telier".to_owned(), OK),
                Some("ready") => return ("Nouvelle version prête".to_owned(), OK),
                Some("installing") => return ("Mise à jour en cours…".to_owned(), theme::ACCENT()),
                _ => "Ai-telier · Claude Code · Antigravity".to_owned(),
            },
        };
        (words, theme::WEAK())
    }

    fn subject(&mut self, ui: &mut egui::Ui, subject: &Subject) {
        ui.horizontal(|ui| {
            if pages::chip(ui, "‹  Paramètres", false).on_hover_text("Retour (Échap, Alt+←)").clicked() {
                self.go(Tab::Settings, None);
            }
            ui.add_space(6.0);
            let (rect, _) = ui.allocate_exact_size(vec2(200.0, 30.0), Sense::hover());
            ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, subject.name, theme::bold(22.0), theme::TEXT());
        });
        ui.add_space(12.0);
        let panels: Vec<Panel> = match subject.id {
            "look" => {
                vec![Panel::Style, Panel::Theme, Panel::Accent, Panel::Medals, Panel::TextSize, Panel::Motion, Panel::Talks]
            }
            "accounts" => self.atelier.logins().into_iter().map(|(account, login)| Panel::Account(account, login)).chain([Panel::NewAccount]).collect(),
            "agents" => vec![Panel::Supers, Panel::Locals],
            "sounds" => vec![Panel::Sounds, Panel::Alerts],
            "skills" => vec![Panel::Skills],
            _ => vec![Panel::App, Panel::Claude, Panel::Antigravity],
        };
        in_columns(ui, panels.len(), |ui, at| panel(ui, |ui| self.settings_panel(ui, &panels[at])));
    }

    fn settings_panel(&mut self, ui: &mut egui::Ui, which: &Panel) {
        match which {
            Panel::Style => {
                title(ui, "Style", "");
                under(ui, "L'allure de toute l'app.");
                let hint = |finish: Finish| match finish {
                    Finish::Usual => "Comme l'Ai-telier a toujours été",
                    Finish::Glass => "Les commandes sont en verre : ce qui passe derrière se voit à travers, flou",
                    Finish::Plain => "Ni lueur, ni ombre, ni animation : l'app travaille le moins possible",
                };
                let options = theme::FINISHES.map(|(id, name, finish)| (id, name, hint(finish)));
                let value = theme::FINISHES.iter().find(|f| f.2 == self.finish()).map_or("usual", |f| f.0);
                if let Some(id) = previews(ui, &options, value, style_picture) {
                    self.setting("finish", id);
                }
            }
            Panel::Theme => {
                title(ui, "Thème", "");
                under(ui, "Sombre, ou clair et doux.");
                let value = self.state["settings"]["theme"].as_str().unwrap_or("dark").to_owned();
                if let Some(id) = previews(ui, &[("dark", "Sombre", ""), ("light", "Clair et doux", "")], &value, theme_picture) {
                    self.setting("theme", id);
                }
            }
            Panel::Accent => {
                title(ui, "Couleur principale", "");
                under(ui, "Celle des boutons et des lumières.");
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for accent in &theme::ACCENTS {
                        let chosen = theme::accent_id() == accent.id;
                        let (rect, response) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
                        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, chosen, format!("Couleur : {}", accent.label)));
                        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
                        let (main, neighbour) = theme::swatch(accent.id);
                        theme::gradient_box(ui.painter(), rect.shrink(5.0 - 2.0 * lit * !chosen as u8 as f32), 19.0, main, neighbour);
                        if chosen {
                            ui.painter().circle_stroke(rect.center(), 17.5, egui::Stroke::new(2.0, theme::TEXT()));
                        }
                        if response.on_hover_text(accent.label).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !chosen {
                            self.setting("accent", accent.id);
                        }
                    }
                });
            }
            Panel::Medals => {
                title(ui, "Roulette", "");
                under(ui, "Les icônes des sessions, et la discussion.");
                if let Some(id) = previews(ui, &[("free", "Comme avant", ""), ("bar", "Dans une barre", "")], if self.medals_in_bar() { "bar" } else { "free" }, medals_picture) {
                    self.setting("medals", id);
                }
                ui.add_space(4.0);
                // Nothing would be seen through controls that are not glass.
                let (glass, mut over) = (self.finish() == Finish::Glass, self.wants_overlap());
                let words = if glass { "Le petit bouton rond à droite des icônes fait la même chose" } else { "Seulement avec le style Verre : les autres ne laissent rien voir à travers" };
                over &= glass;
                if ui.add_enabled_ui(glass, |ui| switch(ui, &mut over, "Discussion derrière les commandes", words)).inner.changed() {
                    self.setting("overlap", if over { "on" } else { "off" });
                }
            }
            Panel::TextSize => {
                title(ui, "Taille du texte", "");
                under(ui, "Tout grandit avec lui. Ctrl et + ou - font la même chose.");
                ui.add_space(4.0);
                // Taken when let go: the slider would run from under the pointer.
                let id = egui::Id::new("text-size-held");
                let mut size = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(self.text_size() as f32);
                let slider = ui.add(egui::Slider::new(&mut size, 100.0..=200.0).step_by(10.0).fixed_decimals(0).suffix(" %"));
                slider.widget_info(|| egui::WidgetInfo::slider(true, size as f64, "Taille du texte"));
                if slider.dragged() {
                    ui.data_mut(|d| d.insert_temp(id, size));
                } else {
                    ui.data_mut(|d| d.remove::<f32>(id));
                }
                if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                    self.setting("text_size", &format!("{size:.0}"));
                }
                if self.text_size() as f32 / 100.0 > ui.ctx().zoom_factor() + 0.01 {
                    under(ui, &format!("Limité à {:.0} % dans une fenêtre de cette taille.", ui.ctx().zoom_factor() * 100.0));
                }
            }
            Panel::Motion => {
                title(ui, "Mouvement", "");
                under(ui, "Éteins ce qui te gêne.");
                let mut moving = self.state["settings"]["motion"] != "off";
                let still = self.finish() == Finish::Plain;
                let words = if still { "Toujours éteint avec le style Performance" } else { "De douces lueurs qui bougent derrière les pages" };
                if ui.add_enabled_ui(!still, |ui| switch(ui, &mut moving, "Fond animé", words)).inner.changed() {
                    self.setting("motion", if moving { "on" } else { "off" });
                }
                let mut shown = self.state["settings"]["progress"] != "off";
                if switch(ui, &mut shown, "Trait d'avancement", "Sur chaque session, il se remplit avec les étapes de l'agent").changed() {
                    self.setting("progress", if shown { "on" } else { "off" });
                }
            }
            Panel::Talks => {
                title(ui, "Discussions", "");
                under(ui, "Comment les sessions s'affichent.");
                let mut aesthetic = self.state["settings"]["aesthetic"] == "on";
                if switch(ui, &mut aesthetic, "Mode esthétique", "Un chat au lieu du terminal, qui tourne toujours derrière").changed() {
                    self.setting("aesthetic", if aesthetic { "on" } else { "off" });
                }
                if aesthetic {
                    let value = self.state["settings"]["aesthetic_for"].as_str().unwrap_or("both").to_owned();
                    if let Some(id) = segments(ui, "Pour", &value, &[("both", "Les deux"), ("claude", "Claude"), ("antigravity", "Antigravity")]) {
                        self.setting("aesthetic_for", id);
                    }
                }
                if let Some(id) = segments(ui, "Vue", if self.shows_roulette() { "roulette" } else { "grid" }, &[("roulette", "Roulette"), ("grid", "Grille")]) {
                    self.setting("layout", id);
                }
            }
            Panel::Account(account, login) => self.account_panel(ui, account, login),
            Panel::NewAccount => {
                title(ui, "Un autre compte", "");
                under(ui, "La connexion se fait sur la page du service : l'Ai-telier ne voit jamais ton mot de passe.");
                if wide_with(ui, icon::PERSON_ADD, "Ajouter un compte", Look::Plain) {
                    self.dialog = Dialog::AddAccount { name: String::new(), provider: "claude".to_owned() };
                }
            }
            Panel::Supers => self.supers_panel(ui),
            Panel::Locals => {
                title(ui, "Agents locaux", "Gratuits, sur ta carte graphique. Les tâches s'en servent d'elles-mêmes.");
                let efforts: Vec<(String, String)> = AGENT_EFFORTS.iter().map(|(k, l, m)| ((*k).to_owned(), format!("{l} ({m} min)"))).collect();
                let value = self.state["settings"]["agent_effort"].as_str().unwrap_or("medium").to_owned();
                labelled(ui, "Effort", |ui| {
                    if let Some(value) = pick(ui, "agent_effort", &value, &efforts) {
                        self.setting("agent_effort", &value);
                    }
                });
            }
            Panel::Sounds => {
                title(ui, "Sons", "");
                let playing = *self.playing.lock().unwrap();
                for (number, sound) in sounds::ORDER.iter().enumerate() {
                    let name = RichText::new(format!("{}. {}", number + 1, sound.name())).strong();
                    ui.horizontal(|ui| {
                        dot(ui, sound_colour(*sound));
                        ui.label(if playing == Some(*sound) { name.color(RUN) } else { name });
                    });
                    ui.add(egui::Label::new(RichText::new(sound.meaning()).color(theme::WEAK())).wrap());
                }
                ui.add_space(4.0);
                let width = ui.available_width();
                if ui.add_enabled_ui(playing.is_none(), |ui| icon_button(ui, Some(icon::PLAY), "Écouter les sons", Look::Plain, Some(width))).inner.clicked() {
                    self.play_all_sounds(ui.ctx());
                }
            }
            Panel::Alerts => self.alerts_panel(ui),
            Panel::Skills => {
                title(ui, "Skills", "");
                under(ui, "Ce que Claude et Antigravity savent faire en plus. Tu peux en éteindre, ou en copier vers Antigravity.");
                // Read from the disk: once in a while is enough.
                let id = egui::Id::new("skills-count");
                let now = ui.input(|i| i.time);
                let known = ui.data(|d| d.get_temp::<(f64, usize)>(id)).filter(|(at, _)| now - at < 1.0);
                let (_, count) = known.unwrap_or_else(|| {
                    let read = (now, self.atelier.skills().len());
                    ui.data_mut(|d| d.insert_temp(id, read));
                    read
                });
                if wide_with(ui, icon::LIBRARY, &format!("Skills de Claude et d'Antigravity ({count})"), Look::Plain) {
                    self.dialog = Dialog::Skills { list: self.atelier.skills(), said: String::new() };
                }
            }
            Panel::App => self.update_card(ui),
            Panel::Claude => {
                title(ui, "Claude Code", "");
                under(ui, "Le programme de Claude sur ce PC.");
                if update_part(ui, "Mettre à jour Claude Code", "Mise à jour de Claude Code…", &self.atelier.claude_update_state()) {
                    self.atelier.update_claude();
                }
            }
            Panel::Antigravity => {
                title(ui, "Antigravity", "");
                under(ui, "Le programme de Google sur ce PC.");
                if update_part(ui, "Mettre à jour Antigravity", "Mise à jour d'Antigravity…", &self.atelier.agy_update_state()) {
                    self.atelier.update_antigravity();
                }
            }
        }
    }

    fn account_panel(&mut self, ui: &mut egui::Ui, account: &Account, login: &Value) {
        title(ui, &account.name, "");
        if account.provider == "antigravity" {
            under(ui, "Un seul compte Google à la fois sur ce PC. Pour en changer : déconnecte-toi, puis reconnecte-toi avec l'autre.");
        } else if account.home.is_some() {
            ui.weak("Compte Claude");
        }
        match login["connected"].as_bool() {
            None => { ui.weak("Vérification…"); }
            Some(false) => { ui.weak("Pas connecté"); }
            Some(true) => {
                let email = login["email"].as_str().unwrap_or("");
                ui.add(egui::Label::new(RichText::new(if email.is_empty() { "Connecté".to_owned() } else { format!("Connecté : {email}") }).color(OK)).truncate());
            }
        }
        ui.add_space(2.0);
        if login["connected"] == true {
            if wide_with(ui, icon::SIGN_OUT, &format!("Se déconnecter de {}", account.name), Look::Plain) {
                let warning = if account.home.is_some() { String::new() } else if account.provider == "claude" {
                    " Claude Code sera déconnecté partout sur ce PC, aussi hors de l'Ai-telier.".to_owned()
                } else {
                    " Antigravity sera déconnecté partout sur ce PC, aussi hors de l'Ai-telier.".to_owned()
                };
                let ident = account.id.clone();
                self.dialog = Dialog::Confirm {
                    text: format!("Te déconnecter de {} ?{warning}", account.name),
                    yes: Box::new(move |atelier| atelier.logout(&ident).map_err(|p| p.to_string())),
                };
            }
        } else if login["connected"] == false && wide_with(ui, icon::SIGN_IN, &format!("Se connecter à {}", account.name), Look::Main) {
            self.sign_in(&account.id);
        }
        if account.home.is_some() && wide_with(ui, icon::DELETE, &format!("Retirer {}", account.name), Look::Danger) {
            let (ident, name) = (account.id.clone(), account.name.clone());
            self.dialog = Dialog::Confirm {
                text: format!("Retirer le compte « {name} » et son dossier de connexion ?"),
                yes: Box::new(move |atelier| atelier.remove_account(&ident).map_err(|p| p.to_string())),
            };
        }
    }

    fn supers_panel(&mut self, ui: &mut egui::Ui) {
        let settings = self.state["settings"].clone();
        title(ui, "Super agents", "Une IA seule sur une grosse tâche, dans sa propre branche, qui demande au chef ce qu'elle ne peut pas faire seule. Elle peut lancer des sub agents, qui eux ne lancent personne. Antigravity par défaut (le calcul se fait chez Google), ou un de tes comptes Claude (sur ton forfait Claude).");
        let engine = self.atelier.super_account();
        labelled(ui, "IA", |ui| {
            if let Some(value) = pick(ui, "super_account", &engine, &self.account_options()) {
                self.setting("super_account", &value);
            }
        });
        if engine == "antigravity" {
            self.agy_pickers(ui, &settings, "super");
        }
        let limits: Vec<(String, String)> = SUPER_LIMITS.iter().map(|limit| (limit.to_string(), limit.to_string())).collect();
        labelled(ui, "Au plus", |ui| {
            if let Some(value) = pick(ui, "super_limit", settings["super_limit"].as_str().unwrap_or("2"), &limits) {
                self.setting("super_limit", &value);
            }
        });
        ui.horizontal(|ui| {
            ui.weak(format!("En cours : {} / {}", self.atelier.supers_running(), self.atelier.super_limit()));
            if ui.button("Leurs demandes").on_hover_text("Ce qu'ils ont demandé à leur chef, et ce que tu autorises pour de bon").clicked() {
                self.dialog = Dialog::Requests;
            }
        });
        let named = |id: &str| self.state["terminals"].as_array().and_then(|all| all.iter().find(|v| v["id"] == id)?["title"].as_str().map(str::to_owned));
        let chiefs: Vec<(String, String)> = self.atelier.chief_candidates().iter().map(|t| (t.id.clone(), named(&t.id).unwrap_or_else(|| t.spec.title.clone()))).collect();
        if chiefs.is_empty() {
            ui.colored_label(WAIT, "Pas de chef : ouvre une session libre (Claude ou Antigravity)");
        } else {
            let current = self.state["chief_id"].as_str().unwrap_or("").to_owned();
            labelled(ui, "Chef", |ui| {
                if let Some(id) = pick(ui, "chief", &current, &chiefs) {
                    self.atelier.choose_chief(&id);
                    self.read_state();
                }
            });
        }
    }

    fn alerts_panel(&mut self, ui: &mut egui::Ui) {
        title(ui, "Alertes", "");
        under(ui, "Quand une session a fini ou t'attend.");
        let mut volume: f32 = self.state["settings"]["sound_volume"].as_str().and_then(|v| v.parse().ok()).unwrap_or(100.0);
        ui.add_space(4.0);
        let slider = labelled(ui, "Volume", |ui| {
            ui.add(egui::Slider::new(&mut volume, 0.0..=100.0).step_by(5.0).fixed_decimals(0).suffix(" %"))
        });
        if slider.changed() {
            let value = (volume.round() as u8).to_string();
            self.setting("sound_volume", &value);
            self.state["settings"]["sound_volume"] = Value::String(value);
        }
        // Hear it when letting go, not at each step of the way.
        if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
            self.atelier.play_sound(Sound::Done);
        }
        let mut flashing = self.state["settings"]["flash"] != "off";
        if switch(ui, &mut flashing, "Icône qui clignote", "Dans la barre de Windows. Sans ça, il reste le son et le nombre dans le titre.").changed() {
            let value = if flashing { "on" } else { "off" };
            self.setting("flash", value);
            self.state["settings"]["flash"] = Value::String(value.to_owned());
            if !flashing {
                // One already flashing stops at once.
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Reset));
            }
        }
    }

    /// A project's kind, and its Rojo server when it is a Roblox game, on one line of its page.
    pub(super) fn project_panels(&mut self, ui: &mut egui::Ui, name: &str, path: &str, roblox: bool) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
        glass::slab(ui.painter(), rect, theme::round(10.0), theme::CARD(), egui::Stroke::new(1.0, theme::EDGE()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(16.0, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            // The whole of its words and its knob turn it.
            let words = ui.painter().layout_no_wrap("Jeu Roblox".to_owned(), egui::FontId::proportional(14.0), theme::TEXT());
            let (place, response) = ui.allocate_exact_size(vec2(words.size().x + 48.0, 32.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, roblox, "C'est un jeu Roblox"));
            let along = ui.ctx().animate_bool_with_time(response.id.with("on"), roblox, theme::lasts(0.16));
            ui.painter().galley(egui::pos2(place.left(), place.center().y - words.size().y / 2.0), words, theme::TEXT());
            knob(ui.painter(), egui::Rect::from_center_size(egui::pos2(place.right() - 18.0, place.center().y), vec2(36.0, 20.0)), along, true);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Fait apparaître Rojo et Studio").clicked() {
                if let Err(problem) = self.atelier.set_project_roblox(name, !roblox) {
                    self.notice = problem.to_string();
                }
                self.project_views_read = None;
                self.rojo_read = None;
                self.read_state();
            }
            if !roblox {
                return;
            }
            let (rule, _) = ui.allocate_exact_size(vec2(9.0, 24.0), Sense::hover());
            ui.painter().vline(rule.center().x, rule.y_range(), egui::Stroke::new(1.0, theme::HELD()));
            let rojo = self.rojo_of(ui.ctx(), name);
            rojo_light(ui, &rojo);
            ui.label(RichText::new("Serveur Rojo").size(14.0).color(theme::TEXT()));
            let ready = std::path::Path::new(path).join("default.project.json").is_file();
            let (words, more) = match &rojo {
                Rojo::Off if !ready => ("arrêté, il manque default.project.json".to_owned(), "Rojo a besoin du fichier default.project.json dans le dossier du projet pour démarrer.".to_owned()),
                Rojo::Off => ("arrêté".to_owned(), "Studio ne reçoit pas les fichiers du projet.".to_owned()),
                Rojo::On => ("en marche".to_owned(), "Dans Studio : Plugins, Rojo, puis Connect.".to_owned()),
                Rojo::Elsewhere(other) => (elsewhere(other), String::new()),
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                match rojo {
                    Rojo::Off => {
                        if sized_button(ui, Some(icon::PLAY), "Lancer Rojo", Look::Main, None, 30.0).clicked() {
                            self.turn_rojo(ui.ctx(), name, true);
                        }
                    }
                    Rojo::On => {
                        if sized_button(ui, Some(icon::STOP), "Arrêter Rojo", Look::Danger, None, 30.0).clicked() {
                            self.turn_rojo(ui.ctx(), name, false);
                        }
                    }
                    Rojo::Elsewhere(_) => {}
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let label = ui.add(egui::Label::new(RichText::new(words).size(12.5).color(theme::WEAK())).truncate());
                    if !more.is_empty() {
                        label.on_hover_text(more);
                    }
                });
            });
        });
    }

    /// Rojo under the project's name, in the side bar: one click starts or stops it.
    pub(super) fn rojo_line(&mut self, ui: &mut egui::Ui) {
        let name = self.current_project();
        if !self.is_roblox(&name) {
            return;
        }
        let rojo = self.rojo_of(ui.ctx(), &name);
        let (words, label, glyph, hint) = match &rojo {
            Rojo::Off => ("Lancer Rojo".to_owned(), "Lancer le serveur Rojo", icon::PLAY, "Envoie les fichiers du projet à Roblox Studio".to_owned()),
            Rojo::On => ("Rojo en marche".to_owned(), "Arrêter le serveur Rojo", icon::STOP, "Un clic l'arrête. Dans Studio : Plugins, Rojo, puis Connect".to_owned()),
            Rojo::Elsewhere(other) => ("Rojo tourne ailleurs".to_owned(), "Rojo tourne ailleurs", ' ', elsewhere(other)),
        };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
        let painter = ui.painter();
        if lit > 0.0 {
            painter.rect_filled(rect, theme::round(7.0), theme::IDLE().gamma_multiply(lit));
        }
        light(painter, egui::pos2(rect.left() + 22.0, rect.center().y), &rojo);
        painter.text(egui::pos2(rect.left() + 44.0, rect.center().y), egui::Align2::LEFT_CENTER, words, egui::FontId::proportional(13.0), theme::TEXT());
        if let Some(font) = theme::icon_font(11.0) {
            painter.text(egui::pos2(rect.right() - 14.0, rect.center().y), egui::Align2::CENTER_CENTER, glyph, font, theme::mix(theme::WEAK(), theme::ACCENT(), lit));
        }
        if response.on_hover_text(hint).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            match rojo {
                Rojo::Off => self.turn_rojo(ui.ctx(), &name, true),
                Rojo::On => self.turn_rojo(ui.ctx(), &name, false),
                Rojo::Elsewhere(_) => {}
            }
        }
    }

    pub(super) fn is_roblox(&self, name: &str) -> bool {
        self.state["project_list"].as_array().is_some_and(|all| all.iter().any(|p| p["name"] == name && p["roblox"] == true))
    }

    /// Where Rojo stands for a project. Asked beside the window, never by it: it can take a second.
    fn rojo_of(&mut self, ctx: &egui::Context, name: &str) -> Rojo {
        // Ours is known at once.
        if self.atelier.projects.rojo_ours(name) {
            return Rojo::On;
        }
        // Started here and gone without being asked to: said, with its last words.
        if let Some(last) = self.atelier.projects.rojo_gone(name) {
            self.notice = if last.is_empty() { "Rojo s'est arrêté tout seul.".to_owned() } else { format!("Rojo s'est arrêté tout seul : {last}") };
        }
        if let Some(other) = self.atelier.projects.rojo_serving() {
            return Rojo::Elsewhere(Some(other));
        }
        if self.rojo_read.is_none_or(|at| at.elapsed().as_secs() >= 3) && !self.rojo_reading.swap(true, Ordering::SeqCst) {
            self.rojo_read = Some(Instant::now());
            let (atelier, answers, reading, ctx, name) = (self.atelier.clone(), self.rojo_answers.clone(), self.rojo_reading.clone(), ctx.clone(), name.to_owned());
            std::thread::spawn(move || {
                let now = atelier.projects.rojo_running(&name) && !atelier.projects.rojo_ours(&name);
                reading.store(false, Ordering::SeqCst);
                if answers.swap(now, Ordering::SeqCst) != now {
                    ctx.request_repaint();
                }
            });
        }
        if self.rojo_answers.load(Ordering::SeqCst) { Rojo::Elsewhere(None) } else { Rojo::Off }
    }

    fn turn_rojo(&mut self, ctx: &egui::Context, name: &str, on: bool) {
        if on {
            if let Err(problem) = self.atelier.start_rojo(name) {
                self.notice = problem.to_string();
            }
        } else {
            self.atelier.projects.stop_rojo(name);
            self.rojo_answers.store(false, Ordering::SeqCst);
        }
        self.rojo_read = None;
        self.links_read_at = None;
        self.project_read = Instant::now() - std::time::Duration::from_secs(60);
        ctx.request_repaint_after(std::time::Duration::from_millis(1200));
    }
}

/// Where Rojo stands for a project: off, started here, or started for another
/// project (its name) or out of the Ai-telier.
enum Rojo {
    Off,
    On,
    Elsewhere(Option<String>),
}

fn elsewhere(other: &Option<String>) -> String {
    match other {
        Some(name) => format!("Rojo sert déjà le projet {name} : arrête-le là-bas d'abord."),
        None => "Rojo a été lancé hors de l'Ai-telier : arrête-le là où il tourne.".to_owned(),
    }
}

/// Green with a halo when it runs, grey when it does not.
fn light(painter: &egui::Painter, middle: egui::Pos2, rojo: &Rojo) {
    let colour = match rojo { Rojo::Off => OFF, Rojo::On => OK, Rojo::Elsewhere(_) => WAIT };
    if matches!(rojo, Rojo::On) {
        painter.circle_filled(middle, 8.0, colour.gamma_multiply(0.22));
    }
    painter.circle_filled(middle, 4.0, colour);
}

fn rojo_light(ui: &mut egui::Ui, rojo: &Rojo) {
    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 30.0), Sense::hover());
    light(ui.painter(), rect.center(), rojo);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_columns_follow_the_room() {
        assert_eq!([200.0, 640.0, 660.0, 1000.0, 4000.0].map(|room| columns(room, COLUMN, 3)), [1, 1, 2, 3, 3]);
    }
}
