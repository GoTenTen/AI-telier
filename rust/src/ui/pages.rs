//! The side bar's places, and the pages that take the middle of the window:
//! the projects, sorted in categories, and the library of 3D models.

use std::collections::HashMap;

use super::sign::Sign;
use super::*;

/// The places of the side bar, in order: the page, its name, its icon, and the
/// small heading over it, if one starts there.
const PLACES: [(Tab, &str, char, Option<&str>); 7] = [
    (Tab::Home, "Accueil", icon::HOME, None),
    (Tab::Work, "Travail", icon::TASK, None),
    (Tab::Projects, "Mes projets", icon::FOLDER, None),
    (Tab::Models, "Modèles 3D", icon::CUBE, None),
    (Tab::Links, "Connexions", icon::LINK, Some("")),
    (Tab::Model, "Modèle local", icon::ROBOT, None),
    (Tab::Settings, "Paramètres", icon::SETTINGS, None),
];

/// Where the quick search leads.
#[derive(Clone)]
pub(super) enum Found {
    Page(Tab),
    Project(String),
    Task(Value),
    Model(String, String),
}

/// How the library of models is read and shown.
#[derive(Default)]
pub(super) struct Library {
    /// Every project's models, as last read in the background, and their pictures.
    shared: Arc<Mutex<Shelf>>,
    reading: Arc<AtomicBool>,
    read_at: Option<Instant>,
    /// All projects' models, or the chosen project's.
    pub all: bool,
    pub search: String,
    pub by_name: bool,
    /// The model shown on the right: its project and name.
    pub chosen: Option<(String, String)>,
    pictures: HashMap<String, (f64, egui::TextureHandle)>,
}

#[derive(Default)]
struct Shelf {
    models: Vec<Value>,
    /// The pictures read from their files: path → (updated, width, height, pixels).
    pictures: HashMap<String, (f64, u32, u32, Vec<u8>)>,
}

impl Library {
    /// Reads every project's models again, at most every 3 seconds, out of the frame.
    fn read(&mut self, atelier: &Arc<Atelier>, ctx: &egui::Context) {
        if self.read_at.is_some_and(|at| at.elapsed().as_secs() < 3) || self.reading.swap(true, Ordering::SeqCst) {
            return;
        }
        self.read_at = Some(Instant::now());
        let (atelier, shared, reading, ctx) = (atelier.clone(), self.shared.clone(), self.reading.clone(), ctx.clone());
        std::thread::spawn(move || {
            let models = atelier.models(None).map(|v| v["models"].as_array().cloned().unwrap_or_default()).unwrap_or_default();
            let known: HashMap<String, f64> = shared.lock().unwrap().pictures.iter().map(|(k, v)| (k.clone(), v.0)).collect();
            let mut fresh = Vec::new();
            for model in &models {
                let (Some(path), updated) = (model["preview"].as_str(), model["updated"].as_f64().unwrap_or(0.0)) else { continue };
                if known.get(path) == Some(&updated) {
                    continue;
                }
                if let Some((width, height, pixels)) = std::fs::read(path).ok().and_then(|bytes| crate::blender::rgba(&bytes).ok()) {
                    fresh.push((path.to_owned(), (updated, width, height, pixels)));
                }
            }
            {
                let mut shelf = shared.lock().unwrap();
                shelf.models = models;
                shelf.pictures.extend(fresh);
            }
            reading.store(false, Ordering::SeqCst);
            ctx.request_repaint();
        });
    }

    fn models(&self) -> Vec<Value> {
        self.shared.lock().unwrap().models.clone()
    }

    /// A model's picture, ready to draw once read.
    fn picture(&mut self, ctx: &egui::Context, model: &Value) -> Option<egui::TextureHandle> {
        let path = model["preview"].as_str()?;
        let updated = model["updated"].as_f64().unwrap_or(0.0);
        if let Some((at, texture)) = self.pictures.get(path)
            && *at == updated {
            return Some(texture.clone());
        }
        let shelf = self.shared.lock().unwrap();
        let (at, width, height, pixels) = shelf.pictures.get(path)?;
        let image = egui::ColorImage::from_rgba_unmultiplied([*width as usize, *height as usize], pixels);
        let texture = ctx.load_texture(format!("model:{path}"), image, egui::TextureOptions::LINEAR);
        self.pictures.insert(path.to_owned(), (*at, texture.clone()));
        Some(texture)
    }
}

/// The colour of a name's badge: always the same for the same name.
pub(super) fn badge_colour(name: &str) -> Color32 {
    const COLOURS: [(u8, u8, u8); 6] = [(59, 74, 138), (90, 59, 110), (47, 90, 82), (110, 72, 44), (44, 84, 112), (98, 52, 70)];
    let sum: u32 = name.chars().map(|c| c as u32).sum();
    let (r, g, b) = COLOURS[sum as usize % COLOURS.len()];
    Color32::from_rgb(r, g, b)
}

/// A square with a name's first letter.
fn badge(painter: &egui::Painter, rect: egui::Rect, name: &str) {
    painter.rect_filled(rect, 6.0, badge_colour(name));
    let letter = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, letter, theme::bold(rect.height() * 0.55), Color32::WHITE);
}

/// A page's title and what it is for, painted: the side bar has the same words.
pub(super) fn page_head(ui: &mut egui::Ui, title: &str, words: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(520.0), 46.0), Sense::hover());
    ui.painter().text(rect.left_top(), egui::Align2::LEFT_TOP, title, theme::bold(22.0), theme::TEXT());
    ui.painter().text(rect.left_top() + vec2(0.0, 30.0), egui::Align2::LEFT_TOP, words, egui::FontId::proportional(12.5), theme::WEAK());
}

/// A small rounded choice, lit when chosen.
pub(super) fn chip(ui: &mut egui::Ui, label: &str, chosen: bool) -> egui::Response {
    chip_with(ui, None, label, chosen)
}

/// The same, with an icon before its words.
pub(super) fn chip_with(ui: &mut egui::Ui, icon: Option<char>, label: &str, chosen: bool) -> egui::Response {
    let font = egui::FontId::proportional(12.5);
    let icon = icon.and_then(|icon| theme::icon_font(13.0).map(|font| (icon, font)));
    let lead = if icon.is_some() { 20.0 } else { 0.0 };
    let width = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), theme::TEXT()).size().x + 22.0 + lead;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, chosen, label));
    let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
    if chosen {
        theme::neon_box(ui.painter(), rect, 13.0, lit * 0.6, 0.85, 0.0);
    } else {
        theme::button_box(ui.painter(), rect, 13.0, lit, response.is_pointer_button_down_on());
    }
    let ink = if chosen { theme::NEON_INK() } else { theme::TEXT() };
    if let Some((icon, font)) = icon {
        ui.painter().text(egui::pos2(rect.left() + 18.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, font, theme::ACCENT());
    }
    ui.painter().text(egui::pos2(rect.left() + 11.0 + lead, rect.center().y), egui::Align2::LEFT_CENTER, label, font, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A small grey box of information.
pub(super) fn fact(ui: &mut egui::Ui, text: &str) {
    // Measured first: a row of them goes to the line as a whole box, never past the edge.
    let font = egui::FontId::proportional(11.5);
    let (shown, _) = elide(ui, text, &font, ui.max_rect().width() - 12.0);
    let galley = ui.painter().layout_no_wrap(shown, font, theme::WEAK());
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(12.0, 6.0), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text));
    ui.painter().rect_filled(rect, 5.0, theme::IDLE());
    ui.painter().galley(rect.min + vec2(6.0, 3.0), galley, theme::WEAK());
}

/// A section's heading in a page, painted, with what it holds under it.
pub(super) fn section(ui: &mut egui::Ui, title: &str, words: &str) {
    let height = if words.is_empty() { 24.0 } else { 40.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().text(rect.left_top(), egui::Align2::LEFT_TOP, title, theme::bold(15.0), theme::TEXT());
    if !words.is_empty() {
        ui.painter().text(rect.left_top() + vec2(0.0, 21.0), egui::Align2::LEFT_TOP, words, egui::FontId::proportional(12.0), theme::WEAK());
    }
}

/// "14 nov.", or the hour for today.
pub(super) fn day_of(seconds: f64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let ago = (now - seconds).max(0.0);
    if ago < 60.0 {
        return "à l'instant".to_owned();
    }
    if ago < 3600.0 {
        return format!("il y a {} min", (ago / 60.0) as u64);
    }
    if ago < 86400.0 {
        return format!("il y a {} h", (ago / 3600.0) as u64);
    }
    format!("il y a {} j", (ago / 86400.0) as u64)
}

/// Opens a folder in the Explorer, for the player.
pub(super) fn open_folder(path: &str) {
    let _ = std::process::Command::new("explorer").arg(path.replace('/', "\\")).spawn();
}

impl App {
    /// Goes to a page, remembering the one left, to come back to.
    pub(super) fn go(&mut self, tab: Tab, project: Option<String>) {
        let here = (self.tab, self.project_open.clone());
        if here == (tab, project.clone()) {
            return;
        }
        self.history.push(here);
        if self.history.len() > 30 {
            self.history.remove(0);
        }
        self.tab = tab;
        self.project_open = project;
        self.page_since = Instant::now();
        self.logins_read_at = None;
        self.keep_page();
    }

    /// The page in the settings, to open there next time.
    fn keep_page(&mut self) {
        if self.probe.is_some() {
            return;
        }
        let page = match self.tab {
            Tab::Home => "home",
            Tab::Work => "work",
            Tab::Projects => "projects",
            Tab::Models => "models",
            Tab::Links => "connections",
            Tab::Model => "model",
            Tab::Settings => "settings",
            Tab::Usage => "usage",
        };
        let _ = self.atelier.change_setting("page", page);
        let _ = self.atelier.change_setting("page_project", self.project_open.as_deref().filter(|_| self.tab == Tab::Projects).unwrap_or(""));
    }

    /// Back to the page before.
    pub(super) fn back(&mut self) {
        if let Some((tab, project)) = self.history.pop() {
            self.tab = tab;
            self.project_open = project;
            self.page_since = Instant::now();
        } else if self.project_open.is_some() {
            self.project_open = None;
            self.page_since = Instant::now();
        }
        self.keep_page();
    }

    /// The keys that move around: back, a new task.
    pub(super) fn keys(&mut self, ctx: &egui::Context) {
        if !matches!(self.dialog, Dialog::None) {
            return;
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        // Ctrl+K: the quick search, unless a session has the keyboard (the key is its own there).
        let in_session = self.tab == Tab::Work && self.focused.is_some();
        if !in_session && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
            self.dialog = Dialog::Search { text: String::new(), chosen: 0 };
            return;
        }
        let (back, escape, new_task) = ctx.input(|i| (
            i.pointer.button_pressed(egui::PointerButton::Extra1) || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft)),
            i.key_pressed(egui::Key::Escape),
            i.modifiers.command && i.key_pressed(egui::Key::N),
        ));
        // Escape leaves a project's page; in a session, it is the session's.
        if back || (escape && !typing && self.project_open.is_some() && matches!(self.tab, Tab::Projects | Tab::Settings)) {
            self.back();
        } else if escape && !typing && self.tab == Tab::Usage {
            self.leave_usage();
        }
        // Not over a session: the keys are its own there.
        if new_task && self.tab != Tab::Work && !typing {
            self.dialog = Dialog::NewTask { project: self.current_project(), account: self.chosen_account(), task: String::new(), images: Vec::new() };
        }
    }

    /// The project in use, and a list to choose another.
    pub(super) fn project_switch(&mut self, ui: &mut egui::Ui) {
        let current = self.current_project();
        let projects = self.state["project_list"].as_array().cloned().unwrap_or_default();
        let category = projects.iter().find(|p| p["name"] == current.as_str()).and_then(|p| p["category"].as_str()).unwrap_or("").to_owned();
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
        let label = if current.is_empty() { "Aucun projet".to_owned() } else { current.clone() };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Projet : {label}")));
        let painter = ui.painter();
        // Flat in its block: only the pointer lights it.
        if response.hovered() {
            painter.rect_filled(rect, theme::round(7.0), theme::IDLE());
        }
        let square = egui::Rect::from_center_size(egui::pos2(rect.left() + 22.0, rect.center().y), vec2(26.0, 26.0));
        badge(painter, square, if current.is_empty() { "?" } else { &current });
        let room = rect.width() - 74.0;
        let (name, _) = elide(ui, &label, &theme::bold(14.0), room);
        painter.text(egui::pos2(rect.left() + 44.0, rect.center().y - 8.0), egui::Align2::LEFT_CENTER, name, theme::bold(14.0), theme::TEXT());
        let under = if category.is_empty() { "Choisir un projet".to_owned() } else if self.is_roblox(&current) { "Jeu Roblox".to_owned() } else { category };
        painter.text(egui::pos2(rect.left() + 44.0, rect.center().y + 9.0), egui::Align2::LEFT_CENTER, under, egui::FontId::proportional(11.5), theme::WEAK());
        painter.text(egui::pos2(rect.right() - 14.0, rect.center().y), egui::Align2::CENTER_CENTER, "▾", egui::FontId::proportional(13.0), theme::WEAK());
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        egui::Popup::menu(&response).width(rect.width()).show(|ui| {
            let categories: Vec<String> = self.state["categories"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(str::to_owned)).collect();
            for category in &categories {
                let inside: Vec<&Value> = projects.iter().filter(|p| p["category"] == category.as_str()).collect();
                if inside.is_empty() {
                    continue;
                }
                ui.label(RichText::new(category).small().color(theme::WEAK()));
                for project in inside {
                    let name = project["name"].as_str().unwrap_or("");
                    if ui.add(egui::Button::selectable(name == current, name).truncate()).clicked() && name != current {
                        self.setting("project", name);
                        self.project_read = Instant::now() - std::time::Duration::from_secs(60);
                    }
                }
            }
            ui.separator();
            if push(ui, "Tous mes projets…").clicked() {
                self.go(Tab::Projects, None);
            }
            if !current.is_empty() && push(ui, format!("Discussions de {current}…")).clicked() {
                self.go(Tab::Projects, Some(current.clone()));
            }
        });
    }

    /// The line that opens the quick search.
    pub(super) fn search_line(&mut self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Rechercher"));
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(rect, theme::round(7.0), theme::IDLE());
        }
        if let Some(font) = theme::icon_font(12.0) {
            painter.text(egui::pos2(rect.left() + 14.0, rect.center().y), egui::Align2::CENTER_CENTER, icon::SEARCH, font, theme::WEAK());
        }
        painter.text(egui::pos2(rect.left() + 28.0, rect.center().y), egui::Align2::LEFT_CENTER, "Rechercher…", egui::FontId::proportional(12.5), theme::WEAK());
        painter.text(egui::pos2(rect.right() - 10.0, rect.center().y), egui::Align2::RIGHT_CENTER, "Ctrl+K", egui::FontId::proportional(11.0), theme::WEAK());
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Un projet, une discussion, un modèle ou une page").clicked() {
            self.dialog = Dialog::Search { text: String::new(), chosen: 0 };
        }
    }

    /// The quick search: what matches the letters typed, the arrows to choose,
    /// Enter to go. True once it has gone somewhere.
    pub(super) fn search_dialog(&mut self, ui: &mut egui::Ui, text: &mut String, chosen: &mut usize) -> bool {
        ui.set_width(520.0);
        let field = ui.add(theme::field(egui::TextEdit::singleline(text).hint_text("Un projet, une discussion, un modèle, une page…")
            .desired_width(f32::INFINITY).font(egui::FontId::proportional(16.0))));
        field.request_focus();
        let found = self.found(text);
        let (down, up, enter) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                                                  i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.key_pressed(egui::Key::Enter)));
        if field.changed() {
            *chosen = 0;
        }
        if down && !found.is_empty() {
            *chosen = (*chosen + 1) % found.len();
        }
        if up && !found.is_empty() {
            *chosen = (*chosen + found.len() - 1) % found.len();
        }
        ui.add_space(6.0);
        let mut gone = None;
        if found.is_empty() {
            ui.label(RichText::new("Rien ne correspond.").color(theme::WEAK()));
        }
        for (at, (kind, title, under, to)) in found.iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Aller à : {title}")));
            if response.hovered() {
                *chosen = at;
            }
            if at == *chosen {
                ui.painter().rect_filled(rect, 7.0, theme::ACCENT().gamma_multiply(0.2));
            }
            let (title_shown, _) = elide(ui, title, &theme::bold(14.0), rect.width() - 110.0);
            let (under_shown, _) = elide(ui, under, &egui::FontId::proportional(11.5), rect.width() - 110.0);
            let painter = ui.painter();
            painter.text(egui::pos2(rect.left() + 10.0, rect.top() + 13.0), egui::Align2::LEFT_CENTER, title_shown, theme::bold(14.0), theme::TEXT());
            painter.text(egui::pos2(rect.left() + 10.0, rect.top() + 29.0), egui::Align2::LEFT_CENTER, under_shown, egui::FontId::proportional(11.5), theme::WEAK());
            painter.text(egui::pos2(rect.right() - 10.0, rect.center().y), egui::Align2::RIGHT_CENTER, *kind, egui::FontId::proportional(11.5), theme::WEAK());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                gone = Some(to.clone());
            }
        }
        if enter && gone.is_none() {
            gone = found.get(*chosen).map(|f| f.3.clone());
        }
        ui.add_space(4.0);
        ui.label(RichText::new("↑ ↓ pour choisir · Entrée pour y aller · Échap pour fermer").small().color(theme::WEAK()));
        match gone {
            Some(to) => {
                self.go_to(to);
                true
            }
            None => false,
        }
    }

    /// What the quick search finds for the letters typed: pages, projects, discussions, models.
    fn found(&self, text: &str) -> Vec<(&'static str, String, String, Found)> {
        let plain = |t: &str| t.to_lowercase().replace(['é', 'è', 'ê', 'ë'], "e").replace(['à', 'â'], "a")
            .replace(['î', 'ï'], "i").replace(['ô', 'ö'], "o").replace(['ù', 'û', 'ü'], "u").replace('ç', "c");
        let wanted = plain(text.trim());
        let fits = |title: &str, under: &str| wanted.is_empty() || plain(title).contains(&wanted) || plain(under).contains(&wanted);
        let mut found = Vec::new();
        for (tab, label) in PLACES.iter().map(|place| (place.0, place.1)).chain([(Tab::Usage, "Consommation")]) {
            if !wanted.is_empty() && fits(label, "") {
                found.push(("Page", label.to_owned(), "Dans la barre".to_owned(), Found::Page(tab)));
            }
        }
        for project in self.state["project_list"].as_array().into_iter().flatten() {
            let name = project["name"].as_str().unwrap_or("");
            let under = format!("{} · {}", project["category"].as_str().unwrap_or(""), project["path"].as_str().unwrap_or(""));
            if fits(name, &under) {
                found.push(("Projet", name.to_owned(), under, Found::Project(name.to_owned())));
            }
        }
        let mut tasks: Vec<&Value> = self.state["tasks"].as_array().into_iter().flatten().collect();
        tasks.sort_by(|a, b| b["created"].as_f64().unwrap_or(0.0).total_cmp(&a["created"].as_f64().unwrap_or(0.0)));
        for task in tasks {
            let title = task["title"].as_str().unwrap_or("");
            let under = format!("{} · {}", task["project"].as_str().unwrap_or(""), if task["running"] == true { "ouverte" } else if put_away(task) { "terminée" } else { "en pause" });
            if fits(title, task["task"].as_str().unwrap_or("")) {
                found.push(("Discussion", title.to_owned(), under, Found::Task(task.clone())));
            }
        }
        for model in self.library.models() {
            let title = model["title"].as_str().unwrap_or("").to_owned();
            if !wanted.is_empty() && fits(&title, model["name"].as_str().unwrap_or("")) {
                let project = model["project"].as_str().unwrap_or("").to_owned();
                found.push(("Modèle 3D", title, project.clone(), Found::Model(project, model["name"].as_str().unwrap_or("").to_owned())));
            }
        }
        found.truncate(9);
        found
    }

    fn go_to(&mut self, to: Found) {
        match to {
            Found::Page(tab) => self.go(tab, None),
            Found::Project(name) => self.go(Tab::Projects, Some(name)),
            Found::Task(task) => self.open_task(&task),
            Found::Model(project, name) => {
                self.library.all = project != self.current_project();
                self.library.search.clear();
                self.library.chosen = Some((project, name));
                self.go(Tab::Models, None);
            }
        }
    }

    /// Those places of the side bar, one under the other.
    pub(super) fn nav(&mut self, ui: &mut egui::Ui, places: std::ops::Range<usize>) {
        let waiting = self.waiting.len();
        let sessions = self.state["terminals"].as_array().map_or(0, |t| t.iter().filter(|t| t["kind"] != "login").count())
            + self.state["agents"].as_array().map_or(0, |a| a.iter().filter(|a| a["status"] == "running" || a["status"] == "queued").count());
        let current = self.current_project();
        let models = self.library.models().iter().filter(|m| m["project"] == current.as_str()).count();
        for (tab, label, glyph, heading) in PLACES[places].iter().copied() {
            if heading.is_some() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 11.0), Sense::hover());
                ui.painter().hline(rect.x_range().shrink(10.0), rect.center().y, egui::Stroke::new(1.0, theme::EDGE()));
            }
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::click());
            let chosen = self.tab == tab;
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, chosen, label));
            let painter = ui.painter();
            let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), chosen, theme::lasts(0.18));
            if lit > 0.0 {
                theme::gradient_box(painter, rect, theme::round(7.0), theme::ACCENT().gamma_multiply(0.30 * lit), theme::ACCENT().gamma_multiply(0.06 * lit));
                let bar = egui::Rect::from_center_size(egui::pos2(rect.left() + 2.0, rect.center().y), vec2(3.0, 16.0 * lit));
                painter.rect_filled(bar, 1.5, theme::ACCENT());
            }
            if response.hovered() && !chosen {
                painter.rect_filled(rect, theme::round(7.0), theme::IDLE());
            }
            let ink = if chosen { theme::STRONG() } else if response.hovered() { theme::TEXT() } else { theme::TEXT().gamma_multiply(0.85) };
            if let Some(font) = theme::icon_font(15.0) {
                painter.text(egui::pos2(rect.left() + 18.0, rect.center().y), egui::Align2::CENTER_CENTER, glyph, font, if chosen { theme::ACCENT() } else { theme::WEAK() });
            }
            painter.text(egui::pos2(rect.left() + 36.0, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.5), ink);
            let (count, colour) = match tab {
                Tab::Work if waiting > 0 => (format!("{waiting} attend{}", if waiting > 1 { "ent" } else { "" }), WAIT),
                Tab::Work if sessions > 0 => (sessions.to_string(), theme::WEAK()),
                Tab::Models if models > 0 => (models.to_string(), theme::WEAK()),
                _ => (String::new(), theme::WEAK()),
            };
            if !count.is_empty() {
                let words = painter.layout_no_wrap(count, egui::FontId::proportional(11.0), colour);
                let size = vec2((words.size().x + 12.0).max(20.0), 18.0);
                let pill = egui::Rect::from_min_size(egui::pos2(rect.right() - 8.0 - size.x, rect.center().y - 9.0), size);
                painter.rect_filled(pill, 9.0, if chosen { theme::ACCENT().gamma_multiply(0.18) } else { theme::IDLE() });
                painter.galley(pill.center() - words.size() / 2.0, words, colour);
            }
            // The local model's state, on its own line: nothing while it is off.
            if tab == Tab::Model {
                if let Some(light) = self.model_light() {
                    painter.circle_filled(egui::pos2(rect.right() - 18.0, rect.center().y), 4.0, light);
                }
            }
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                // The places go back to their top: a project's page closes.
                self.go(tab, None);
            }
        }
    }

    /// A page of the side bar in the middle of the window, in a column of cards.
    pub(super) fn column_page(&mut self, ui: &mut egui::Ui) {
        let (title, words) = match self.tab {
            Tab::Links => ("Connexions", "Roblox Studio, GitHub, Blender et tes comptes, pour le projet choisi."),
            _ => ("Modèle local", "Le modèle qui tourne sur ta carte graphique, pour les agents locaux gratuits."),
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(620.0);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - width) / 2.0).max(10.0));
                ui.vertical(|ui| {
                    ui.set_width(width);
                    page_head(ui, title, words);
                    ui.add_space(6.0);
                    match self.tab {
                        Tab::Links => self.links_tab(ui),
                        _ => self.model_tab(ui),
                    }
                });
            });
            ui.add_space(16.0);
        });
    }

    /// Every project, as cards sorted by category; the chosen one in detail under them.
    pub(super) fn projects_page(&mut self, ui: &mut egui::Ui) {
        self.library.read(&self.atelier, ui.ctx());
        self.read_project_views(ui.ctx());
        if let Some(name) = self.project_open.clone() {
            if self.state["project_list"].as_array().is_some_and(|list| list.iter().any(|p| p["name"] == name.as_str())) {
                return self.project_page(ui, &name);
            }
            self.project_open = None;
        }
        let current = self.current_project();
        let projects = self.state["project_list"].as_array().cloned().unwrap_or_default();
        let categories: Vec<String> = self.state["categories"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(str::to_owned)).collect();
        let models = self.library.models();
        let views = self.project_views.lock().unwrap().clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: 18, right: 18, top: 14, bottom: 16 }).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        page_head(ui, "Mes projets", "Le projet actif est celui du haut de la barre : les tâches, les agents et Blender travaillent sur lui.");
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if icon_button(ui, Some(icon::FOLDER_ADD), "Ajouter un dossier", Look::Main, None).clicked() {
                                self.dialog = Dialog::AddProject { path: String::new(), name: String::new(), named: false, test: String::new(), roblox: false };
                            }
                        });
                    });
                    ui.add_space(4.0);
                    // The categories that hold something, to see only them.
                    ui.horizontal_wrapped(|ui| {
                        if chip(ui, &format!("Tous · {}", projects.len()), self.project_filter.is_empty()).clicked() {
                            self.project_filter.clear();
                        }
                        for category in &categories {
                            let count = projects.iter().filter(|p| p["category"] == category.as_str()).count();
                            if count == 0 && self.project_filter != *category {
                                continue;
                            }
                            if chip(ui, &format!("{category} · {count}"), self.project_filter == *category).clicked() {
                                self.project_filter = category.clone();
                            }
                        }
                    });
                    ui.add_space(10.0);
                    let shown: Vec<&Value> = projects.iter().filter(|p| self.project_filter.is_empty() || p["category"] == self.project_filter.as_str()).collect();
                    if projects.is_empty() {
                        ui.label(RichText::new("Aucun projet pour l'instant : ajoute le dossier d'un jeu, d'un site ou d'un outil.").color(theme::WEAK()));
                    }
                    let gap = 12.0;
                    let columns = ((ui.available_width() + gap) / (290.0 + gap)).floor().max(1.0) as usize;
                    let width = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
                    for row in shown.chunks(columns) {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for project in row {
                                let name = project["name"].as_str().unwrap_or("").to_owned();
                                let view = views.get(&name).cloned().unwrap_or(Value::Null);
                                let count = models.iter().filter(|m| m["project"] == name.as_str()).count();
                                ui.allocate_ui_with_layout(vec2(width, 10.0), Layout::top_down(Align::Min), |ui| {
                                    ui.set_width(width);
                                    self.project_card(ui, project, &view, count, &categories, name == current);
                                });
                            }
                        });
                        ui.add_space(gap);
                    }
                });
            });
        });
    }

    /// Reads every project's branch and changes, out of the frame, every 5 seconds.
    fn read_project_views(&mut self, ctx: &egui::Context) {
        if self.project_views_read.is_some_and(|at| at.elapsed().as_secs() < 5) || self.project_views_reading.swap(true, Ordering::SeqCst) {
            return;
        }
        self.project_views_read = Some(Instant::now());
        let names: Vec<String> = self.state["project_list"].as_array().into_iter().flatten().filter_map(|p| p["name"].as_str().map(str::to_owned)).collect();
        let (atelier, views, reading, ctx) = (self.atelier.clone(), self.project_views.clone(), self.project_views_reading.clone(), ctx.clone());
        std::thread::spawn(move || {
            for name in names {
                if let Ok(view) = atelier.project_view(&name) {
                    views.lock().unwrap().insert(name, view);
                }
            }
            reading.store(false, Ordering::SeqCst);
            ctx.request_repaint();
        });
    }

    fn project_card(&mut self, ui: &mut egui::Ui, project: &Value, view: &Value, models: usize, categories: &[String], active: bool) {
        let name = project["name"].as_str().unwrap_or("").to_owned();
        let path = project["path"].as_str().unwrap_or("").to_owned();
        let category = project["category"].as_str().unwrap_or("").to_owned();
        // Under the pointer, the card lights up and rises a little, in a tenth of a second:
        // where it was the frame before tells, since it is drawn before it is known.
        let place = egui::Id::new(("project-card-place", &name));
        let was = ui.data(|d| d.get_temp::<egui::Rect>(place));
        let pointed = was.is_some_and(|rect| ui.rect_contains_pointer(rect));
        let lit = ui.ctx().animate_bool_with_time(egui::Id::new(("project-card-lit", &name)), pointed, theme::lasts(0.12));
        if let Some(rect) = was.filter(|_| lit > 0.0) {
            let shadow = theme::shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha((if theme::is_light() { 45.0 } else { 110.0 } * lit) as u8) });
            ui.painter().add(shadow.as_shape(rect.translate(vec2(0.0, -2.0 * lit)), 10.0));
        }
        // The whole card opens the project's page; its buttons keep their own click.
        let card = ui.scope_builder(egui::UiBuilder::new().sense(Sense::click()).id_salt(("project-card", &name)), |ui| {
            self.project_card_inside(ui, &name, &path, &category, project, view, models, categories, active, lit);
        }).response;
        ui.data_mut(|d| d.insert_temp(place, card.rect));
        let card = card.on_hover_cursor(egui::CursorIcon::PointingHand);
        card.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Ouvrir le projet {name}")));
        if card.clicked() {
            self.go(Tab::Projects, Some(name));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn project_card_inside(&mut self, ui: &mut egui::Ui, name: &str, path: &str, category: &str, project: &Value, view: &Value, models: usize, categories: &[String], active: bool, lit: f32) {
        let _ = project;
        let (name, path, category) = (name.to_owned(), path.to_owned(), category.to_owned());
        let rest = if active { theme::ACCENT().gamma_multiply(0.8) } else { theme::EDGE() };
        let stroke = egui::lerp(egui::Rgba::from(rest)..=egui::Rgba::from(theme::ACCENT()), lit);
        let fill = egui::lerp(egui::Rgba::from(theme::CARD())..=egui::Rgba::from(theme::HOVER()), lit * 0.45);
        // Up by two points at most: the shadow under it says it rose.
        let lift = (2.0 * lit).round() as i8;
        egui::Frame::new().fill(fill.into()).stroke(egui::Stroke::new(1.0 + 0.5 * lit, Color32::from(stroke))).corner_radius(10)
            .inner_margin(12).outer_margin(egui::Margin { top: -lift, bottom: lift, ..Default::default() }).glazed(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (square, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                badge(ui.painter(), square, &name);
                let font = theme::bold(14.5);
                let (shown, cut) = elide(ui, &name, &font, (ui.available_width() - 130.0).max(40.0));
                let label = ui.add(egui::Label::new(RichText::new(shown).font(font).color(theme::TEXT())).selectable(false));
                if cut {
                    whole_on_rest(&label, &name);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut options: Vec<(String, String)> = categories.iter().map(|c| (c.clone(), c.clone())).collect();
                    options.push(("+".to_owned(), "Nouvelle catégorie…".to_owned()));
                    ui.allocate_ui_with_layout(vec2(118.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                        if let Some(chosen) = pick(ui, &format!("category-{name}"), &category, &options) {
                            if chosen == "+" {
                                self.dialog = Dialog::NewCategory { project: name.clone(), name: String::new() };
                            } else if let Err(problem) = self.atelier.set_project_category(&name, &chosen) {
                                self.notice = problem.to_string();
                            }
                        }
                    });
                });
            });
            let font = egui::FontId::proportional(11.5);
            let (shown, _) = elide(ui, &path, &font, ui.available_width());
            ui.label(RichText::new(shown).font(font).color(theme::WEAK())).on_hover_text(&path);
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                match view["branch"].as_str() {
                    Some("") => fact(ui, "pas sous git"),
                    Some(branch) => {
                        let changes = view["changes"].as_i64().unwrap_or(0);
                        fact(ui, &if changes > 0 { format!("{branch} · {changes} modif.") } else { format!("{branch} · propre") });
                    }
                    None => fact(ui, "…"),
                }
                let tests = view["tests"]["state"].as_str().unwrap_or("");
                if !tests.is_empty() {
                    fact(ui, match tests { "passed" => "Tests ok", "failed" => "Tests en échec", _ => "Tests en cours" });
                }
                let tasks: Vec<&Value> = self.state["tasks"].as_array().map(|t| t.iter().filter(|t| t["project"] == name.as_str() && !put_away(t)).collect()).unwrap_or_default();
                let running = tasks.iter().filter(|t| t["running"] == true).count();
                fact(ui, &match (tasks.len(), running) {
                    (0, _) => "aucune discussion".to_owned(),
                    (1, 0) => "1 discussion".to_owned(),
                    (n, 0) => format!("{n} discussions"),
                    (n, r) => format!("{n} discussion{} · {r} ouverte{}", if n > 1 { "s" } else { "" }, if r > 1 { "s" } else { "" }),
                });
                fact(ui, &match models { 0 => "aucun modèle".to_owned(), 1 => "1 modèle 3D".to_owned(), n => format!("{n} modèles 3D") });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if active {
                    push_if(ui, false, "Actif", Look::Plain);
                } else if push(ui, "Rendre actif").clicked() {
                    self.setting("project", &name);
                    self.project_read = Instant::now() - std::time::Duration::from_secs(60);
                }
                if push(ui, "Dossier").on_hover_text("Ouvre son dossier dans l'Explorateur").clicked() {
                    open_folder(&path);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if tiny(ui, "Retirer").on_hover_text("Le retire de l'Ai-telier ; son dossier n'est pas touché").clicked() {
                        let target = name.clone();
                        self.dialog = Dialog::Confirm {
                            text: format!("Retirer « {name} » de l'Ai-telier ? Son dossier n'est pas touché."),
                            yes: Box::new(move |atelier| atelier.remove_project(&target).map_err(|p| p.to_string())),
                        };
                    }
                });
            });
        });
    }

    /// One project: its discussions, its models, and its settings when in use.
    fn project_page(&mut self, ui: &mut egui::Ui, name: &str) {
        let current = self.current_project();
        let active = name == current;
        let project = self.state["project_list"].as_array().and_then(|l| l.iter().find(|p| p["name"] == name).cloned()).unwrap_or(Value::Null);
        let path = project["path"].as_str().unwrap_or("").to_owned();
        let category = project["category"].as_str().unwrap_or("").to_owned();
        let view = self.project_views.lock().unwrap().get(name).cloned().unwrap_or(Value::Null);
        let terminals = self.state["terminals"].as_array().cloned().unwrap_or_default();
        let mut tasks: Vec<Value> = self.state["tasks"].as_array().into_iter().flatten().filter(|t| t["project"] == name).cloned().collect();
        // The open ones first, then the newest.
        tasks.sort_by(|a, b| (b["running"] == true).cmp(&(a["running"] == true))
            .then(b["created"].as_f64().unwrap_or(0.0).total_cmp(&a["created"].as_f64().unwrap_or(0.0))));
        let (mut finished, tasks): (Vec<Value>, Vec<Value>) = tasks.into_iter().partition(put_away);
        finished.sort_by(|a, b| b["finished"].as_f64().unwrap_or(0.0).total_cmp(&a["finished"].as_f64().unwrap_or(0.0)));
        let agents: Vec<Value> = self.state["agents"].as_array().into_iter().flatten().filter(|a| a["project"] == name).cloned().collect();
        let models: Vec<Value> = self.library.models().into_iter().filter(|m| m["project"] == name).collect();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: 18, right: 18, top: 20, bottom: 16 }).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    let discussions = format!("{} discussion{}", tasks.len(), if tasks.len() > 1 { "s" } else { "" });
                    let kind = if project["roblox"] == true { "Jeu Roblox" } else { category.as_str() };
                    let mut facts = vec![kind.to_owned()];
                    if let Some(branch) = view["branch"].as_str() {
                        let changes = view["changes"].as_i64().unwrap_or(0);
                        facts.push(match (branch, changes) { ("", _) => "pas sous git".to_owned(), (b, 0) => format!("{b} · propre"), (b, n) => format!("{b} · {n} modif.") });
                    }
                    facts.push(discussions);
                    facts.retain(|fact| !fact.is_empty());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        if back_button(ui).clicked() {
                            self.back();
                        }
                        let (square, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                        badge(ui.painter(), square, name);
                        let (rect, title) = ui.allocate_exact_size(vec2((ui.available_width() - if active { 290.0 } else { 410.0 }).max(120.0), 44.0), Sense::hover());
                        title.on_hover_text(path.replace('/', "\\"));
                        let (shown, _) = elide(ui, name, &theme::bold(24.0), rect.width());
                        ui.painter().text(rect.left_top() - vec2(0.0, 3.0), egui::Align2::LEFT_TOP, shown, theme::bold(24.0), theme::TEXT());
                        let (under, _) = elide(ui, &facts.join(" · "), &egui::FontId::proportional(12.0), rect.width());
                        ui.painter().text(rect.left_bottom(), egui::Align2::LEFT_BOTTOM, under, egui::FontId::proportional(12.0), theme::WEAK());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            if sized_button(ui, Some(icon::TASK), "Nouvelle tâche ici", Look::Main, None, 36.0).clicked() {
                                self.dialog = Dialog::NewTask { project: name.to_owned(), account: self.chosen_account(), task: String::new(), images: Vec::new() };
                            }
                            if sized_button(ui, None, "Dossier", Look::Plain, None, 36.0).on_hover_text("Ouvre son dossier dans l'Explorateur").clicked() {
                                open_folder(&path);
                            }
                            if !active && sized_button(ui, None, "Rendre actif", Look::Plain, None, 36.0).clicked() {
                                self.setting("project", name);
                            }
                        });
                    });
                    ui.add_space(18.0);
                    self.project_panels(ui, name, &path, project["roblox"] == true);
                    ui.add_space(18.0);
                    let game = category == "Jeux" || project["roblox"] == true;
                    let shown = self.insight_tabs(ui, game);
                    if shown != insight::Shown::Discussions {
                        self.insight_body(ui, name, &path, shown);
                        return;
                    }

                    if tasks.is_empty() {
                        let words = if finished.is_empty() { "Aucune discussion pour l'instant : lance une tâche ici." } else { "Aucune discussion en cours." };
                        ui.label(RichText::new(words).color(theme::WEAK()));
                    }
                    let (going, paused): (Vec<&Value>, Vec<&Value>) = tasks.iter().partition(|task| task["running"] == true);
                    let mut above = false;
                    for (name, group) in [("En cours", &going), ("En pause", &paused)] {
                        if group.is_empty() {
                            continue;
                        }
                        if above {
                            ui.add_space(18.0);
                        }
                        above = true;
                        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                        home::heading(ui.painter(), egui::pos2(head.left(), head.top() + 12.0), name, &group.len().to_string());
                        // One panel for them all, under its rows.
                        let whole = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), group.len() as f32 * GROUPED));
                        glass::slab(ui.painter(), whole, theme::round(10.0), theme::CARD(), egui::Stroke::new(1.0, theme::EDGE()));
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for (at, task) in group.iter().enumerate() {
                                self.discussion_row(ui, task, terminals.iter().find(|t| t["id"] == task["terminal"]), Placed::Grouped(at == 0, at + 1 == group.len()));
                            }
                        });
                    }
                    if !finished.is_empty() {
                        let unfolded = self.probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("finished");
                        if archives_bar(ui, name, finished.len(), unfolded) {
                            // The tree's trunk starts a little under the bar, without touching it.
                            let mut trunk = ui.cursor().top();
                            for task in &finished {
                                trunk = self.discussion_row(ui, task, None, Placed::Filed(trunk));
                            }
                        }
                    }
                    if !agents.is_empty() {
                        ui.add_space(10.0);
                        section(ui, "Agents locaux", "");
                        for agent in &agents {
                            let status = agent["status"].as_str().unwrap_or("");
                            let title = agent["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Agent local");
                            if self.row(ui, Mark::Dot, status_colour(status), title, &format!("{} · {}", status_label(status), duration(agent["elapsed"].as_i64().unwrap_or(0)))) {
                                self.go(Tab::Work, None);
                                self.reveal = Some(format!("a-{}", agent["id"].as_str().unwrap_or("")));
                            }
                        }
                    }
                    ui.add_space(14.0);
                    section(ui, "Modèles 3D", "");
                    if models.is_empty() {
                        ui.label(RichText::new("Aucun modèle : demande à Claude un objet en 3D pour ce projet.").color(theme::WEAK()));
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                            for model in models.iter().take(8) {
                                if self.model_tile(ui, model, 120.0, false).clicked() {
                                    self.library.all = !active;
                                    self.library.chosen = Some((name.to_owned(), model["name"].as_str().unwrap_or("").to_owned()));
                                    self.go(Tab::Models, None);
                                }
                            }
                        });
                    }
                    ui.add_space(14.0);
                    if active {
                        ui.allocate_ui_with_layout(vec2(ui.available_width().min(560.0), 10.0), Layout::top_down(Align::Min), |ui| self.projects_tab(ui));
                    } else {
                        ui.label(RichText::new("Rends-le actif pour lancer ses tests, Rojo ou ses super agents.").small().color(theme::WEAK()));
                    }
                });
            });
        });
    }

    /// One discussion of a project, on one line of its group's panel: what it is, how far.
    /// Put away, it is a little smaller and to the right, a branch of the tree
    /// whose trunk comes down from `trunk`; says where the next one goes on from.
    fn discussion_row(&mut self, ui: &mut egui::Ui, task: &Value, terminal: Option<&Value>, placed: Placed) -> f32 {
        let (colour, mut state) = task_state(task, terminal);
        let led = task["super"] == true || task["subagent"] == true;
        let sign = match terminal {
            None => Sign::Paused,
            Some(t) if t["asking"] == true => Sign::Asks,
            // As on the home page: a question in its last words counts.
            Some(t) if self.atelier.terminals().iter().any(|open| t["id"] == open.id.as_str() && team::asks_in_words(open, t["working"] == true, led)) => Sign::Asks,
            Some(t) if t["waiting"] == true => Sign::Done,
            Some(t) if t["working"] == true => Sign::Works,
            Some(_) => Sign::Ready,
        };
        if terminal.is_some() {
            state = sign.said().to_owned();
        }
        let title = task["title"].as_str().unwrap_or("").to_owned();
        let kind = if task["super"] == true { "Super agent" } else if task["subagent"] == true { "Sub agent" } else { "Tâche" };
        let trunk = if let Placed::Filed(trunk) = placed { Some(trunk) } else { None };
        let filed = trunk.is_some();
        let (indent, height, name_font, small) = if filed { (36.0, 38.0, theme::bold(12.5), 10.5) } else { (0.0, GROUPED, theme::bold(14.0), 12.0) };
        let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let rect = whole.with_min_x(whole.left() + indent);
        let response = ui.interact(rect, ui.id().with(("discussion", task["id"].as_str().unwrap_or(""))), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Discussion : {title}")));
        let painter = ui.painter();
        const BEND: f32 = 7.0;
        if let Some(top) = trunk {
            let (x, y) = (whole.left() + 16.0, rect.center().y);
            let line = egui::Stroke::new(1.5, theme::WEAK().gamma_multiply(0.6));
            let bend = egui::epaint::QuadraticBezierShape::from_points_stroke([egui::pos2(x, y - BEND), egui::pos2(x, y), egui::pos2(x + BEND, y)], false, Color32::TRANSPARENT, line);
            painter.line_segment([egui::pos2(x, top), egui::pos2(x, y - BEND)], line);
            painter.add(bend);
            painter.line_segment([egui::pos2(x + BEND, y), egui::pos2(rect.left() - 4.0, y)], line);
        }
        let pointed = response.contains_pointer();
        match placed {
            Placed::Grouped(first, last) => home::panel_row(painter, rect, theme::round(10.0), (first, last), if pointed { 1.0 } else { 0.0 }),
            Placed::Filed(_) => glass::slab(painter, rect, 8.0, if pointed { theme::HOVER() } else { theme::CARD() }, egui::Stroke::new(1.0, theme::EDGE())),
        }
        let commits = task["commits"].as_i64().unwrap_or(0);
        let counted = format!("{commits} commit{}", if commits > 1 { "s" } else { "" });
        let when = task["used"].as_f64().or(task["created"].as_f64()).map(day_of).unwrap_or_default();
        let worked = duration(task["worked"].as_i64().unwrap_or(0));
        // Put away, all of it is said; in its group, only what the group does not say.
        let (under, facts) = if filed {
            (format!("{kind} · {} · {when}", task["branch"].as_str().unwrap_or("")), format!("{state} · {worked} · {counted}"))
        } else {
            let under = if commits > 0 { format!("{kind} · {counted}") } else { kind.to_owned() };
            (under, match terminal {
                None => when,
                Some(_) => format!("{state} · {worked}"),
            })
        };
        let left = if filed {
            // Who led it, as in the list of sessions: a chief's ring, a mission's diamond.
            painter.extend(Mark::of(task).shapes(egui::pos2(rect.left() + 16.0, rect.center().y), 6.0, colour));
            rect.left() + 30.0
        } else {
            self.sign(ui, response.id, egui::pos2(rect.left() + 22.0, rect.center().y), 16.0, sign);
            rect.left() + 40.0
        };
        // At the right end what it did, and its three small buttons before, under the pointer only.
        let tools = 110.0;
        let facts = painter.text(egui::pos2(rect.right() - 16.0, rect.center().y), egui::Align2::RIGHT_CENTER, facts, egui::FontId::proportional(small), theme::WEAK());
        let tools_at = rect.right() - 16.0 - facts.width().max(112.0) - 12.0;
        let (shown, cut) = elide(ui, &title, &name_font, (tools_at - tools - left).max(80.0));
        let painter = ui.painter();
        painter.text(egui::pos2(left, rect.center().y - 9.0), egui::Align2::LEFT_CENTER, shown, name_font, theme::TEXT());
        painter.text(egui::pos2(left, rect.center().y + 9.0), egui::Align2::LEFT_CENTER, under, egui::FontId::proportional(small), theme::WEAK());
        if cut {
            whole_on_rest(&response, &title);
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if terminal.is_some() { "Ouvrir sa session" } else { "La reprendre" }).clicked() {
            self.open_task(task);
        }
        let ident = task["id"].as_str().unwrap_or("").to_owned();
        let place = |from_right: f32| egui::Rect::from_center_size(egui::pos2(tools_at - from_right, rect.center().y), vec2(30.0, 30.0));
        let finished = !task["finished"].is_null();
        let (picture, plain, verb, hint) = if finished { (icon::UNDO, "↺", "Remettre en cours", "Remettre en cours") }
            else { (icon::CHECK, "✔", "Terminer", "Terminée : la ranger, sans rien effacer") };
        if row_tool_if(ui, pointed, (&ident, picture), place(83.0), plain, &format!("{verb} : {title}"), OK).on_hover_text(hint).clicked() {
            self.finish_task(task, !finished);
        }
        if row_tool_if(ui, pointed, (&ident, icon::RENAME), place(49.0), "✏", &format!("Renommer : {title}"), theme::TEXT()).on_hover_text("Renommer").clicked() {
            self.dialog = Dialog::RenameTask { ident: ident.clone(), name: title.clone() };
        }
        if row_tool_if(ui, pointed, (&ident, icon::DELETE), place(15.0), "🗑", &format!("Supprimer : {title}"), BAD).on_hover_text("Supprimer").clicked() {
            self.dialog = Dialog::DeleteTask { unsaved: self.atelier.unsaved_files(&ident), ident, title, commits, branch: false };
        }
        if filed {
            ui.add_space(6.0);
        }
        rect.center().y - BEND
    }

    /// Every model Claude made: of the project in use or of all, as pictures; the
    /// chosen one bigger on the right.
    pub(super) fn models_page(&mut self, ui: &mut egui::Ui) {
        self.library.read(&self.atelier, ui.ctx());
        let current = self.current_project();
        let every = self.library.models();
        let here = every.iter().filter(|m| m["project"] == current.as_str()).count();
        let search = self.library.search.trim().to_lowercase();
        let mut shown: Vec<Value> = every.iter().filter(|m| self.library.all || m["project"] == current.as_str())
            .filter(|m| search.is_empty() || m["title"].as_str().unwrap_or("").to_lowercase().contains(&search) || m["name"].as_str().unwrap_or("").contains(&search))
            .cloned().collect();
        if self.library.by_name {
            shown.sort_by_key(|m| m["title"].as_str().unwrap_or("").to_lowercase());
        }
        let chosen = self.library.chosen.clone()
            .and_then(|(project, name)| shown.iter().find(|m| m["project"] == project.as_str() && m["name"] == name.as_str()).cloned())
            .or_else(|| shown.first().cloned());
        egui::Frame::new().inner_margin(egui::Margin { left: 18, right: 18, top: 14, bottom: 16 }).show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    page_head(ui, "Modèles 3D", "Ce que Claude a modélisé dans Blender, rangé dans art/3d de chaque projet, avec son FBX pour Roblox Studio.");
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if icon_button(ui, Some(icon::CUBE), "Panneau Blender", Look::Plain, None).on_hover_text("Ouvre la scène de Blender à côté des sessions").clicked() {
                            self.show_blender();
                        }
                    });
                });
                ui.horizontal(|ui| {
                    let label = if current.is_empty() { "Ce projet".to_owned() } else { current.clone() };
                    if chip(ui, &format!("{label} · {here}"), !self.library.all).clicked() {
                        self.library.all = false;
                    }
                    if chip(ui, &format!("Tout · {}", every.len()), self.library.all).clicked() {
                        self.library.all = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let order = if self.library.by_name { "Par nom" } else { "Récents" };
                        if chip(ui, order, false).on_hover_text("Changer l'ordre").clicked() {
                            self.library.by_name = !self.library.by_name;
                        }
                        ui.add(theme::field(egui::TextEdit::singleline(&mut self.library.search).hint_text("Chercher un modèle").desired_width(180.0)));
                    });
                });
                ui.add_space(10.0);
                if shown.is_empty() {
                    let words = if every.is_empty() {
                        "Aucun modèle pour l'instant. Demande à Claude un objet, une arme ou un décor en 3D : il le rangera ici."
                    } else {
                        "Aucun modèle ici : choisis « Tout », ou cherche autre chose."
                    };
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| ui.label(RichText::new(words).color(theme::WEAK())));
                    return;
                }
                let detail = 280.0;
                let gap = 12.0;
                let area = ui.available_rect_before_wrap();
                let grid = (area.width() - detail - gap).max(180.0);
                let left = egui::Rect::from_min_size(area.min, vec2(grid, area.height()));
                let right = egui::Rect::from_min_size(area.min + vec2(grid + gap, 0.0), vec2(detail, area.height()));
                ui.allocate_rect(area, Sense::hover());
                {
                    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(left).layout(Layout::top_down(Align::Min)));
                    {
                        egui::ScrollArea::vertical().id_salt("models").auto_shrink([false, false]).show(ui, |ui| {
                            let size = 150.0;
                            let columns = ((grid + gap) / (size + gap)).floor().max(1.0) as usize;
                            for row in shown.chunks(columns) {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    for model in row {
                                        let lit = chosen.as_ref().is_some_and(|c| c["project"] == model["project"] && c["name"] == model["name"]);
                                        if self.model_tile(ui, model, size, lit).clicked() {
                                            self.library.chosen = Some((model["project"].as_str().unwrap_or("").to_owned(), model["name"].as_str().unwrap_or("").to_owned()));
                                        }
                                    }
                                });
                                ui.add_space(gap);
                            }
                        });
                    }
                }
                if let Some(model) = &chosen {
                    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(right).layout(Layout::top_down(Align::Min)));
                    self.model_detail(ui, model);
                }
            });
        });
    }

    fn model_tile(&mut self, ui: &mut egui::Ui, model: &Value, size: f32, lit: bool) -> egui::Response {
        let title = model["title"].as_str().unwrap_or("").to_owned();
        let (rect, response) = ui.allocate_exact_size(vec2(size, size + 44.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, lit, format!("Modèle : {title}")));
        let picture = self.library.picture(ui.ctx(), model);
        let hovered = response.hovered();
        let rise = ui.ctx().animate_bool_with_time(response.id.with("rise"), hovered, theme::lasts(0.12));
        let rect = rect.translate(vec2(0.0, -2.0 * rise));
        let painter = ui.painter();
        if rise > 0.0 {
            let shadow = theme::shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha((if theme::is_light() { 45.0 } else { 110.0 } * rise) as u8) });
            painter.add(shadow.as_shape(rect, 10.0));
        }
        let fill = egui::lerp(egui::Rgba::from(theme::CARD())..=egui::Rgba::from(theme::HOVER()), rise * 0.45);
        let edge = if lit { theme::ACCENT() } else { Color32::from(egui::lerp(egui::Rgba::from(theme::EDGE())..=egui::Rgba::from(theme::ACCENT()), rise * 0.7)) };
        glass::slab(painter, rect, 10.0, Color32::from(fill), egui::Stroke::new(if lit { 1.5 } else { 1.0 }, edge));
        let frame = egui::Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(size - 12.0, size - 12.0));
        painter.rect_filled(frame, 7.0, theme::IDLE());
        match picture {
            Some(texture) => {
                painter.image(texture.id(), frame.shrink(4.0), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => if let Some(font) = theme::icon_font(30.0) {
                painter.text(frame.center(), egui::Align2::CENTER_CENTER, icon::CUBE, font, theme::WEAK());
            },
        }
        let font = theme::bold(13.0);
        let (shown, cut) = elide(ui, &title, &font, size - 16.0);
        let painter = ui.painter();
        painter.text(egui::pos2(rect.left() + 8.0, rect.bottom() - 30.0), egui::Align2::LEFT_CENTER, shown, font, theme::TEXT());
        let under = format!("{} · {}", model["project"].as_str().unwrap_or(""), day_of(model["updated"].as_f64().unwrap_or(0.0)));
        let (under, _) = elide(ui, &under, &egui::FontId::proportional(11.0), size - 16.0);
        ui.painter().text(egui::pos2(rect.left() + 8.0, rect.bottom() - 13.0), egui::Align2::LEFT_CENTER, under, egui::FontId::proportional(11.0), theme::WEAK());
        if cut {
            whole_on_rest(&response, &title);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn model_detail(&mut self, ui: &mut egui::Ui, model: &Value) {
        let title = model["title"].as_str().unwrap_or("").to_owned();
        let (project, name) = (model["project"].as_str().unwrap_or("").to_owned(), model["name"].as_str().unwrap_or("").to_owned());
        egui::Frame::new().fill(theme::CARD()).stroke(egui::Stroke::new(1.0, theme::EDGE())).corner_radius(10).inner_margin(12).glazed(ui, |ui| {
            ui.set_width(ui.available_width());
            let side = ui.available_width();
            let (frame, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
            ui.painter().rect_filled(frame, 8.0, theme::IDLE());
            match self.library.picture(ui.ctx(), model) {
                Some(texture) => {
                    ui.painter().image(texture.id(), frame.shrink(6.0), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                }
                None => if let Some(font) = theme::icon_font(54.0) {
                    ui.painter().text(frame.center(), egui::Align2::CENTER_CENTER, icon::CUBE, font, theme::WEAK());
                },
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(&title).font(theme::bold(16.0)).color(theme::TEXT())).wrap());
            ui.label(RichText::new(format!("{project} · art/3d/{name}")).size(11.5).color(theme::WEAK()));
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                if let Some(triangles) = model["triangles"].as_u64() {
                    fact(ui, &format!("{triangles} triangles"));
                }
                if let Some(materials) = model["materials"].as_u64() {
                    fact(ui, &match materials { 0 => "sans matériau".to_owned(), 1 => "1 matériau".to_owned(), n => format!("{n} matériaux") });
                }
                fact(ui, if model["fbx"].is_string() { "FBX prêt pour Studio" } else { "pas de FBX" });
                fact(ui, &day_of(model["updated"].as_f64().unwrap_or(0.0)));
            });
            ui.add_space(6.0);
            let width = ui.available_width();
            if icon_button(ui, Some(icon::CUBE), "Voir en 3D", Look::Main, Some(width)).on_hover_text("L'ouvre dans le panneau Blender, à la place de sa scène, pour le tourner ou le changer").clicked() {
                let (project, name) = (project.clone(), name.clone());
                self.in_background(ui.ctx(), move |atelier| atelier.open_model(&project, &name).map(|_| ()).map_err(|p| p.to_string()));
                self.go(Tab::Work, None);
            }
            ui.horizontal(|ui| {
                if push(ui, "Dossier").on_hover_text("Ouvre son dossier dans l'Explorateur").clicked() {
                    open_folder(model["folder"].as_str().unwrap_or(""));
                }
                if let Some(fbx) = model["fbx"].as_str()
                    && push(ui, "Copier le chemin du FBX").on_hover_text("Pour l'importer dans Roblox Studio : Importer 3D, puis coller le chemin").clicked() {
                    ui.ctx().copy_text(fbx.to_owned());
                }
            });
        });
    }
}

/// How tall a discussion is in its group.
const GROUPED: f32 = 52.0;

/// Where a discussion is drawn: in its group's panel, first or last of it, or as a
/// branch of the finished ones' tree, whose trunk comes down from there.
#[derive(Clone, Copy)]
enum Placed {
    Grouped(bool, bool),
    Filed(f32),
}

/// The round button that goes back to the projects.
fn back_button(ui: &mut egui::Ui) -> egui::Response {
    // As tall as the badge beside it, to stand in the middle of the line.
    let (place, response) = ui.allocate_exact_size(vec2(28.0, 44.0), Sense::click());
    let rect = egui::Rect::from_center_size(place.center(), vec2(28.0, 28.0));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "‹  Mes projets"));
    let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
    theme::button_box(ui.painter(), rect, theme::pill(rect, 8.0), lit, response.is_pointer_button_down_on());
    ui.painter().text(rect.center() - vec2(0.0, 1.0), egui::Align2::CENTER_CENTER, "‹", egui::FontId::proportional(16.0), theme::TEXT());
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Mes projets (Échap, Alt+←)")
}

/// The bar of a project's finished discussions, as wide as theirs: a click
/// anywhere on it unfolds or folds them. Says whether they show.
fn archives_bar(ui: &mut egui::Ui, project: &str, count: usize, unfolded: bool) -> bool {
    let id = egui::Id::new(("archives", project));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(unfolded);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    let words = if count > 1 { format!("{count} discussions terminées") } else { "1 discussion terminée".to_owned() };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Archives : {words}")));
    if response.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    let painter = ui.painter();
    let ink = if response.hovered() { theme::TEXT() } else { theme::WEAK() };
    let arrow = egui::pos2(rect.left() + 20.0, rect.center().y);
    match theme::icon_font(10.0) {
        Some(font) => painter.text(arrow, egui::Align2::CENTER_CENTER, if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, font, ink),
        None => painter.text(arrow, egui::Align2::CENTER_CENTER, if open { "⏶" } else { "⏷" }, egui::FontId::proportional(13.0), ink),
    };
    painter.text(egui::pos2(rect.left() + 36.0, rect.center().y), egui::Align2::LEFT_CENTER, format!("Archives · {words}"), egui::FontId::proportional(12.0), ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.add_space(6.0);
    open
}

/// A small picture to click at a set place of a row: grey, in its own colour under the pointer.
pub(super) fn row_tool(ui: &mut egui::Ui, id: (&str, char), place: egui::Rect, plain: &str, label: &str, lit: egui::Color32) -> egui::Response {
    row_tool_if(ui, true, id, place, plain, label, lit)
}

/// The same, drawn only when `seen` or gone to with the keyboard.
fn row_tool_if(ui: &mut egui::Ui, seen: bool, id: (&str, char), place: egui::Rect, plain: &str, label: &str, lit: egui::Color32) -> egui::Response {
    let response = ui.interact(place, ui.id().with(("row tool", id)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    if !seen && !response.has_focus() {
        return response;
    }
    let painter = ui.painter();
    let ink = if response.hovered() { lit } else { theme::WEAK() };
    if response.hovered() {
        painter.rect_filled(place, 7.0, lit.gamma_multiply(0.14));
    }
    match theme::icon_font(14.0) {
        Some(font) => painter.text(place.center(), egui::Align2::CENTER_CENTER, id.1, font, ink),
        None => painter.text(place.center(), egui::Align2::CENTER_CENTER, plain, egui::FontId::proportional(14.0), ink),
    };
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
