//! The home page once something is open or can be taken up again: what waits for the
//! player first, then what goes on, as cards that say how far it is, then what is paused.

use egui::{Align2, FontId, Rect, Stroke, pos2};

use super::progress::{ink, progress_line};
use super::roulette::{Face, Open, logo};
use super::sign::Sign;
use super::team::{Member, line, wait_ink};
use super::*;

/// The widest it goes, and what is between two cards and between two groups.
const WIDEST: f32 = 760.0;
const GAP: f32 = 12.0;
const APART: f32 = 32.0;
const START: f32 = 36.0;
const HEADING: f32 = 32.0;
const ASKING: f32 = 68.0;
const CARD: f32 = 72.0;
const ROW: f32 = 40.0;

/// The question a message ends on, alone: its last sentence with a "?".
fn question_in(words: &str) -> Option<String> {
    let words = words.replace(['*', '`'], "");
    let end = words.rfind('?')?;
    let before = &words[..end];
    let start = before.char_indices().rev().find(|(at, sign)| {
        *sign == '\n' || (matches!(sign, '.' | '!' | '?' | ':') && before[at + sign.len_utf8()..].starts_with(char::is_whitespace))
    }).map_or(0, |(at, sign)| at + sign.len_utf8());
    let question = words[start..=end].trim().trim_start_matches(['-', '#', '>', ' ']).to_owned();
    (question.chars().count() > 2).then_some(question)
}

/// A session's sign keeps its place whichever card it is on.
fn who(face: &Face) -> egui::Id {
    egui::Id::new(("session sign", format!("{:?}", face.pane)))
}

/// A group's name and how many it has.
pub(super) fn heading(painter: &egui::Painter, at: egui::Pos2, name: &str, count: &str) {
    let end = painter.text(at, Align2::LEFT_CENTER, name, theme::bold(16.0), theme::TEXT());
    painter.text(end.right_center() + vec2(8.0, 0.5), Align2::LEFT_CENTER, count, FontId::proportional(14.0), theme::WEAK());
}

/// One line of a panel with several: its light under the pointer, rounded only at the panel's ends,
/// and the thin line over it.
pub(super) fn panel_row(painter: &egui::Painter, rect: Rect, radius: f32, (first, last): (bool, bool), lit: f32) {
    if lit > 0.0 {
        let round = |end: bool| if end { radius as u8 } else { 0 };
        painter.rect_filled(rect.shrink(1.0), egui::CornerRadius { nw: round(first), ne: round(first), sw: round(last), se: round(last) }, theme::HOVER().gamma_multiply(0.7 * lit));
    }
    if !first {
        painter.hline(rect.x_range().shrink(1.0), rect.top(), Stroke::new(1.0, theme::EDGE().gamma_multiply(0.6)));
    }
}

impl App {
    pub(super) fn home(&mut self, ui: &mut egui::Ui, lately: Vec<(bool, Value)>, paused: usize) {
        let terminals: Vec<Arc<Terminal>> = self.atelier.terminals().into_iter().filter(|t| t.spec.kind != "login").collect();
        let agents = self.atelier.agents();
        let members = self.members(ui.ctx(), &Open { terminals: &terminals, agents: &agents, blender: false });
        let (asking, going): (Vec<Member>, Vec<Member>) = members.into_iter().partition(|m| m.face.asking);
        let open = asking.len() + going.len();

        let room = ui.max_rect();
        let wide = (room.width() - 24.0).min(WIDEST);
        // The ways to start, on one line when they fit.
        let widths: Vec<f32> = STARTS.iter().map(|(_, name, _)| ui.painter().layout_no_wrap((*name).to_owned(), egui::TextStyle::Button.resolve(ui.style()), theme::TEXT()).size().x + 48.0).collect();
        let line_of = widths.iter().sum::<f32>() + 8.0 * (widths.len() - 1) as f32;
        let on_one_line = line_of <= wide;
        let starts = if on_one_line { START } else { 2.0 * START + 8.0 };
        let columns = if wide >= 560.0 { 2 } else { 1 };
        let lines = going.len().div_ceil(columns);
        let cards = asking.len() as f32 * (ASKING + GAP) + lines as f32 * (CARD + GAP) - GAP;
        let below = 32.0 + 24.0 + starts + if open > 0 { APART + HEADING + cards } else { 0.0 }
            + if lately.is_empty() { 0.0 } else { APART + HEADING + lately.len() as f32 * ROW };
        // The logo only where there is room for it.
        let top = if room.height() >= below + 150.0 { 124.0 } else { 0.0 };
        egui::ScrollArea::vertical().id_salt("home").auto_shrink([false, false]).show(ui, |ui| {
            let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), (below + top + 24.0).max(room.height() - 4.0)), Sense::hover());
            let middle = area.center().x;
            let left = middle - wide / 2.0;
            let mut y = area.top() + ((area.height() - below - top) / 2.0).max(8.0);
            if top > 0.0 {
                self.floating_logo(ui, pos2(middle, y + 50.0));
                y += top;
            }
            ui.painter().text(pos2(middle, y), Align2::CENTER_TOP, "On reprend où ?", theme::bold(24.0), theme::TEXT());
            y += 56.0;
            let mut x = middle - line_of / 2.0;
            for (at, (glyph, name, hint)) in STARTS.iter().enumerate() {
                let place = if on_one_line {
                    x += widths[at] + 8.0;
                    Rect::from_min_size(pos2(x - widths[at] - 8.0, y), vec2(widths[at], START))
                } else {
                    let half = (wide - 8.0) / 2.0;
                    Rect::from_min_size(pos2(left + (at % 2) as f32 * (half + 8.0), y + (at / 2) as f32 * (START + 8.0)), vec2(half, START))
                };
                let look = if at == 0 { Look::Main } else { Look::Plain };
                let button = ui.scope_builder(egui::UiBuilder::new().id_salt(("start", at)).max_rect(place), |ui| sized_button(ui, Some(*glyph), name, look, Some(place.width()), START)).inner;
                button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Commencer : {name}")));
                if button.on_hover_text(*hint).clicked() {
                    self.start(ui.ctx(), at);
                }
            }
            y += starts;

            let mut chosen = None;
            if open > 0 {
                y += APART;
                heading(ui.painter(), pos2(left, y + 12.0), "En cours", &open.to_string());
                y += HEADING;
                for member in &asking {
                    if self.asking_card(ui, Rect::from_min_size(pos2(left, y), vec2(wide, ASKING)), member, &terminals) {
                        chosen = Some(member.face.pane.clone());
                    }
                    y += ASKING + GAP;
                }
                let width = (wide - GAP * (columns as f32 - 1.0)) / columns as f32;
                for (at, member) in going.iter().enumerate() {
                    let corner = pos2(left + (at % columns) as f32 * (width + GAP), y + (at / columns) as f32 * (CARD + GAP));
                    if self.going_card(ui, Rect::from_min_size(corner, vec2(width, CARD)), member) {
                        chosen = Some(member.face.pane.clone());
                    }
                }
                y += lines as f32 * (CARD + GAP) - GAP;
            }
            match chosen {
                Some(Pane::Terminal(id)) => self.reveal_terminal(&id),
                Some(Pane::Agent(id)) => {
                    self.go(Tab::Work, None);
                    self.reveal = Some(format!("a-{id}"));
                }
                _ => {}
            }
            if !lately.is_empty() {
                y += APART;
                let count = if paused > lately.len() { format!("les {} dernières sur {paused}", lately.len()) } else { paused.to_string() };
                heading(ui.painter(), pos2(left, y + 12.0), "En pause", &count);
                y += HEADING;
                self.paused_panel(ui, Rect::from_min_size(pos2(left, y), vec2(wide, lately.len() as f32 * ROW)), &lately);
            }
        });
    }

    /// The whole width, in the colour of a wait: a session that asks the player something.
    fn asking_card(&self, ui: &mut egui::Ui, rect: Rect, member: &Member, terminals: &[Arc<Terminal>]) -> bool {
        let face = &member.face;
        let terminal = terminals.iter().find(|t| Pane::Terminal(t.id.clone()) == face.pane);
        let question = terminal.and_then(|terminal| match crate::chat::menu(&terminal.screen_text()) {
            Some(menu) if !menu.question.is_empty() => Some(chat::french_question(&menu.question)),
            Some(_) => None,
            None => Some(terminal.last_words.lock().unwrap().clone()).filter(|words| words.question).and_then(|words| question_in(&words.text)),
        });
        let response = ui.interact(rect, egui::Id::new(("home asking", &face.name, format!("{:?}", face.pane))), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Répondre : {}", face.name)));
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
        let painter = ui.painter();
        glass::slab(painter, rect, theme::round(10.0), theme::mix(theme::CARD(), WAIT, 0.16 + 0.08 * lit), Stroke::new(1.0, WAIT.gamma_multiply(0.7 + 0.3 * lit)));
        logo(painter, pos2(rect.left() + 28.0, rect.center().y), 24.0, &face.kind);
        // The button is the card's: a click anywhere answers.
        let words = painter.layout_no_wrap("Répondre".to_owned(), theme::bold(14.0), Color32::from_rgb(36, 26, 8));
        let button = Rect::from_center_size(pos2(rect.right() - 16.0 - (words.size().x + 32.0) / 2.0, rect.center().y), vec2(words.size().x + 32.0, START));
        painter.rect_filled(button, theme::pill(button, 7.0), theme::mix(WAIT, Color32::WHITE, 0.18 * lit));
        painter.galley(button.center() - words.size() / 2.0, words, Color32::BLACK);
        let (x, space) = (rect.left() + 56.0, button.left() - rect.left() - 72.0);
        let name = line(painter, &face.name, theme::bold(16.0), theme::TEXT(), space);
        painter.galley(pos2(x, rect.center().y - 2.0 - name.size().y), name, theme::TEXT());
        let says = question.map_or_else(|| "Te pose une question".to_owned(), |question| format!("Te pose une question : « {question} »"));
        let says = line(painter, &says, FontId::proportional(13.0), wait_ink(), space - 22.0);
        let below = rect.center().y + 3.0;
        self.sign(ui.painter(), who(face), pos2(x + 8.0, below + says.size().y / 2.0 + 0.5), 16.0, Sign::Asks);
        ui.painter().galley(pos2(x + 22.0, below), says, wait_ink());
        response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    /// A session that goes on, or has finished: what it does, for how long, and how far it is.
    fn going_card(&self, ui: &mut egui::Ui, rect: Rect, member: &Member) -> bool {
        let face: &Face = &member.face;
        let response = ui.interact(rect, egui::Id::new(("home going", format!("{:?}", face.pane))), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Y aller : {}", face.name)));
        let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
        let time = self.progress_time(ui.ctx(), face.working);
        let painter = ui.painter();
        glass::slab(painter, rect, theme::round(10.0), theme::mix(theme::CARD(), theme::HOVER(), lit), Stroke::new(1.0, theme::mix(theme::EDGE(), theme::ACCENT(), 0.6 * lit)));
        let y = rect.top() + 29.0;
        logo(painter, pos2(rect.left() + 26.0, y), 20.0, &face.kind);
        self.sign(ui.painter(), who(face), pos2(rect.right() - 24.0, y), 16.0, member.sign());
        // How many steps are done, before its sign.
        let mut count = Rect::from_center_size(pos2(rect.right() - 24.0, y), vec2(16.0, 16.0));
        if let Some(steps) = &face.steps {
            count = painter.text(pos2(rect.right() - 40.0, y), Align2::RIGHT_CENTER, steps.count(), FontId::proportional(14.0), ink(steps));
        }
        let (x, space) = (rect.left() + 48.0, count.left() - rect.left() - 60.0);
        let name = line(painter, &face.name, theme::bold(14.0), theme::TEXT(), space);
        painter.galley(pos2(x, y - 1.0 - name.size().y), name, theme::TEXT());
        let mut doing = member.doing.split(" · ").next().unwrap_or("").to_owned();
        if member.worked > 0 {
            doing = format!("{doing} · {}", duration(member.worked));
        }
        let doing = line(painter, &doing, FontId::proportional(12.0), theme::WEAK(), space);
        painter.galley(pos2(x, y + 2.0), doing, theme::WEAK());
        let across = egui::Rangef::new(rect.left() + 16.0, rect.right() - 16.0);
        match &face.steps {
            Some(steps) => progress_line(painter, across, rect.bottom() - 15.0, steps, face.working, time),
            None => { painter.hline(across, rect.bottom() - 15.0, Stroke::new(1.5, theme::EDGE())); }
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    /// The last discussions closed, a thin line each in one panel.
    fn paused_panel(&mut self, ui: &mut egui::Ui, rect: Rect, lately: &[(bool, Value)]) {
        let radius = theme::round(10.0);
        glass::slab(ui.painter(), rect, radius, theme::CARD(), Stroke::new(1.0, theme::EDGE()));
        for (at, (task, entry)) in lately.iter().enumerate() {
            let name = entry[if *task { "title" } else { "name" }].as_str().unwrap_or("");
            let (folder, more) = self.works_in(*task, entry);
            let row = Rect::from_min_size(rect.min + vec2(0.0, at as f32 * ROW), vec2(rect.width(), ROW));
            let response = ui.interact(row, egui::Id::new(("home paused", at)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Reprendre : {name}, dans {folder}")));
            let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered(), theme::lasts(0.15));
            let painter = ui.painter();
            panel_row(painter, row, radius, (at == 0, at + 1 == lately.len()), lit);
            let y = row.center().y;
            self.sign(ui.painter(), response.id, pos2(row.left() + 20.0, y), 16.0, Sign::Paused);
            let verb = painter.text(pos2(row.right() - 16.0, y), Align2::RIGHT_CENTER, "Reprendre", FontId::proportional(14.0), theme::mix(theme::ACCENT(), theme::TEXT(), 0.25 + 0.5 * lit));
            let when = painter.text(pos2(verb.left() - 12.0, y), Align2::RIGHT_CENTER, pages::day_of(entry["used"].as_f64().unwrap_or(0.0)), FontId::proportional(12.0), theme::WEAK());
            let name = line(painter, name, FontId::proportional(14.0), theme::TEXT(), when.left() - row.left() - 50.0);
            painter.galley(pos2(row.left() + 38.0, y - name.size().y / 2.0), name, theme::TEXT());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{folder}\n{more}")).clicked() {
                if *task { self.open_task(entry) } else { self.resume_free(entry["id"].as_str().unwrap_or("")) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_is_said_alone() {
        let said = |words: &str| question_in(words).unwrap_or_default();
        assert_eq!(said("C'est fait. Je garde l'ancienne caméra ?"), "Je garde l'ancienne caméra ?");
        assert_eq!(said("Deux choix :\n- **A** ou `B` ? Dis-moi."), "A ou B ?");
        assert_eq!(said("Je lis v1.2 avant ?"), "Je lis v1.2 avant ?");
        assert_eq!(said("Voilà."), "");
    }
}
