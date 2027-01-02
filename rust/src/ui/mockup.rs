//! A mock-up a session made, beside its discussion: its card in the chat, and the panel
//! at the right where the page lives.
//!
//! The page is a window of its own, over ours (`page.rs`): a menu, a hint or a dialog that
//! comes over it would be hidden. When one does, a picture of the page takes its place, and
//! the page itself comes back after.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use egui::{Align2, FontId, Rect, Stroke, pos2};

use super::*;
use crate::page::{Page, Place, is_page};

/// The share of the room the page takes, and the least left to the discussion.
const SHARE: f32 = 0.58;
const LEAST: f32 = 400.0;
const GAP: f32 = 10.0;
const HEAD: f32 = 52.0;
const CORNER: f32 = 10.0;
/// How long it takes to come in.
const COMES: f32 = 0.28;
/// How long the picture of the page is waited for before what is over it shows anyway.
const PATIENCE: std::time::Duration = std::time::Duration::from_millis(400);
/// The card in the chat.
const CARD: egui::Vec2 = vec2(430.0, 78.0);

type Png = Arc<Mutex<Option<Option<Vec<u8>>>>>;

pub(super) struct Mockup {
    pub file: PathBuf,
    title: String,
    /// It takes the whole room, the discussion hidden.
    big: bool,
    page: Option<Page>,
    /// Where it goes in this frame, when it is seen.
    place: Option<Rect>,
    changed: Option<SystemTime>,
    looked: Instant,
    /// Its picture, asked for since, for when something is over it.
    asked: Option<Instant>,
    png: Png,
    picture: Option<egui::TextureHandle>,
    problem: Option<String>,
    /// The page to go back to once it is closed, when no session showed it.
    back: Option<Tab>,
}

impl Mockup {
    /// In the whole room, and back to `tab` once closed.
    pub(super) fn whole(&mut self, tab: Tab) {
        (self.big, self.back) = (true, Some(tab));
    }
}

fn changed(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|about| about.modified()).ok()
}

/// How long ago, in a few words.
fn ago(seconds: u64) -> String {
    match seconds {
        0..60 => "mise à jour à l'instant".to_owned(),
        60..3600 => format!("mise à jour il y a {} min", seconds / 60),
        3600..86_400 => format!("mise à jour il y a {} h", seconds / 3600),
        _ => format!("mise à jour il y a {} j", seconds / 86_400),
    }
}

/// Asks for a page to be shown, from anywhere that draws.
pub(super) fn ask(ctx: &egui::Context, file: PathBuf, title: String) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("mockup asked"), (file, title)));
}

/// A session's card for a page it made. The page is still a file of its own: gone, the card says so.
/// True when it is clicked.
pub(super) fn card(ui: &mut egui::Ui, title: &str, file: &Path, shown: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(CARD.x), CARD.y), Sense::hover());
    // Looked at once a second at most: the disk is not read at each frame.
    let kept = egui::Id::new(("mockup card", file));
    let now = ui.input(|i| i.time);
    let (at, since) = ui.data(|d| d.get_temp::<(f64, Option<SystemTime>)>(kept)).filter(|(at, _)| now - at < 1.0)
        .unwrap_or_else(|| (now, if is_page(file) { changed(file) } else { None }));
    ui.data_mut(|d| d.insert_temp(kept, (at, since)));
    let response = ui.interact(rect, ui.id().with(("mockup", file, rect.top() as i32)), if since.is_some() { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, since.is_some(), format!("Ouvrir la maquette : {title}")));
    let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), (response.hovered() && since.is_some()) || shown, theme::lasts(0.15));
    let painter = ui.painter();
    glass::slab(painter, rect, theme::round(12.0), theme::CARD(), Stroke::new(1.0, theme::mix(theme::EDGE(), theme::ACCENT(), lit)));
    // A little page.
    let page = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(88.0, CARD.y - 20.0));
    painter.rect_filled(page, 7.0, Color32::from_rgb(240, 239, 235));
    let inner = page.shrink(6.0);
    painter.rect_filled(inner.with_max_y(inner.center().y - 2.0), 3.0, theme::ACCENT());
    for part in 0..3 {
        let wide = (inner.width() - 8.0) / 3.0;
        let left = inner.left() + part as f32 * (wide + 4.0);
        painter.rect_filled(Rect::from_min_max(pos2(left, inner.center().y + 2.0), pos2(left + wide, inner.bottom())), 3.0, theme::ACCENT().gamma_multiply(0.35));
    }
    let word = match (since, shown) {
        (None, _) => "",
        (_, true) => "Ouverte",
        _ => "Ouvrir",
    };
    let word = painter.text(pos2(rect.right() - 16.0, rect.center().y), Align2::RIGHT_CENTER, word, theme::bold(13.0), theme::ACCENT());
    let x = page.right() + 14.0;
    let (name, _) = elide(ui, title, &theme::bold(14.0), word.left() - x - 10.0);
    painter.text(pos2(x, rect.center().y - 1.0), Align2::LEFT_BOTTOM, name, theme::bold(14.0), theme::TEXT());
    let under = since.map_or_else(|| "Le fichier n'est plus là".to_owned(), |since| format!("Maquette, {}", ago(since.elapsed().unwrap_or_default().as_secs())));
    painter.text(pos2(x, rect.center().y + 2.0), Align2::LEFT_TOP, under, FontId::proportional(12.0), theme::WEAK());
    let clicked = since.is_some() && response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    if clicked {
        ask(ui.ctx(), file.to_path_buf(), title.to_owned());
    }
    clicked
}

impl App {
    pub(super) fn open_mockup(&mut self, file: PathBuf, title: String) {
        if !is_page(&file) {
            self.notice = "La maquette n'est plus là : son fichier a été déplacé ou supprimé.".to_owned();
            return;
        }
        self.tab = Tab::Work;
        if self.mockup.as_ref().is_some_and(|open| open.file == file) {
            return;
        }
        self.mockup = Some(Mockup { changed: changed(&file), file, title, big: false, page: None, place: None, looked: Instant::now(),
                                    asked: None, png: Default::default(), picture: None, problem: None, back: None });
    }

    /// Takes the room of an open mock-up at the right of `room`; what is left for the sessions, if any.
    pub(super) fn mockup_room(&mut self, room: Rect) -> (Option<Rect>, Option<Rect>) {
        let Some(open) = &self.mockup else { return (Some(room), None) };
        if open.big || room.width() < 2.0 * LEAST {
            return (None, Some(room));
        }
        let left = (room.width() * (1.0 - SHARE)).max(LEAST);
        (Some(room.with_max_x(room.left() + left)), Some(room.with_min_x(room.left() + left + GAP)))
    }

    /// The panel: its name, its three buttons, and the room of the page.
    pub(super) fn mockup_panel(&mut self, ui: &mut egui::Ui, whole: Rect) {
        let Some(open) = &mut self.mockup else { return };
        // It comes in from the right, the page once it is there.
        let id = egui::Id::new(("mockup came", &open.file));
        let now = ui.input(|i| i.time);
        let since = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
        let lasts = theme::lasts(COMES);
        let came = if lasts > 0.0 { ((now - since) as f32 / lasts).clamp(0.0, 1.0) } else { 1.0 };
        let eased = egui::emath::easing::cubic_out(came);
        let place = whole.translate(vec2(30.0 * (1.0 - eased), 0.0));
        if came < 1.0 {
            ui.ctx().request_repaint();
        }
        let (mut close, mut turn) = (false, false);
        ui.scope_builder(egui::UiBuilder::new().id_salt("mockup").max_rect(place), |ui| {
            ui.set_opacity(eased);
            let whole = place;
            // Nothing behind answers through it.
            ui.interact(whole, egui::Id::new("mockup ground"), Sense::click());
            let radius = theme::round(16.0);
            glass::slab(ui.painter(), whole, radius, theme::CARD(), Stroke::new(1.0, theme::EDGE()));
            let head = whole.with_max_y(whole.top() + HEAD);
            let y = head.center().y;
            let (name, _) = elide(ui, &open.title, &theme::bold(14.0), head.width() - 150.0);
            ui.painter().text(pos2(head.left() + 16.0, y + 1.0), Align2::LEFT_BOTTOM, name, theme::bold(14.0), theme::STRONG());
            ui.painter().text(pos2(head.left() + 16.0, y + 3.0), Align2::LEFT_TOP, if open.back.is_some() { "Chut" } else { "Maquette" }, FontId::proportional(12.0), theme::WEAK());
            ui.painter().hline(whole.x_range().shrink(1.0), head.bottom(), Stroke::new(1.0, theme::EDGE()));
            let place = |at: f32| Rect::from_center_size(pos2(head.right() - 26.0 - at * 36.0, y), vec2(30.0, 30.0));
            close = pages::row_tool(ui, ("mockup", icon::CLOSE), place(0.0), "×", "Fermer la maquette", theme::TEXT()).on_hover_text("Fermer").clicked();
            let (picture, plain, words) = if open.big { (icon::SMALLER, "–", "Réduire") } else { (icon::BIGGER, "+", "Agrandir") };
            turn = pages::row_tool(ui, ("mockup", picture), place(1.0), plain, &format!("{words} la maquette"), theme::TEXT()).on_hover_text(words).clicked();
            if pages::row_tool(ui, ("mockup", icon::SYNC), place(2.0), "↻", "Recharger la maquette", theme::TEXT()).on_hover_text("Recharger").clicked()
                && let Some(page) = &open.page {
                page.restart();
            }
            let mut inside = Rect::from_min_max(pos2(whole.left(), head.bottom()), whole.max).shrink(10.0);
            let wants = open.page.as_ref().and_then(|page| page.wants.lock().unwrap().clone());
            if let Some(site) = wants {
                let line = inside.with_min_y(inside.bottom() - 34.0);
                inside.max.y -= 42.0;
                let answer = ui.scope_builder(egui::UiBuilder::new().max_rect(line).layout(Layout::right_to_left(Align::Center)), |ui| {
                    let no = push(ui, "Non").clicked();
                    let yes = push(ui, "Ouvrir dans ton navigateur").clicked();
                    let (shown, _) = elide(ui, &format!("La maquette mène à {site}"), &FontId::proportional(13.0), ui.available_width() - 8.0);
                    ui.add(egui::Label::new(RichText::new(shown).size(13.0)).selectable(false)).on_hover_text(&site);
                    yes.then_some(true).or(no.then_some(false))
                }).inner;
                if let Some(yes) = answer {
                    if yes {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&site));
                    }
                    if let Some(page) = &open.page {
                        *page.wants.lock().unwrap() = None;
                    }
                }
            }
            let painter = ui.painter();
            match (&open.picture, &open.problem) {
                (_, Some(problem)) => {
                    let words = format!("La maquette ne s'affiche pas dans l'app.\n{problem}");
                    let words = painter.layout(words, FontId::proportional(14.0), theme::TEXT(), inside.width() - 40.0);
                    painter.galley(inside.center() - words.size() / 2.0, words, theme::TEXT());
                }
                (Some(picture), _) => {
                    egui::Image::from_texture((picture.id(), inside.size())).corner_radius(CORNER).paint_at(ui, inside);
                }
                _ => {
                    painter.rect_filled(inside, CORNER, theme::DEEP());
                    painter.text(inside.center(), Align2::CENTER_CENTER, "Ouverture…", FontId::proportional(14.0), theme::WEAK());
                }
            }
            open.place = (came >= 1.0).then_some(inside);
        });
        if turn {
            open.big = !open.big;
        }
        if close {
            ui.data_mut(|d| d.remove::<f64>(id));
            if let Some(back) = self.mockup.take().and_then(|open| open.back) {
                self.tab = back;
            }
        }
    }

    /// Puts the page where the panel left it room, once all is drawn; unseen when the panel is not.
    pub(super) fn place_mockup(&mut self, ctx: &egui::Context, window: &impl wry::raw_window_handle::HasWindowHandle) {
        let Some(open) = &mut self.mockup else { return };
        let Some(rect) = open.place.take() else {
            if let Some(page) = &mut open.page {
                page.show(false);
            }
            return;
        };
        let scale = ctx.pixels_per_point();
        let place = Place { x: (rect.left() * scale).round() as i32, y: (rect.top() * scale).round() as i32,
                            width: (rect.width() * scale).round().max(1.0) as u32, height: (rect.height() * scale).round().max(1.0) as u32 };
        if open.page.is_none() && open.problem.is_none() {
            // The panel is drawn first: the engine takes a moment to start.
            if open.looked.elapsed().as_millis() < 60 {
                ctx.request_repaint();
                return;
            }
            let again = ctx.clone();
            match Page::open(window, &self.atelier.paths.data.join("maquettes"), &open.file, place, !theme::is_light(), move || again.request_repaint()) {
                Ok(page) => open.page = Some(page),
                Err(problem) => open.problem = Some(problem),
            }
            ctx.request_repaint();
            return;
        }
        let Some(page) = &mut open.page else { return };
        page.put(place, (CORNER * scale).round() as i32);
        if ctx.input(|i| i.pointer.any_pressed()) {
            page.leave();
        }
        // The session wrote it again.
        if open.looked.elapsed().as_secs_f32() >= 0.7 {
            open.looked = Instant::now();
            let now = changed(&open.file);
            if now.is_some() && now != open.changed {
                open.changed = now;
                page.refresh();
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(750));
        // Its picture came.
        if let Some(png) = open.png.lock().unwrap().take() {
            open.picture = png.and_then(|bytes| image::load_from_memory(&bytes).ok()).map(|image| {
                let image = image.to_rgba8();
                let size = [image.width() as usize, image.height() as usize];
                ctx.load_texture("mockup", egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()), egui::TextureOptions::LINEAR)
            });
            page.show(false);
            ctx.request_repaint();
        }
        // Anything over it: a menu, a hint, a dialog. A probe's picture cannot hold the page itself.
        let over = ctx.memory(|m| m.areas().visible_layer_ids().into_iter().filter(|layer| layer.order != egui::Order::Background)
            .any(|layer| m.area_rect(layer.id).is_some_and(|area| area.intersects(rect.shrink(2.0)))));
        let waits = self.probe.as_ref().is_some_and(|probe| probe.until.saturating_duration_since(Instant::now()).as_secs_f32() < 1.5);
        if over || waits {
            match open.asked {
                None => {
                    open.asked = Some(Instant::now());
                    let (png, again) = (open.png.clone(), ctx.clone());
                    page.picture(move |made| {
                        *png.lock().unwrap() = Some(made);
                        again.request_repaint();
                    });
                    ctx.request_repaint_after(PATIENCE);
                }
                Some(asked) if asked.elapsed() >= PATIENCE => page.show(false),
                Some(_) => ctx.request_repaint_after(PATIENCE),
            }
        } else {
            open.asked = None;
            *open.png.lock().unwrap() = None;
            page.show(true);
            open.picture = open.picture.take().filter(|_| !page.seen());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_says_when_its_page_changed() {
        assert_eq!(ago(5), "mise à jour à l'instant");
        assert_eq!((ago(125), ago(7300), ago(200_000)), ("mise à jour il y a 2 min".to_owned(), "mise à jour il y a 2 h".to_owned(), "mise à jour il y a 2 j".to_owned()));
    }
}
