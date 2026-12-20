//! How far a session is, on the thin line its card already has: the line fills as
//! the steps are done, and a soft neon shadow goes along it, up to a small dot
//! where the work is, or all along once everything is done.
//!
//! Turned off in the settings ("progress"), the cards are as they were without it.

use egui::{FontId, Rangef, Stroke, pos2};

use super::*;
use crate::steps::Steps;

const THICK: f32 = 1.5;
/// Half the shadow's width and height, going to the dot and once done.
const SHADOW: egui::Vec2 = vec2(44.0, 10.0);
const DONE_SHADOW: egui::Vec2 = vec2(58.0, 10.0);
/// The part of a trip spent going; the rest, it has faded at the end.
const GOING: f64 = 0.82;

/// How long one trip takes on a line this long, in seconds: slower once done.
fn trip(length: f32, done: bool) -> f64 {
    if done { 4.0 + length as f64 / 260.0 } else { 1.9 + length as f64 / 280.0 }
}

/// Where the shadow is on its way, from 0 to 1, and how strong.
fn shadow(time: f64, trip: f64) -> (f32, f32) {
    let phase = time.rem_euclid(trip) / trip;
    let strength = (phase / 0.18).min((GOING - phase) / 0.14).clamp(0.0, 1.0);
    ((phase / GOING).min(1.0) as f32, strength as f32)
}

/// The colour of the count, to be read on both themes.
fn ink(steps: &Steps) -> Color32 {
    let colour = if steps.finished() { OK } else { theme::ACCENT() };
    if theme::is_light() { theme::mix(colour, theme::TEXT(), 0.35) } else { colour }
}

/// The line across a card, in place of its plain one. `time` is 0 with nothing
/// moving; the shadow goes to the dot only while the session works.
pub(super) fn progress_line(painter: &egui::Painter, across: Rangef, y: f32, steps: &Steps, working: bool, time: f64) {
    let (colour, done) = (if steps.finished() { OK } else { theme::ACCENT() }, steps.finished());
    let end = across.min + across.span() * steps.part();
    let length = end - across.min;
    painter.hline(across, y, Stroke::new(THICK, theme::EDGE()));
    let moving = time > 0.0 && (done || working);
    let (along, strength) = if moving { shadow(time, trip(length, done)) } else { (0.0, 0.0) };
    if moving && length > 1.0 {
        // Behind the line, which stays as thin: only its shadow is seen going, never past its ends.
        let clip = painter.clip_rect();
        let within = egui::Rect::from_x_y_ranges(across, clip.y_range()).intersect(clip);
        theme::halo(&painter.with_clip_rect(within), pos2(across.min + length * along, y), if done { DONE_SHADOW } else { SHADOW }, colour, 0.7 * strength);
    }
    painter.hline(across.min..=end, y, Stroke::new(THICK, theme::mix(colour, theme::EDGE(), 0.18)));
    if !done {
        // The dot lights up as the shadow comes to it.
        let lit = if moving { ((along - 0.8) / 0.2).clamp(0.0, 1.0) * strength.max(0.25) } else { 0.0 };
        let dot = pos2(end.max(across.min + 3.0), y);
        theme::glow(painter, dot, 9.0 + 4.0 * lit, colour, 0.35 + 0.5 * lit);
        painter.circle_filled(dot, 2.8, theme::mix(colour, theme::STRONG(), 0.45));
    }
}

impl App {
    /// How far a session is, from its view; nothing when the player turned it off.
    pub(super) fn steps_of(&self, view: &Value) -> Option<Steps> {
        if self.state["settings"]["progress"] == "off" {
            return None;
        }
        Steps::read(&view["spent"]["steps"])
    }

    /// What it is on and how far, in words, for a session's top bar.
    pub(super) fn steps_words(&self, ui: &mut egui::Ui, steps: &Steps) {
        if !steps.title.is_empty() {
            let (title, cut) = elide_plain(&steps.title, 36);
            let label = ui.label(RichText::new(title).small().color(theme::TEXT()));
            if cut {
                label.on_hover_text(&steps.title);
            }
        }
        ui.label(RichText::new(steps.count()).small().color(ink(steps))).on_hover_text("Les étapes que l'agent coche lui-même");
    }

    /// Side by side, between a session's buttons and its discussion: the line, then the words.
    pub(super) fn steps_row(&self, ui: &mut egui::Ui, steps: &Steps, working: bool) {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        let time = self.progress_time(ui.ctx(), working);
        progress_line(ui.painter(), row.x_range(), row.top() + 6.0, steps, working, time);
        let words = row.with_min_y(row.top() + 11.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(words).layout(Layout::left_to_right(Align::Center)), |ui| self.steps_words(ui, steps));
    }

    /// The time the shadow goes by, asking for frames close enough while it goes fast.
    pub(super) fn progress_time(&self, ctx: &egui::Context, working: bool) -> f64 {
        let time = self.drift(ctx);
        if time > 0.0 && working {
            Clock::of(ctx).again(ctx, LOGO_FRAME);
        }
        time
    }

    /// The count at the right of a line of a team card. Returns the room it took.
    pub(super) fn steps_count(&self, painter: &egui::Painter, right: egui::Pos2, steps: &Steps) -> f32 {
        painter.text(right, egui::Align2::RIGHT_CENTER, steps.count(), FontId::proportional(11.5), ink(steps)).width() + 8.0
    }

    /// The choice in the settings.
    pub(super) fn progress_choice(&mut self, ui: &mut egui::Ui) {
        let mut shown = self.state["settings"]["progress"] != "off";
        if ui.checkbox(&mut shown, "Trait d'avancement").on_hover_text("Sur chaque session, un trait se remplit avec les étapes que l'agent coche. Éteint, il disparaît partout.").changed() {
            let value = if shown { "on" } else { "off" };
            self.setting("progress", value);
            self.state["settings"]["progress"] = Value::String(value.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shadow_goes_from_one_end_to_the_other_and_fades() {
        let long = trip(600.0, false);
        assert!(trip(600.0, true) > long, "calmer once done");
        assert_eq!(shadow(0.0, long).1, 0.0);
        assert!(shadow(long * 0.5, long).1 > 0.99);
        assert!(shadow(long * 0.9, long) == (1.0, 0.0), "gone at the end");
        let mut last = 0.0;
        for step in 0..100 {
            let (along, strength) = shadow(long * step as f64 / 100.0, long);
            assert!(along >= last && (0.0..=1.0).contains(&along) && (0.0..=1.0).contains(&strength));
            last = along;
        }
    }
}
