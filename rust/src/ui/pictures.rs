//! The pictures of a chat: those waiting above the line to write in, and those
//! of the conversation. Decoded in the background, kept on the graphics card
//! while they are seen.

use std::collections::{HashMap, HashSet};

use egui::{Rect, Stroke, pos2};

use super::*;
use crate::chat::Picture;

/// How many stay on the graphics card, and the side of one waiting to be sent.
const KEPT: usize = 48;
const WAITING_SIDE: f32 = 64.0;
/// The tallest a picture of the conversation gets.
const TALLEST: f32 = 260.0;

/// A picture ready for the graphics card; None when it cannot be read.
type Decoded = Option<(u32, u32, Vec<u8>)>;

#[derive(Default)]
pub(super) struct Textures {
    decoded: Arc<Mutex<HashMap<u64, Decoded>>>,
    asked: HashSet<u64>,
    ready: HashMap<u64, (egui::TextureHandle, Instant)>,
}

impl Textures {
    fn get(&mut self, ctx: &egui::Context, picture: &Picture) -> Option<egui::TextureHandle> {
        if let Some((texture, seen)) = self.ready.get_mut(&picture.key) {
            *seen = Instant::now();
            return Some(texture.clone());
        }
        if self.asked.insert(picture.key) {
            let (decoded, picture, ctx) = (self.decoded.clone(), picture.clone(), ctx.clone());
            std::thread::spawn(move || {
                let pixels = picture.pixels().map(|(width, height, pixels)| insight::shrunk(width, height, pixels));
                decoded.lock().unwrap().insert(picture.key, pixels);
                ctx.request_repaint();
            });
            return None;
        }
        let (width, height, pixels) = {
            let mut decoded = self.decoded.lock().unwrap();
            // One that cannot be read stays asked for: it is not tried again at each frame.
            decoded.get_mut(&picture.key)?.take()?
        };
        self.decoded.lock().unwrap().remove(&picture.key);
        let image = egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &pixels);
        let texture = ctx.load_texture(format!("chat:{}", picture.key), image, egui::TextureOptions::LINEAR);
        self.ready.insert(picture.key, (texture.clone(), Instant::now()));
        while self.ready.len() > KEPT {
            let Some(oldest) = self.ready.iter().min_by_key(|(_, (_, seen))| *seen).map(|(key, _)| *key) else { break };
            self.ready.remove(&oldest);
            self.asked.remove(&oldest);
        }
        Some(texture)
    }
}

/// How big a picture is drawn: never larger than it is, nor than the room there is.
fn fitted(size: [u32; 2], room: egui::Vec2) -> egui::Vec2 {
    let size = vec2(size[0].max(1) as f32, size[1].max(1) as f32);
    let shown = size * (room.x / size.x).min(room.y / size.y).min(1.0);
    vec2(shown.x.max(24.0), shown.y.max(24.0))
}

/// The middle of a picture, for a frame of other proportions.
fn cropped(size: [u32; 2], frame: egui::Vec2) -> Rect {
    let picture = size[0].max(1) as f32 / size[1].max(1) as f32;
    let wanted = frame.x / frame.y;
    let share = if picture > wanted { vec2(wanted / picture, 1.0) } else { vec2(1.0, picture / wanted) };
    Rect::from_center_size(pos2(0.5, 0.5), share)
}

fn draw(ui: &egui::Ui, texture: Option<egui::TextureHandle>, place: Rect, part: Rect) {
    ui.painter().rect_filled(place, 10.0, theme::IDLE());
    if let Some(texture) = texture {
        let brush = egui::epaint::RectShape::filled(place, 10.0, Color32::WHITE).with_texture(texture.id(), part);
        ui.painter().add(brush);
    }
    ui.painter().rect_stroke(place, 10.0, Stroke::new(1.0, theme::EDGE()), egui::StrokeKind::Inside);
}

impl App {
    /// The pictures waiting to be sent, above the line to write in, each with its
    /// cross to take it off.
    pub(super) fn waiting_pictures(&mut self, ui: &mut egui::Ui, terminal: &Terminal) {
        let Some(chat) = self.chats.get_mut(&terminal.id) else { return };
        if chat.sending.load(Ordering::SeqCst) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Envoi de l'image…");
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        if chat.pictures.is_empty() {
            return;
        }
        let mut gone = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            for (at, picture) in chat.pictures.iter().enumerate() {
                let (place, response) = ui.allocate_exact_size(vec2(WAITING_SIDE, WAITING_SIDE), Sense::hover());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, format!("Image {} à envoyer", at + 1)));
                draw(ui, self.textures.get(ui.ctx(), picture), place, cropped(picture.size, place.size()));
                let centre = place.right_top() + vec2(-11.0, 11.0);
                let cross = ui.interact(Rect::from_center_size(centre, vec2(20.0, 20.0)), ui.id().with(("picture", at)), Sense::click());
                cross.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Retirer l'image {}", at + 1)));
                ui.painter().circle_filled(centre, 9.0, if cross.hovered() { BAD } else { Color32::from_black_alpha(190) });
                for way in [vec2(3.2, 3.2), vec2(3.2, -3.2)] {
                    ui.painter().line_segment([centre - way, centre + way], Stroke::new(1.5, Color32::WHITE));
                }
                if cross.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Retirer").clicked() {
                    gone = Some(at);
                }
            }
        });
        ui.add_space(4.0);
        if let Some(at) = gone {
            chat.pictures.remove(at);
            chat.focus_draft = true;
        }
    }
}

/// The pictures of a message already sent, on the player's side.
pub(super) fn sent(ui: &mut egui::Ui, textures: &mut Textures, pictures: &[Picture], width: f32) {
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        for picture in pictures {
            let size = fitted(picture.size, vec2((width * 0.6).max(120.0), TALLEST));
            let (place, response) = ui.allocate_exact_size(size, Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, "Image envoyée"));
            if ui.is_rect_visible(place) {
                draw(ui, textures.get(ui.ctx(), picture), place, cropped(picture.size, size));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_its_room_and_never_grows() {
        assert_eq!(fitted([1920, 1080], vec2(480.0, 260.0)).round(), vec2(462.0, 260.0));
        assert_eq!(fitted([100, 50], vec2(480.0, 260.0)), vec2(100.0, 50.0), "as it is");
        assert_eq!(fitted([1, 1], vec2(480.0, 260.0)), vec2(24.0, 24.0), "still to be seen");
    }

    #[test]
    fn a_frame_shows_the_middle() {
        let part = cropped([200, 100], vec2(64.0, 64.0));
        assert_eq!((part.left(), part.right(), part.top(), part.bottom()), (0.25, 0.75, 0.0, 1.0));
        assert_eq!(cropped([64, 64], vec2(64.0, 64.0)).size(), vec2(1.0, 1.0));
    }
}
