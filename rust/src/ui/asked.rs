//! What Claude asks, over the line to answer in: the question whole, its choices one under
//! the other with what they mean, and the line for any other answer. It opens over the
//! conversation, which does not move.

use std::sync::Mutex;

use egui::{FontId, Rect, Stroke, pos2};

use super::chat::{french_question, who};
use super::*;
use crate::chat::{Choice, Menu};

/// A question of a session, kept between frames.
#[derive(Default)]
pub(super) struct Asked {
    /// Choices wait for an answer, seen the last time it was drawn.
    pub waits: bool,
    /// How tall it was drawn last time.
    pub tall: f32,
    /// How tall the line to write in is, when it is the session's own.
    pub line: f32,
    /// The bottom of the chat was drawn once without a question: its height is known.
    pub rested: bool,
    /// The question put away, to read what is behind; another one opens.
    folded: Option<String>,
    /// The words of an answer that the question did not take.
    pub lost: Arc<Mutex<Option<String>>>,
}

impl Asked {
    /// An answer is being written in the question's own line.
    pub fn answering(&self) -> bool {
        Arc::strong_count(&self.lost) > 1
    }

    pub fn set_tall(&mut self, ctx: &egui::Context, tall: f32) {
        if (self.tall - tall).abs() > 0.5 {
            self.tall = tall;
            // Drawn again at its place before it is seen.
            ctx.request_discard("the question's height");
            ctx.request_repaint();
        }
    }
}

/// The colours of a question: the yellow of a wait, over the ground it is laid on.
pub(super) fn ground(under: Color32) -> Color32 {
    theme::mix(under, WAIT, 0.14)
}

pub(super) fn edge() -> Stroke {
    Stroke::new(1.0, WAIT.gamma_multiply(0.7))
}

/// The light theme needs a deeper yellow to be read.
fn ink() -> Color32 {
    if theme::is_light() { Color32::from_rgb(140, 92, 10) } else { WAIT }
}

/// What the empty line says under a question.
pub(super) fn hint(menu: &Menu) -> &'static str {
    if menu.trust() {
        "Réponds d'abord à la question…"
    } else if menu.free.is_some() { "Ou écris ta réponse…" } else { "Ou écris-lui autre chose…" }
}

/// Its usual answers, in French; the button's hint keeps its own words.
fn french_option(option: &str) -> String {
    let lower = option.to_lowercase();
    if lower == "yes" {
        "Oui".to_owned()
    } else if lower.starts_with("yes, and don't ask again") {
        "Oui, et ne plus demander".to_owned()
    } else if lower.starts_with("yes, allow all edits") {
        "Oui, pour toutes les modifications de la session".to_owned()
    } else if lower.starts_with("no, and tell claude") || lower == "no" {
        "Non".to_owned()
    } else if lower == "no, exit" {
        "Non, fermer la session".to_owned()
    } else if lower == "yes, i trust this folder" {
        "Oui, je fais confiance à ce dossier".to_owned()
    } else if lower == "submit answers" {
        "Envoyer mes réponses".to_owned()
    } else {
        option.to_owned()
    }
}

/// What a question is about, in French when it is always the same words.
fn french_about(line: &str) -> &str {
    if line.starts_with("Files here can run code without asking") { "Ses fichiers peuvent lancer du code sans demander." } else { line }
}

/// One choice, the whole width: its number, its words, what they mean.
fn row(ui: &mut egui::Ui, number: usize, choice: &Choice) -> bool {
    let (words, advised) = match choice.words.strip_suffix("(Recommended)") {
        Some(words) => (words.trim_end(), true),
        None => (choice.words.as_str(), false),
    };
    let words = french_option(words);
    let wide = ui.available_width();
    let mark = advised.then(|| ui.painter().layout_no_wrap("Conseillé".to_owned(), FontId::proportional(12.0), ink()));
    let room = wide - 42.0 - 12.0 - mark.as_ref().map_or(0.0, |mark| mark.size().x + 12.0);
    let said = ui.painter().layout(words.clone(), FontId::proportional(14.0), theme::STRONG(), room);
    let about = (!choice.about.is_empty()).then(|| ui.painter().layout(choice.about.clone(), FontId::proportional(12.5), theme::TEXT().gamma_multiply(0.8), room));
    let inside = said.size().y + about.as_ref().map_or(0.0, |about| about.size().y + 1.0);
    let (rect, response) = ui.allocate_exact_size(vec2(wide, inside.max(20.0) + 12.0), Sense::click());
    response.widget_info(|| match choice.ticked {
        Some(on) => egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, &words),
        None => egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &words),
    });
    let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), response.hovered() || response.has_focus(), theme::lasts(0.12));
    let painter = ui.painter();
    painter.rect_filled(rect, theme::round(8.0), theme::STRONG().gamma_multiply(0.08));
    painter.rect_filled(rect, theme::round(8.0), WAIT.gamma_multiply(0.24 * lit));
    let badge = Rect::from_center_size(pos2(rect.left() + 21.0, rect.center().y), vec2(20.0, 20.0));
    match choice.ticked {
        Some(on) => {
            painter.rect(badge.shrink(1.0), 5.0, if on { WAIT } else { Color32::TRANSPARENT }, Stroke::new(1.3, WAIT.gamma_multiply(0.8)), egui::StrokeKind::Inside);
            if on {
                let at = badge.center();
                painter.line(vec![at + vec2(-4.0, 0.0), at + vec2(-1.0, 3.5), at + vec2(4.5, -3.5)], Stroke::new(1.8, Color32::from_rgb(36, 26, 8)));
            }
        }
        None => {
            painter.rect_filled(badge, 6.0, theme::STRONG().gamma_multiply(0.1));
            painter.text(badge.center(), egui::Align2::CENTER_CENTER, number, FontId::proportional(12.0), theme::TEXT());
        }
    }
    let mut at = pos2(rect.left() + 42.0, rect.center().y - inside / 2.0);
    let tall = said.size().y;
    painter.galley(at, said, theme::STRONG());
    if let Some(about) = about {
        at.y += tall + 1.0;
        painter.galley(at, about, theme::TEXT());
    }
    if let Some(mark) = mark {
        painter.galley(pos2(rect.right() - 12.0 - mark.size().x, rect.center().y - mark.size().y / 2.0), mark, ink());
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let clicked = response.clicked();
    if words != choice.words && !advised {
        response.on_hover_text(&choice.words);
    }
    clicked
}

impl App {
    /// A question and its choices, `most` tall at the most. True once it is answered for good.
    pub(super) fn question(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>, menu: &Menu, most: f32, folds: bool) -> bool {
        let asked = &mut self.chats.entry(terminal.id.clone()).or_default().asked;
        let folded = folds && asked.folded.as_ref() == Some(&menu.question);
        let busy = asked.answering();
        let question = french_question(&menu.question);
        let (mut chosen, mut cancel) = (None, false);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 24.0), Layout::right_to_left(Align::Center), |ui| {
            // Escape would close the session: its "no" says so.
            if !menu.trust() {
                cancel = tiny(ui, "Annuler").on_hover_text("Ne pas répondre (Échap dans son terminal)").clicked();
            }
            if folds && tiny(ui, if folded { "Afficher" } else { "Réduire" }).on_hover_text(if folded { "Rouvrir la question" } else { "Ranger la question pour lire la discussion" }).clicked() {
                asked.folded = (!folded).then(|| menu.question.clone());
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, WAIT);
                let words = if folded {
                    question.clone()
                } else if menu.headers.len() > 1 {
                    format!("{} te demande : {}", who(terminal), menu.headers.join("  ·  "))
                } else {
                    format!("{} te demande", who(terminal))
                };
                ui.add(egui::Label::new(RichText::new(words).size(12.5).color(theme::TEXT())).truncate().selectable(false));
            });
        });
        if !folded {
            egui::ScrollArea::vertical().id_salt(("asked", &terminal.id)).max_height(most).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                if !question.is_empty() {
                    ui.add(egui::Label::new(RichText::new(question).size(15.0).color(ink())).wrap());
                }
                if !menu.about.is_empty() {
                    ui.add(egui::Label::new(RichText::new(menu.about.iter().map(|line| french_about(line)).collect::<Vec<_>>().join("\n")).monospace().size(12.0).color(theme::TEXT())).wrap());
                }
                ui.add_space(4.0);
                for (at, choice) in menu.options.iter().enumerate() {
                    // The free answer is the line under it; giving up, the button over it.
                    if menu.free == Some(at) || (choice.words == "Cancel" && menu.options[0].words == "Submit answers") {
                        continue;
                    }
                    if row(ui, at + 1, choice) {
                        chosen = Some(at);
                    }
                }
                if menu.several() {
                    ui.add_space(2.0);
                    if push_if(ui, !busy && menu.options.iter().any(|choice| choice.ticked == Some(true)), "Continuer", Look::Main).clicked() {
                        self.atelier.go_on(terminal);
                        terminal.acknowledge();
                    }
                }
            });
            // Its number does it too, when nothing is being written.
            let mine = self.bar_to.as_ref().or(self.focused.as_ref()).is_some_and(|id| *id == terminal.id);
            if mine && matches!(self.dialog, Dialog::None) && ui.memory(|m| m.focused().is_none()) {
                let typed = ui.input(|i| i.events.iter().find_map(|event| match event {
                    egui::Event::Text(text) => text.parse::<usize>().ok(),
                    _ => None,
                }));
                chosen = chosen.or(typed.and_then(|number| number.checked_sub(1)).filter(|at| *at < menu.options.len() && menu.free != Some(*at)));
            }
        }
        if cancel {
            terminal.write(b"\x1b".to_vec());
            terminal.acknowledge();
            return true;
        }
        if let Some(at) = chosen.filter(|_| !busy) {
            self.atelier.choose(terminal, menu, at);
            terminal.acknowledge();
            // A tick, or the first of several questions: more is asked.
            return !menu.several() && (menu.headers.len() < 2 || menu.options[0].words == "Submit answers");
        }
        false
    }

    /// The question of a session with its own line, or of one written to elsewhere: over the
    /// end of its conversation, with the line under it when it is there.
    pub(super) fn question_over(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>, menu: Option<&Menu>, inner: Rect, own_line: bool) {
        let open = theme::spring(ui.ctx(), egui::Id::new(("asked", &terminal.id)), menu.is_some(), theme::lasts(0.3));
        let Some(menu) = menu else { return };
        let asked = &self.chats.entry(terminal.id.clone()).or_default().asked;
        // As much as it has without a question, at the least.
        let line = if own_line { asked.line.max(40.0) } else { 0.0 };
        let (tall, line_top) = (asked.tall, inner.bottom() - line);
        let place = Rect::from_min_max(pos2(inner.left(), line_top - tall), pos2(inner.right(), inner.bottom() + 400.0));
        let shown = Rect::from_min_max(pos2(inner.left(), line_top - tall * open), inner.max).expand(8.0);
        ui.interact(shown, egui::Id::new(("asked ground", &terminal.id)), Sense::click());
        ui.painter().rect(shown, 14.0, ground(theme::CARD()), edge(), egui::StrokeKind::Inside);
        ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
            let from = ui.cursor().top();
            ui.scope(|ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(shown));
                self.question(ui, terminal, menu, inner.height() * 0.5, true);
                ui.add_space(if own_line { 4.0 } else { 0.0 });
            });
            let now_tall = ui.cursor().top() - from;
            let mut now_line = 0.0;
            if own_line {
                now_line = ui.scope(|ui| if self.composer(ui, terminal, Some(menu)) {
                    self.answer_draft(terminal, Some(menu));
                }).response.rect.height();
            }
            let asked = &mut self.chats.entry(terminal.id.clone()).or_default().asked;
            asked.set_tall(ui.ctx(), now_tall);
            if own_line && (asked.line - now_line).abs() > 0.5 {
                asked.line = now_line;
                ui.ctx().request_repaint();
            }
        });
    }

    /// Sends what is written: as the answer when the question takes one, or as a message
    /// once the menu is closed, which would take the words as keys. False when it has to wait.
    pub(super) fn answer_draft(&mut self, terminal: &Arc<Terminal>, menu: Option<&Menu>) -> bool {
        let Some(menu) = menu else {
            self.send_draft(terminal);
            return true;
        };
        let chat = self.chats.entry(terminal.id.clone()).or_default();
        // Closing the question of trust would close the session: the words wait in the line.
        if menu.trust() || chat.asked.answering() || self.after_menu.is_some() {
            return false;
        }
        if menu.free.is_some() && chat.pictures.is_empty() {
            let text = std::mem::take(&mut chat.draft);
            self.atelier.answer_freely(terminal, menu, text.trim(), chat.asked.lost.clone());
        } else {
            terminal.write(b"\x1b".to_vec());
            self.after_menu = Some((terminal.id.clone(), Instant::now()));
        }
        terminal.acknowledge();
        true
    }
}
