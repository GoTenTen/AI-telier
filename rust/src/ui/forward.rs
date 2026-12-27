//! One of the team brought forward: its card comes to the middle, grows, and holds
//! the end of what it said with a line to answer, without its whole conversation.

use egui::{FontId, Rect, Stroke, pos2};

use super::chat::{choices, markdown};
use super::roulette::logo;
use super::team::{Member, line, short_count, wait_ink};
use super::*;

/// How long the card takes to come, and to go back.
const COMING: f32 = 0.3;
const WIDE: f32 = 470.0;
/// How dark the rest of the team gets.
const VEIL: f32 = 0.66;
/// How long a menu gets to close before the answer written instead of it goes.
const MENU_CLOSES: f32 = 4.0;

/// The card brought forward.
pub(super) struct Forward {
    /// Its session.
    pub id: String,
    /// On its way back otherwise.
    open: bool,
    /// How tall its content was drawn last time.
    tall: f32,
}

impl App {
    pub(super) fn bring_forward(&mut self, terminal: &Terminal) {
        self.forward = Some(Forward { id: terminal.id.clone(), open: true, tall: 220.0 });
        // A menu answers to its own buttons first.
        if !crate::atelier::stopped_on_a_question(terminal) {
            self.chats.entry(terminal.id.clone()).or_default().focus_draft = true;
        }
    }

    fn send_back(&mut self, terminal: &Terminal) {
        if let Some(forward) = &mut self.forward {
            forward.open = false;
        }
        terminal.acknowledge();
    }

    /// How far the card has come, from 0 to 1. Called every frame, so that it starts from 0.
    pub(super) fn forward_along(&mut self, ctx: &egui::Context) -> f32 {
        let open = self.forward.as_ref().is_some_and(|forward| forward.open);
        let time = if !self.moving() { 0.0 } else { COMING };
        let along = ctx.animate_bool_with_time(egui::Id::new("team-forward"), open, time);
        if along == 0.0 && !open {
            self.forward = None;
        }
        along
    }

    /// Draws the card on its way from its place in the team, or in the middle, over the rest.
    pub(super) fn forward_card(&mut self, ui: &mut egui::Ui, whole: Rect, from: Rect, member: &Member, terminal: &Arc<Terminal>) {
        let along = self.forward_along(ui.ctx());
        let Some(forward) = &self.forward else { return };
        let (open, tall) = (forward.open, forward.tall);
        let eased = egui::emath::easing::cubic_out(along);
        let face = &member.face;
        // Up to the window's top: the choice of views is above the team, with nothing else there.
        let window = ui.ctx().content_rect();
        let dark = whole.expand(8.0).with_min_y(window.top()).intersect(window);
        let behind = ui.interact(dark, egui::Id::new("team-behind"), Sense::click());
        ui.painter().with_clip_rect(dark).rect_filled(dark, 0.0, theme::DEEP().gamma_multiply(VEIL * eased));
        let size = vec2(WIDE.min(whole.width() - 24.0), tall.min(whole.height() - 24.0));
        let place = Rect::from_center_size(whole.center(), size);
        let card = Rect::from_min_max(from.min.lerp(place.min, eased), from.max.lerp(place.max, eased));
        let edge = if face.asking { WAIT } else if member.finished { OK } else { theme::ACCENT() };
        for ring in 0..7 {
            let out = 1.6 * ring as f32;
            let lit = 0.3 * eased * (1.0 - ring as f32 / 7.0).powi(2);
            ui.painter().rect_stroke(card.expand(out), 12.0 + out, Stroke::new(1.7, edge.gamma_multiply(lit)), egui::StrokeKind::Outside);
        }
        ui.painter().rect(card, 12.0, theme::CARD(), Stroke::new(1.2, edge), egui::StrokeKind::Inside);
        let over = ui.interact(card, egui::Id::new("team-forward-card"), Sense::click());
        over.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("Fiche : {}", face.name)));

        let (mut close, mut answered, mut whole_talk) = (behind.clicked(), false, false);
        close |= matches!(self.dialog, Dialog::None) && ui.input(|i| i.key_pressed(egui::Key::Escape));
        let screen = if terminal.alive() { terminal.screen_text() } else { String::new() };
        let menu = crate::chat::menu(&screen);
        let elsewhere = menu.is_none() && crate::terminal::asks_the_player(&screen);
        // Laid out where it ends up, and shown as the card opens over it.
        let inner = Rect::from_min_size(card.min, size).shrink2(vec2(18.0, 15.0)).with_max_y(card.top() + 2000.0);
        let content = ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)), |ui| {
            ui.set_clip_rect(card.shrink(1.0).intersect(ui.clip_rect()));
            ui.set_opacity(((along - 0.55) / 0.45).clamp(0.0, 1.0));
            ui.set_width(inner.width());
            let (head, _) = ui.allocate_exact_size(vec2(inner.width(), 38.0), Sense::hover());
            logo(ui.painter(), pos2(head.left() + 12.0, head.center().y), 24.0, &face.kind);
            let room = head.width() - 34.0 - 36.0;
            let name = line(ui.painter(), &face.name, theme::bold(15.0), theme::TEXT(), room);
            ui.painter().galley(pos2(head.left() + 34.0, head.top()), name, theme::TEXT());
            let mut about: Vec<String> = [member.role, &face.model].into_iter().filter(|words| !words.is_empty()).map(str::to_owned).collect();
            if member.spent.is_some() {
                about.push(format!("{} tokens", short_count(member.tokens())));
            }
            about.push(duration(member.worked));
            let about = line(ui.painter(), &about.join(" · "), FontId::proportional(12.0), theme::WEAK(), room);
            ui.painter().galley(pos2(head.left() + 34.0, head.top() + 21.0), about, theme::WEAK());
            let cross = Rect::from_center_size(pos2(head.right() - 13.0, head.top() + 13.0), vec2(26.0, 26.0));
            let response = ui.interact(cross, egui::Id::new("team-forward-close"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Refermer la fiche"));
            if response.hovered() {
                ui.painter().rect_filled(cross, 7.0, theme::HOVER());
            }
            for side in [-1.0, 1.0] {
                let arm = vec2(4.5, 4.5 * side);
                ui.painter().line_segment([cross.center() - arm, cross.center() + arm], Stroke::new(1.4, theme::WEAK()));
            }
            close |= response.on_hover_text("Refermer (Échap)").clicked();
            ui.add_space(8.0);

            let words = terminal.last_words.lock().unwrap().text.clone();
            if menu.is_none() && !elsewhere {
                if face.life == roulette::Life::Working && words.is_empty() {
                    ui.horizontal(|ui| {
                        busy(ui);
                        ui.add(egui::Label::new(&member.doing).truncate());
                    });
                } else if words.is_empty() {
                    ui.weak(if terminal.alive() { "Rien à te dire pour l'instant." } else { "Session fermée." });
                } else {
                    egui::ScrollArea::vertical().id_salt("team-forward-words").max_height((whole.height() - 250.0).max(90.0)).auto_shrink([false, true]).show(ui, |ui| {
                        markdown(ui, &words, theme::TEXT(), &terminal.spec.folder);
                    });
                }
                ui.add_space(12.0);
            }
            if let Some(menu) = &menu {
                answered |= choices(ui, terminal, menu);
                ui.add_space(10.0);
            }
            if elsewhere {
                ui.label(RichText::new("Sa question ne peut s'afficher que dans son terminal.").color(wait_ink()));
                ui.add_space(6.0);
                if push(ui, "Répondre dans le terminal").clicked() {
                    self.chats.entry(terminal.id.clone()).or_default().terminal = true;
                    whole_talk = true;
                }
            } else if terminal.alive() {
                // What is pasted or dictated is for this line too.
                self.bar_to = Some(terminal.id.clone());
                if self.composer(ui, terminal) && open && self.after_menu.is_none() {
                    if menu.is_some() {
                        // Its menu would take the words as keys: closed first.
                        terminal.write(b"\x1b".to_vec());
                        self.after_menu = Some((terminal.id.clone(), Instant::now()));
                    } else {
                        self.send_draft(terminal);
                    }
                    answered = true;
                }
            }
            ui.add_space(8.0);
            let link = ui.add(egui::Label::new(RichText::new("Voir toute la discussion").size(12.5).color(theme::WEAK()).underline()).sense(Sense::click()));
            link.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Voir toute la discussion"));
            whole_talk |= link.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        }).response.rect.height() + 30.0;

        if let Some(forward) = &mut self.forward && (forward.tall - content).abs() > 0.5 {
            forward.tall = content;
            ui.ctx().request_repaint();
        }
        if !open {
            return;
        }
        if whole_talk {
            self.forward = None;
            self.reveal_terminal(&terminal.id);
        } else if answered {
            // Answered: nothing more is asked until it speaks again.
            *terminal.last_words.lock().unwrap() = Default::default();
            self.send_back(terminal);
        } else if close {
            self.send_back(terminal);
        }
    }

    /// Sends the answer written instead of a menu's choices, once that menu is closed.
    pub(super) fn answer_after_menu(&mut self, ctx: &egui::Context) {
        let Some((id, since)) = self.after_menu.clone() else { return };
        let waited = since.elapsed().as_secs_f32();
        let terminal = self.atelier.terminals().into_iter().find(|t| t.id == id && t.alive());
        match terminal {
            Some(terminal) if waited < MENU_CLOSES => {
                if waited > 0.25 && !crate::atelier::stopped_on_a_question(&terminal) {
                    self.after_menu = None;
                    self.send_draft(&terminal);
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(80));
                }
            }
            Some(_) => {
                self.after_menu = None;
                self.notice = "Sa question est encore ouverte : choisis une réponse. Ton message est gardé dans sa ligne.".to_owned();
            }
            None => self.after_menu = None,
        }
    }
}
