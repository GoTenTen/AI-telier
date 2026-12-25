//! Maximized, the window has no title bar: the app takes the whole screen but the
//! taskbar. The pointer against the top edge brings a bar of its own, to reduce,
//! restore or close the window; it goes away with the pointer.

use egui::{Align2, FontId, Rect, Stroke, pos2};

use super::*;

const TALL: f32 = 32.0;
const BUTTON: f32 = 46.0;
/// How long the pointer stays against the edge before the bar comes, in seconds: passing by does not call it.
const PAUSE: f64 = 0.15;
const COMING: f32 = 0.14;

#[derive(Default)]
pub(super) struct WindowBar {
    /// Whether Windows draws its own, as last asked.
    framed: Option<bool>,
    /// Since when the pointer is against the top edge.
    since: Option<f64>,
    shown: bool,
    /// It opens maximized, under its veil: since when, and how many frames it has been ready.
    veiled: Option<(Instant, u32)>,
}

/// Whatever happens, the window is seen after this long.
const VEILED_MOST: f32 = 1.5;

impl App {
    /// The window is to be maximized before it is seen: `system::veil` is on it.
    pub fn opens_maximized(mut self, yes: bool) -> Self {
        self.window_bar.veiled = yes.then(|| (Instant::now(), 0));
        self
    }

    /// Whether the window is still getting ready, unseen.
    pub(super) fn veiled(&self) -> bool {
        self.window_bar.veiled.is_some()
    }

    /// Maximizes the window under its veil, then lifts it.
    fn lift_veil(&mut self, ctx: &egui::Context, maximized: bool) {
        let framed = self.window_bar.framed;
        let Some((since, ready)) = &mut self.window_bar.veiled else { return };
        if *ready == 0 && !maximized {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        // Its title bar is gone, and it was drawn at its size.
        *ready += u32::from(maximized && framed == Some(false));
        if *ready > 3 || since.elapsed().as_secs_f32() > VEILED_MOST {
            self.window_bar.veiled = None;
            crate::system::veil(false);
        }
        ctx.request_repaint();
    }

    pub(super) fn window_bar(&mut self, ctx: &egui::Context) {
        let (maximized, minimized, now, pointer, held) = ctx.input(|i| {
            (i.viewport().maximized.unwrap_or(false), i.viewport().minimized.unwrap_or(false), i.time, i.pointer.latest_pos(), i.pointer.any_down())
        });
        self.lift_veil(ctx, maximized);
        if minimized {
            return;
        }
        if self.window_bar.framed != Some(!maximized) {
            self.window_bar.framed = Some(!maximized);
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(!maximized));
        }
        // To see it in a probe's picture: ATELIER_PROBE_BAR=1.
        let asked = self.probe.is_some() && std::env::var("ATELIER_PROBE_BAR").is_ok();
        let window = ctx.content_rect();
        let at = pointer.filter(|at| window.expand(1.0).contains(*at)).map(|at| at.y - window.top());
        let state = &mut self.window_bar;
        if !maximized {
            (state.shown, state.since) = (false, None);
        } else if state.shown {
            state.shown = at.is_some_and(|y| y <= TALL + 4.0);
        } else if at.is_some_and(|y| y < 2.0) && !held {
            let since = *state.since.get_or_insert(now);
            state.shown = now - since >= PAUSE;
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(PAUSE / 2.0));
        } else {
            state.since = None;
        }
        let shown = state.shown || asked;
        if !shown {
            state.since = state.since.filter(|_| at.is_some_and(|y| y < 2.0));
        }
        let along = ctx.animate_bool_with_time(egui::Id::new("window-bar"), shown, theme::lasts(COMING));
        if along > 0.0 {
            self.draw_window_bar(ctx, Rect::from_min_size(window.min - vec2(0.0, TALL * (1.0 - along)), vec2(window.width(), TALL)));
        }
    }

    fn draw_window_bar(&mut self, ctx: &egui::Context, bar: Rect) {
        let mut command = None;
        egui::Area::new(egui::Id::new("window-bar-area")).order(egui::Order::Tooltip).fixed_pos(bar.min).constrain(false).show(ctx, |ui| {
            let (rect, drag) = ui.allocate_exact_size(bar.size(), Sense::click_and_drag());
            let painter = ui.painter().clone();
            painter.rect_filled(rect, 0.0, theme::PANEL());
            painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::EDGE()));
            opening::logo(&painter, pos2(rect.left() + 18.0, rect.center().y), 14.0, 0.0, theme::TEXT());
            painter.text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, "Ai-telier", FontId::proportional(12.5), theme::TEXT());
            if drag.double_clicked() {
                command = Some(egui::ViewportCommand::Maximized(false));
            } else if drag.drag_started() {
                command = Some(egui::ViewportCommand::StartDrag);
            }
            let actions = [("Fermer la fenêtre", egui::ViewportCommand::Close), ("Restaurer la fenêtre", egui::ViewportCommand::Maximized(false)), ("Réduire la fenêtre", egui::ViewportCommand::Minimized(true))];
            for (nth, (label, does)) in actions.into_iter().enumerate() {
                let place = Rect::from_min_size(pos2(rect.right() - BUTTON * (nth + 1) as f32, rect.top()), vec2(BUTTON, TALL));
                let response = ui.interact(place, ui.id().with(label), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
                let closes = nth == 0;
                if response.hovered() {
                    painter.rect_filled(place, 0.0, if closes { Color32::from_rgb(196, 43, 28) } else { theme::HOVER() });
                }
                let ink = Stroke::new(1.0, if closes && response.hovered() { Color32::WHITE } else { theme::TEXT() });
                let (c, r) = (place.center(), 5.0);
                match nth {
                    0 => {
                        painter.line_segment([c - vec2(r, r), c + vec2(r, r)], ink);
                        painter.line_segment([c + vec2(-r, r), c + vec2(r, -r)], ink);
                    }
                    1 => {
                        // Two windows, one behind the other.
                        painter.rect_stroke(Rect::from_min_max(c + vec2(-r, -r + 2.0), c + vec2(r - 2.0, r)), 1.5, ink, egui::StrokeKind::Middle);
                        painter.line(vec![c + vec2(-r + 2.0, -r), c + vec2(r, -r), c + vec2(r, r - 2.0)], ink);
                    }
                    _ => { painter.hline((c.x - r)..=(c.x + r), c.y, ink); }
                }
                if response.clicked() {
                    command = Some(does);
                }
            }
        });
        if let Some(command) = command {
            self.window_bar.shown = false;
            self.window_bar.since = None;
            ctx.send_viewport_cmd(command);
        }
    }
}
