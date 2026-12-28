//! The page of the plans: how far each limit is, what it is worth in tokens, and the last
//! stretches of five hours. The limits are the ones just read; the rest is the file
//! `quota.rs` keeps. The foot of the menu shows the same limits, in short.

use std::time::SystemTime;

use super::pages::{chip, chip_with};
use super::settings::{WIDEST, in_columns, panel, under};
use super::*;

/// The least room a stretch takes, the most of them shown, and how tall 100 % would be.
const SLOT: f32 = 40.0;
const MOST: usize = 24;
const TALL: f32 = 118.0;
/// How long the bars take to grow when the page opens, in seconds.
const GROW: f32 = 0.45;

#[derive(Default)]
pub(super) struct UsagePage {
    /// The file as last read, in the background, and when it had been written.
    kept: Arc<Mutex<(Option<SystemTime>, Arc<Value>)>>,
    reading: Arc<AtomicBool>,
    read_at: Option<Instant>,
    /// The AI shown, as the file names it; the first one when it is empty or gone.
    ai: String,
    /// The stretch chosen, by its end; the last one when there is none.
    chosen: Option<u64>,
}

impl UsagePage {
    /// A probe can show one AI: ATELIER_PROBE_AI="Antigravity Gemini".
    pub(super) fn starting() -> Self {
        Self { ai: std::env::var("ATELIER_PROBE_AI").unwrap_or_default(), ..Self::default() }
    }

    /// Looks at the file at most every 2 seconds, out of the frame, and reads it when it changed.
    fn read(&mut self, path: PathBuf, ctx: &egui::Context) -> Arc<Value> {
        if self.read_at.is_none_or(|at| at.elapsed().as_secs() >= 2) && !self.reading.swap(true, Ordering::SeqCst) {
            self.read_at = Some(Instant::now());
            let (kept, reading, ctx) = (self.kept.clone(), self.reading.clone(), ctx.clone());
            std::thread::spawn(move || {
                let written = std::fs::metadata(&path).and_then(|about| about.modified()).ok();
                if written.is_some() && written != kept.lock().unwrap().0
                    && let Some(file) = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok()) {
                    *kept.lock().unwrap() = (written, Arc::new(file));
                    ctx.request_repaint();
                }
                reading.store(false, Ordering::SeqCst);
            });
        }
        self.kept.lock().unwrap().1.clone()
    }
}

/// One limit of a plan, as read last.
#[derive(Debug, PartialEq)]
struct Limit {
    name: String,
    used: f64,
    again: String,
    /// Its estimate in the file: "5h", "semaine", or none for a limit on one model only.
    worth: Option<&'static str>,
}

/// The limits read last, for each AI under the name it has in the file.
fn live(claude: &Value, antigravity: &Value, today: u32) -> Vec<(String, Vec<Limit>)> {
    let mut all: Vec<(String, Vec<Limit>)> = Vec::new();
    let limits: Vec<Limit> = claude.as_array().into_iter().flatten().map(|limit| {
        let (name, resets) = (limit["name"].as_str().unwrap_or(""), limit["resets"].as_str().unwrap_or(""));
        let session = name == "Session";
        let again = if session { session_reset(resets, today) } else { resets.rsplit_once(' ').map(|(day, clock)| format!("Repart le {day} à {clock}")) };
        Limit { name: if session { "5 heures".to_owned() } else { name.to_owned() }, used: limit["percent"].as_f64().unwrap_or(0.0),
                again: again.unwrap_or_default(), worth: match name { "Session" => Some("5h"), "Semaine" => Some("semaine"), _ => None } }
    }).collect();
    if !limits.is_empty() {
        all.push(("Claude".to_owned(), limits));
    }
    // The short window first, in each group.
    for wanted in [true, false] {
        for limit in antigravity.as_array().into_iter().flatten().filter(|limit| (limit["window"] == "5 h") == wanted) {
            let resets = limit["resets"].as_str().unwrap_or("");
            let shown = Limit { name: if wanted { "5 heures" } else { "Semaine" }.to_owned(), used: limit["used"].as_f64().unwrap_or(0.0),
                again: if wanted { utc_reset(resets, today) } else { utc_week_reset(resets, today) }.unwrap_or_default(), worth: Some(if wanted { "5h" } else { "semaine" }) };
            let ai = format!("Antigravity {}", limit["group"].as_str().unwrap_or(""));
            match all.iter_mut().find(|(name, _)| *name == ai) {
                Some((_, limits)) => limits.push(shown),
                None => all.push((ai, vec![shown])),
            }
        }
    }
    all
}

/// How tall the head of the plans is at the foot of the menu, and one line under it.
const HEAD: f32 = 22.0;
const LINE: f32 = 20.0;

/// The plans at the foot of the menu: each AI's logo, its name and its limits, none when unread.
/// Antigravity's groups are apart; one never used is left out, but for the first.
fn at_foot(live: &[(String, Vec<Limit>)]) -> Vec<(&'static str, String, &[Limit])> {
    let limits = |ai: &str| live.iter().find(|(name, _)| name == ai).map_or(&[][..], |(_, limits)| limits.as_slice());
    let mut all = vec![("claude", "Claude".to_owned(), limits("Claude"))];
    let mut groups: Vec<(&str, &[Limit])> = live.iter().filter_map(|(ai, limits)| Some((ai.strip_prefix("Antigravity ")?, limits.as_slice()))).collect();
    let first = groups.first().map(|(name, _)| *name);
    groups.retain(|(name, limits)| Some(*name) == first || limits.iter().any(|limit| limit.used > 0.0));
    match groups.as_slice() {
        [] => all.push(("antigravity", "Antigravity".to_owned(), &[])),
        [(_, limits)] => all.push(("antigravity", "Antigravity".to_owned(), limits)),
        _ => all.extend(groups.iter().map(|(name, limits)| ("antigravity", format!("Antigravity · {name}"), *limits))),
    }
    all
}

/// "Repart le 30 déc. à 20:00" as "30 déc. 20:00": the little room at the end of a line.
fn briefly(again: &str) -> String {
    let said = again.trim_start_matches("Repart ").replace(" à ", " ");
    let said = said.trim_start_matches("à ");
    // Without its month, a day keeps its "le": "30 20:00" would read badly.
    if said.split(' ').count() > 3 { said.trim_start_matches("le ") } else { said }.to_owned()
}

/// One limit on one line of the menu: a bar between `from` and `to`, then its percentage.
fn thin(ui: &egui::Ui, line: egui::Rect, from: f32, to: f32, used: f64) {
    let painter = ui.painter();
    let colour = if used >= 90.0 { BAD } else if used >= 70.0 { WAIT } else { OK };
    let track = egui::Rect::from_x_y_ranges(from..=to - 42.0, line.center().y - 2.5..=line.center().y + 2.5);
    painter.rect_filled(track, 2.5, theme::HELD());
    if used > 0.0 {
        let wide = (track.width() * (used / 100.0).clamp(0.0, 1.0) as f32).max(5.0);
        painter.rect_filled(egui::Rect::from_min_size(track.min, vec2(wide, track.height())), 2.5, colour);
    }
    let ink = if used >= 70.0 { colour } else { theme::TEXT() };
    painter.text(egui::pos2(to, line.center().y), egui::Align2::RIGHT_CENTER, format!("{used:.0} %"), theme::bold(12.0), ink);
}

/// A line of the foot, said aloud as `said`.
fn foot_line(ui: &mut egui::Ui, said: String) -> egui::Rect {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &said));
    rect.shrink2(vec2(6.0, 0.0))
}

/// An AI's logo and name, at the start of its line.
fn foot_name(ui: &egui::Ui, line: egui::Rect, kind: &str, name: &str, known: bool) {
    let mark = egui::pos2(line.left() + 7.0, line.center().y);
    if kind == "codex" {
        // Not linked to the app yet: a plain ring for now.
        ui.painter().circle_stroke(mark, 4.5, egui::Stroke::new(1.5, theme::WEAK()));
    } else {
        roulette::logo(ui.painter(), mark, 13.0, kind);
    }
    ui.painter().text(egui::pos2(line.left() + 21.0, line.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(12.5), if known { theme::TEXT() } else { theme::WEAK() });
}

/// What is said of an AI without figures.
fn foot_without(ui: &egui::Ui, line: egui::Rect, kind: &str) {
    ui.painter().text(line.right_center(), egui::Align2::RIGHT_CENTER, without(kind), egui::FontId::proportional(11.0), theme::WEAK());
}

fn without(kind: &str) -> &'static str {
    if kind == "codex" { "pas encore relié" } else { "pas de relevé" }
}

/// Folded: the five-hour limit of each AI, the highest of Antigravity's groups.
fn foot_folded(ui: &mut egui::Ui, plans: &[(&'static str, String, &[Limit])]) {
    for (kind, name) in [("claude", "Claude"), ("antigravity", "Antigravity"), ("codex", "Codex")] {
        let used = plans.iter().filter(|plan| plan.0 == kind).flat_map(|plan| plan.2).filter(|limit| limit.worth == Some("5h")).map(|limit| limit.used).reduce(f64::max);
        let line = foot_line(ui, used.map_or_else(|| format!("{name} : {}", without(kind)), |used| format!("{name}, 5 heures : {used:.0} %")));
        foot_name(ui, line, kind, name, used.is_some());
        match used {
            Some(used) => thin(ui, line, line.left() + 98.0, line.right(), used),
            None => foot_without(ui, line, kind),
        }
    }
}

/// Unfolded: every limit of each AI, and when it starts again.
fn foot_unfolded(ui: &mut egui::Ui, plans: &[(&'static str, String, &[Limit])]) {
    let codex = ("codex", "Codex".to_owned(), &[][..]);
    for (kind, name, limits) in plans.iter().chain([&codex]) {
        let line = foot_line(ui, if limits.is_empty() { format!("{name} : {}", without(kind)) } else { name.clone() });
        foot_name(ui, line, kind, name, !limits.is_empty());
        if limits.is_empty() {
            foot_without(ui, line, kind);
        } else {
            ui.painter().text(line.right_center(), egui::Align2::RIGHT_CENTER, "repart", egui::FontId::proportional(10.5), theme::WEAK());
        }
        for limit in *limits {
            let short = limit.name.rsplit(" · ").next().unwrap_or("");
            let line = foot_line(ui, format!("{name}, {} : {:.0} %", limit.name, limit.used));
            let font = egui::FontId::proportional(11.5);
            let (short, _) = elide(ui, short, &font, 50.0);
            ui.painter().text(egui::pos2(line.left() + 21.0, line.center().y), egui::Align2::LEFT_CENTER, short, font, theme::WEAK());
            thin(ui, line, line.left() + 74.0, line.right() - 82.0, limit.used);
            ui.painter().text(line.right_center(), egui::Align2::RIGHT_CENTER, briefly(&limit.again), egui::FontId::proportional(10.5), theme::WEAK());
        }
    }
}

impl App {
    /// Whether the plans are unfolded at the foot of the menu.
    fn plans_open(&self, ctx: &egui::Context) -> bool {
        // A probe can show them unfolded.
        let unfolded = self.probe.is_some() && std::env::var("ATELIER_PROBE_OPEN").as_deref() == Ok("consumption");
        ctx.data(|d| d.get_temp(egui::Id::new("plans"))).unwrap_or(unfolded)
    }

    /// How tall what slides there is now, folded lines and unfolded ones together.
    pub(super) fn plans_unfolded(&self, ctx: &egui::Context) -> f32 {
        let (id, open) = (egui::Id::new("plans"), self.plans_open(ctx));
        slid(ctx, id.with("folded"), !open).1 + slid(ctx, id.with("unfolded"), open).1
    }

    /// Each AI's five-hour limit; a click unfolds its week too, with the way to their page.
    pub(super) fn plans_foot(&mut self, ui: &mut egui::Ui) {
        let (id, open) = (egui::Id::new("plans"), self.plans_open(ui.ctx()));
        let whole = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), HEAD + self.plans_unfolded(ui.ctx())));
        // Under its lines, so that the button among them keeps its own clicks.
        let response = ui.interact(whole, id.with("block"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, open, "Consommation"));
        let lit = ui.ctx().animate_bool_with_time(id.with("lit"), response.hovered(), theme::lasts(0.15));
        if lit > 0.0 {
            ui.painter().rect_filled(whole, theme::round(10.0), theme::IDLE().gamma_multiply(lit));
        }
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD), Sense::hover());
        let words = if open { "Consommation" } else { "Limite de 5 heures" };
        ui.painter().text(head.left_center() + vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, words, theme::bold(11.5), theme::WEAK());
        let arrow = egui::pos2(head.right() - 12.0, head.center().y);
        match theme::icon_font(10.0) {
            Some(font) => ui.painter().text(arrow, egui::Align2::CENTER_CENTER, if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_UP }, font, theme::WEAK()),
            None => ui.painter().text(arrow, egui::Align2::CENTER_CENTER, if open { "▾" } else { "▴" }, egui::FontId::proportional(12.0), theme::WEAK()),
        };
        let live = live(&self.state["usage"]["limits"], &self.state["agy_usage"], crate::system::local_day());
        let plans = at_foot(&live);
        ui.push_id("folded", |ui| slide(ui, id.with("folded"), !open, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            foot_folded(ui, &plans);
        }));
        let mut page = false;
        ui.push_id("unfolded", |ui| slide(ui, id.with("unfolded"), open, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            foot_unfolded(ui, &plans);
            ui.add_space(5.0);
            let width = ui.available_width();
            page = sized_button(ui, None, "Voir tout le détail", Look::Plain, Some(width), 26.0).on_hover_text("Ouvre la page Consommation : estimations et historique").clicked();
        }));
        if page {
            if self.tab != Tab::Usage {
                self.go(Tab::Usage, None);
            }
        } else if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            ui.data_mut(|d| d.insert_temp(id, !open));
            ui.ctx().request_repaint();
        }
    }
}

/// 3 642 260 as "3,6 M", 364 226 as "364 000": what an estimate can say, no more.
fn tokens(count: u64) -> String {
    let millions = count as f64 / 1e6;
    if count >= 10_000_000 {
        format!("{millions:.0}\u{a0}M")
    } else if count >= 999_500 {
        format!("{millions:.1}\u{a0}M").replace('.', ",")
    } else if count >= 1000 {
        format!("{}\u{a0}000", (count + 500) / 1000)
    } else {
        count.to_string()
    }
}

/// The day of a stretch, "26 décembre", and its hours, "11:30 → 16:30".
fn when(line: &Value) -> Option<(String, String)> {
    let (day, from) = line["debut"].as_str()?.split_once(' ')?;
    let (_, to) = line["fin"].as_str()?.split_once(' ')?;
    let mut parts = day.split('-').skip(1).map(|part| part.parse::<usize>().ok());
    let (month, day) = (parts.next()??, parts.next()??);
    Some((format!("{day} {}", insight::MONTHS.get(month.checked_sub(1)?)?), format!("{from} → {to}")))
}

/// The colour of a limit: the accent, until it gets short.
fn heat(used: f64) -> Color32 {
    if used >= 90.0 { BAD } else if used >= 70.0 { WAIT } else { theme::ACCENT() }
}

/// A bar of the history, its foot square: full, or hatched when its tokens are not known.
fn column(painter: &egui::Painter, rect: egui::Rect, known: bool, strength: f32) {
    let radius = egui::CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 };
    if known {
        painter.rect_filled(rect, radius, theme::ACCENT().gamma_multiply(strength));
        return;
    }
    let ink = theme::WEAK().gamma_multiply(strength);
    painter.rect_filled(rect, radius, ink.gamma_multiply(0.22));
    let inside = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    let mut x = rect.left() - rect.height();
    while x < rect.right() {
        inside.line_segment([egui::pos2(x, rect.bottom()), egui::pos2(x + rect.height(), rect.top())], egui::Stroke::new(1.6, ink));
        x += 6.0;
    }
}

/// A name on the left, what it is on the right.
fn row(ui: &mut egui::Ui, name: &str, words: &str, strong: bool) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).size(13.0).color(theme::WEAK()));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let font = if strong { theme::bold(13.5) } else { egui::FontId::proportional(13.0) };
            ui.label(RichText::new(words).font(font).color(theme::TEXT()));
        });
    });
}

fn limit_panel(ui: &mut egui::Ui, limit: &Limit, estimate: &Value) {
    panel(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&limit.name).font(theme::bold(15.0)).color(theme::TEXT()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{:.0} %", limit.used)).font(theme::bold(24.0)).color(if limit.used >= 70.0 { heat(limit.used) } else { theme::TEXT() }));
            });
        });
        ui.add_space(4.0);
        let (track, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
        ui.painter().rect_filled(track, 4.0, theme::HOVER());
        let shown = ui.ctx().animate_value_with_time(ui.id().with("filled"), (limit.used / 100.0).clamp(0.0, 1.0) as f32, theme::lasts(0.5));
        if shown > 0.0 {
            let (filled, colour) = (egui::Rect::from_min_size(track.min, vec2((track.width() * shown).max(8.0), 8.0)), heat(limit.used));
            if theme::is_plain() {
                ui.painter().rect_filled(filled, 4.0, colour);
            } else {
                theme::gradient_box(ui.painter(), filled, 4.0, colour.gamma_multiply(0.65), colour);
            }
        }
        ui.add_space(4.0);
        if !limit.again.is_empty() {
            ui.label(RichText::new(&limit.again).size(12.5).color(theme::WEAK()));
        }
        let Some(worth) = limit.worth else { return };
        ui.add_space(6.0);
        let (whole, count) = (estimate[worth]["tokens_pour_100"].as_u64(), estimate[worth]["mesures"].as_u64().unwrap_or(0));
        match whole {
            Some(whole) => {
                ui.label(RichText::new(format!("100 % ≈ {} de tokens", tokens(whole))).font(theme::bold(13.5)).color(theme::TEXT()));
                let many = if count > 1 { "s" } else { "" };
                let of = if worth == "5h" { format!("Estimation faite sur {count} tranche{many}") } else { format!("Estimation faite sur {count} semaine{many}") };
                ui.label(RichText::new(of).size(12.0).color(theme::WEAK()));
            }
            None => {
                ui.label(RichText::new("100 % ≈ on ne sait pas encore").size(13.0).color(theme::TEXT()));
                ui.label(RichText::new("Il faut avoir utilisé au moins 5 % sur ce PC.").size(12.0).color(theme::WEAK()));
            }
        }
    });
}

impl App {
    /// The plans' use, as the rings at the foot of the menu open it.
    pub(super) fn usage_page(&mut self, ui: &mut egui::Ui) {
        let path = self.atelier.paths.data.join(crate::quota::FILE);
        let file = self.usage.read(path.clone(), ui.ctx());
        let lines = file["tranches"].as_array().map(Vec::as_slice).unwrap_or_default();
        let live = live(&self.state["usage"]["limits"], &self.state["agy_usage"], crate::system::local_day());
        // What was never used says nothing, but for the first AI there is.
        let mut names: Vec<String> = live.iter().filter(|(ai, limits)| ai == "Claude" || limits.iter().any(|l| l.used > 0.0)).map(|(ai, _)| ai.clone()).collect();
        for ai in lines.iter().filter_map(|line| line["ia"].as_str()) {
            if !names.iter().any(|name| name == ai) {
                names.push(ai.to_owned());
            }
        }
        // Not while the file is still being read: a kept choice may be in it.
        if !names.contains(&self.usage.ai) && (self.usage.ai.is_empty() || !file.is_null()) {
            self.usage.ai = names.first().cloned().unwrap_or_default();
        }
        egui::ScrollArea::vertical().id_salt("usage").auto_shrink([false, false]).show(ui, |ui| {
            let width = (ui.available_width() - 28.0).min(WIDEST);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - width) / 2.0).max(10.0));
                ui.vertical(|ui| {
                    ui.set_width(width);
                    self.usage_head(ui, &names);
                    ui.add_space(12.0);
                    let ai = self.usage.ai.clone();
                    match live.iter().find(|(name, _)| *name == ai) {
                        Some((_, limits)) => in_columns(ui, limits.len(), |ui, at| {
                            ui.push_id((&ai, at), |ui| limit_panel(ui, &limits[at], &file["estimations"][&ai]));
                        }),
                        None => {
                            panel(ui, |ui| { ui.label(RichText::new("Aucun relevé pour l'instant : les chiffres sont lus quelques secondes après l'ouverture, puis toutes les 5 minutes.").color(theme::WEAK())); });
                            ui.add_space(14.0);
                        }
                    }
                    let own: Vec<&Value> = lines.iter().filter(|line| line["ia"] == ai.as_str()).collect();
                    panel(ui, |ui| self.stretches(ui, &own));
                    ui.add_space(14.0);
                    self.this_pc(ui);
                    self.usage_foot(ui, &path);
                    if ai.starts_with("Antigravity") {
                        ui.add_space(4.0);
                        ui.label(RichText::new("Le chat Gemini a son propre quota : il n'est pas compté ici.").size(12.5).color(theme::WEAK()));
                    }
                });
            });
            ui.add_space(16.0);
        });
    }

    fn usage_head(&mut self, ui: &mut egui::Ui, names: &[String]) {
        let narrow = ui.available_width() < 780.0;
        let mut chosen = None;
        let mut tabs = |ui: &mut egui::Ui, now: &str| {
            for name in names {
                let words = name.split_once(' ').map_or(name.clone(), |(ai, group)| format!("{ai} · {group}"));
                if chip(ui, &words, name == now).clicked() {
                    chosen = Some(name.clone());
                }
            }
        };
        ui.horizontal(|ui| {
            if chip(ui, "‹  Retour", false).on_hover_text("Retour (Échap, Alt+←)").clicked() {
                self.leave_usage();
            }
            ui.add_space(6.0);
            let (rect, response) = ui.allocate_exact_size(vec2(170.0, 30.0), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, "Ta consommation"));
            ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, "Consommation", theme::bold(22.0), theme::TEXT());
            if !narrow {
                let id = ui.id().with("tabs");
                let wide: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
                ui.add_space((ui.available_width() - wide).max(0.0));
                let from = ui.cursor().left();
                tabs(ui, &self.usage.ai);
                let shown = ui.min_rect().right() - from;
                if (shown - wide).abs() > 0.5 {
                    ui.data_mut(|d| d.insert_temp(id, shown));
                    ui.ctx().request_repaint();
                }
            }
        });
        if narrow {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| tabs(ui, &self.usage.ai));
        }
        if let Some(ai) = chosen {
            self.usage.ai = ai;
            self.usage.chosen = None;
        }
    }

    /// Back where the player was, or home when the app opened here.
    pub(super) fn leave_usage(&mut self) {
        if self.history.is_empty() { self.go(Tab::Home, None) } else { self.back() }
    }

    /// The last stretches of five hours, and what the chosen one spent.
    fn stretches(&mut self, ui: &mut egui::Ui, lines: &[&Value]) {
        title(ui, "Tes dernières tranches de 5 heures", "");
        if lines.is_empty() {
            under(ui, "Rien pour l'instant : la première tranche apparaît dès que cette IA a servi.");
            return;
        }
        under(ui, "La hauteur dit où la barre s'est arrêtée. Clique sur une tranche pour voir ce qu'elle a coûté.");
        let room = ui.available_width();
        let shown = &lines[lines.len().saturating_sub(((room / SLOT) as usize).clamp(1, MOST))..];
        let end = |line: &Value| line["fin_unix"].as_u64().unwrap_or(0);
        let spent = |line: &Value| line["tokens_5h"]["total"].as_u64().unwrap_or(0);
        let used = |line: &Value| line["pourcentage_5h"].as_f64().unwrap_or(0.0);
        let chosen = self.usage.chosen.and_then(|at| shown.iter().position(|line| end(line) == at)).unwrap_or(shown.len() - 1);
        let (rect, _) = ui.allocate_exact_size(vec2(room, TALL + 40.0), Sense::hover());
        let ground = rect.bottom() - 20.0;
        ui.painter().hline(rect.x_range(), ground, egui::Stroke::new(1.0, theme::EDGE()));
        // Low figures use the height too, without looking like full ones.
        let top = shown.iter().map(|line| used(line)).fold(40.0, f64::max);
        let grown = if theme::lasts(GROW) > 0.0 && self.moving() { (self.page_since.elapsed().as_secs_f32() / GROW).min(1.0) } else { 1.0 };
        if grown < 1.0 {
            ui.ctx().request_repaint();
        }
        // A few of them stay together on the left.
        let slot = (room / shown.len() as f32).min(74.0);
        for (at, line) in shown.iter().enumerate() {
            let place = egui::Rect::from_min_max(egui::pos2(rect.left() + at as f32 * slot, rect.top()), egui::pos2(rect.left() + (at + 1) as f32 * slot, rect.bottom()));
            let Some((day, hours)) = when(line) else { continue };
            let response = ui.interact(place, ui.id().with(("stretch", end(line))), Sense::click());
            let figure = format!("{:.0} %", used(line));
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, at == chosen, format!("{day}, {hours} : {figure}")));
            let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered() || response.has_focus(), theme::lasts(0.14));
            let on: f32 = if at == chosen { 1.0 } else { 0.0 };
            let painter = ui.painter();
            if on.max(lit) > 0.0 {
                painter.rect_filled(place.shrink2(vec2(2.0, 0.0)), theme::round(7.0), theme::STRONG().gamma_multiply(0.07 * lit.max(on)));
            }
            let high = (used(line) / top) as f32 * TALL * egui::emath::easing::cubic_out(grown);
            let middle = place.center().x;
            let bar = egui::Rect::from_min_max(egui::pos2(middle - 11.0, ground - high.max(2.0)), egui::pos2(middle + 11.0, ground));
            column(painter, bar, spent(line) > 0, 0.55 + 0.45 * lit.max(on));
            painter.text(egui::pos2(middle, bar.top() - 3.0), egui::Align2::CENTER_BOTTOM, &figure, egui::FontId::proportional(11.5), theme::TEXT());
            painter.text(egui::pos2(middle, rect.bottom() - 9.0), egui::Align2::CENTER_CENTER, day.split(' ').next().unwrap_or(""), egui::FontId::proportional(11.5), if at == chosen { theme::TEXT() } else { theme::WEAK() });
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{day}, {hours}")).clicked() {
                self.usage.chosen = Some(end(line));
            }
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (known, words) in [(true, "Fait sur ce PC"), (false, "Fait ailleurs : tokens inconnus")] {
                let (square, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                column(ui.painter(), square, known, 1.0);
                ui.label(RichText::new(words).size(12.0).color(theme::WEAK()));
                ui.add_space(8.0);
            }
        });
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(4.0);
        let line = shown[chosen];
        let Some((day, hours)) = when(line) else { return };
        let running = end(line) as f64 > crate::system::now();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{day}, {hours}")).font(theme::bold(14.0)).color(theme::TEXT()));
            if running {
                ui.label(RichText::new("en cours").size(12.0).color(OK));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(format!("{:.0} %", used(line))).font(theme::bold(14.0)).color(theme::TEXT())));
        });
        if spent(line) == 0 {
            under(ui, if running { "Rien n'a été fait sur ce PC pour l'instant dans cette tranche." } else { "Rien n'a été fait sur ce PC pendant cette tranche. Elle ne compte pas dans l'estimation." });
            return;
        }
        let of = |name: &str| tokens(line["tokens_5h"][name].as_u64().unwrap_or(0));
        row(ui, "Tokens dépensés", &of("total"), true);
        row(ui, "Entrée · sortie", &format!("{} · {}", of("entree"), of("sortie")), false);
        row(ui, "Relus en mémoire, comptés à part", &of("cache_relu"), false);
        let mut models: Vec<(&String, u64)> = line["tokens_5h"]["par_modele"].as_object().into_iter().flatten().map(|(name, count)| (name, count.as_u64().unwrap_or(0))).collect();
        models.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        for (name, count) in models {
            row(ui, name, &tokens(count), false);
        }
    }

    /// This PC: its processor and its graphics card, side by side.
    fn this_pc(&mut self, ui: &mut egui::Ui) {
        let gpu = &self.state["gpu"];
        let mut here = Vec::new();
        if let Some(load) = self.state["processor"].as_f64() {
            here.push(("Processeur", load, String::new()));
        }
        if !gpu.is_null() {
            let (used, total) = (gpu["used"].as_f64().unwrap_or(0.0), gpu["total"].as_f64().unwrap_or(1.0));
            here.push(("Carte graphique", (100.0 * used / total).round(), format!("Sa mémoire : {:.1} / {:.0} Go", used / 1024.0, total / 1024.0)));
        }
        if here.is_empty() {
            return;
        }
        panel(ui, |ui| {
            title(ui, "Ce PC", "");
            ui.spacing_mut().item_spacing.x = 24.0;
            ui.columns(here.len(), |columns| {
                for (ui, (name, percent, hover)) in columns.iter_mut().zip(&here) {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    meter(ui, name, *percent, RUN, hover);
                }
            });
        });
        ui.add_space(14.0);
    }

    fn usage_foot(&mut self, ui: &mut egui::Ui, path: &std::path::Path) {
        let read = self.state["usage"]["checked"].as_f64().and_then(crate::system::local_time);
        ui.horizontal_wrapped(|ui| {
            if let Some([_, _, _, hour, minute]) = read {
                ui.label(RichText::new(format!("Dernier relevé à {hour}:{minute:02}, puis toutes les 5 minutes")).size(12.5).color(theme::WEAK()));
                ui.add_space(8.0);
            }
            if chip_with(ui, Some(icon::SYNC), "Relire les chiffres", false).clicked() {
                self.atelier.refresh_usage();
            }
            if path.is_file() && chip_with(ui, Some(icon::DOCUMENT), "Ouvrir le fichier", false).on_hover_text("consommation.json : tous les relevés, en chiffres bruts").clicked() {
                written::open_file(path, None);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_count_of_tokens_says_no_more_than_it_knows() {
        for (count, words) in [(0, "0"), (950, "950"), (364_226, "364\u{a0}000"), (999_600, "1,0\u{a0}M"), (3_642_260, "3,6\u{a0}M"), (32_391_690, "32\u{a0}M")] {
            assert_eq!(tokens(count), words);
        }
    }

    #[test]
    fn a_stretch_says_its_day_and_its_hours() {
        assert_eq!(when(&json!({"debut": "2026-12-26 23:30", "fin": "2026-12-27 04:30"})), Some(("26 décembre".to_owned(), "23:30 → 04:30".to_owned())));
        for broken in [json!({}), json!({"debut": "2026-00-26 23:30", "fin": "2026-12-27 04:30"}), json!({"debut": "2026-13-26 23:30", "fin": "x y"})] {
            assert_eq!(when(&broken), None, "changed by hand: skipped");
        }
    }

    #[test]
    fn the_limits_are_named_as_the_file_names_them() {
        let claude = json!([{"name": "Session", "percent": 7, "resets": "27 déc. 4:30"}, {"name": "Semaine", "percent": 21, "resets": "30 déc. 20:00"}, {"name": "Semaine · Opus", "percent": 3, "resets": ""}]);
        let antigravity = json!([{"group": "Gemini", "window": "sem.", "used": 20.0, "resets": ""}, {"group": "Gemini", "window": "5 h", "used": 75.0, "resets": ""}]);
        let all = live(&claude, &antigravity, 27);
        assert_eq!(all.iter().map(|(ai, limits)| (ai.as_str(), limits.iter().map(|l| (l.name.as_str(), l.worth)).collect::<Vec<_>>())).collect::<Vec<_>>(), [
            ("Claude", vec![("5 heures", Some("5h")), ("Semaine", Some("semaine")), ("Semaine · Opus", None)]),
            ("Antigravity Gemini", vec![("5 heures", Some("5h")), ("Semaine", Some("semaine"))])]);
        assert_eq!((all[0].1[0].again.as_str(), all[0].1[1].again.as_str(), all[0].1[2].again.as_str()), ("Repart à 4:30", "Repart le 30 déc. à 20:00", ""));
        assert_eq!(live(&Value::Null, &Value::Null, 1), []);
    }

    #[test]
    fn the_foot_leaves_out_what_was_never_used() {
        let group = |name: &str, used: f64| json!({"group": name, "window": "5 h", "used": used, "resets": ""});
        let names = |antigravity: Value| at_foot(&live(&Value::Null, &antigravity, 1)).iter().map(|plan| (plan.1.clone(), plan.2.len())).collect::<Vec<_>>();
        assert_eq!(names(Value::Null), [("Claude".to_owned(), 0), ("Antigravity".to_owned(), 0)]);
        assert_eq!(names(json!([group("Gemini", 0.0), group("Claude/GPT", 0.0)])), [("Claude".to_owned(), 0), ("Antigravity".to_owned(), 1)]);
        assert_eq!(names(json!([group("Gemini", 0.0), group("Claude/GPT", 5.0)])), [("Claude".to_owned(), 0), ("Antigravity · Gemini".to_owned(), 1), ("Antigravity · Claude/GPT".to_owned(), 1)]);
        for (again, short) in [("Repart à 4:30", "4:30"), ("Repart demain à 1:30", "demain 1:30"), ("Repart le 30 déc. à 20:00", "30 déc. 20:00"), ("Repart le 30 à 20:00", "le 30 20:00"), ("", "")] {
            assert_eq!(briefly(again), short);
        }
    }
}
