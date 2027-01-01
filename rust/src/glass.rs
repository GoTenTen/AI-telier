//! Glass under the controls: what is already drawn under a place shows through it,
//! blurred, bent along its edge, with a thin light on its rim. Drawn by the
//! graphics card, from a copy of that part of the window. Where it cannot be,
//! a plain fill takes its place.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{Color32, Context, Frame, InnerResponse, Order, PaintCallback, Painter, Rect, Shape, Stroke, StrokeKind, Ui};
use eframe::egui_glow::{CallbackFn, Painter as GlPainter};
use eframe::glow::{self, HasContext};

use crate::theme;

/// How much of its own colour a card of glass has, and what opens over the rest,
/// which is read over words.
const CARD: f32 = 0.5;
const OVER: f32 = 0.74;
/// The band at the top of a session, over its conversation.
const BAND: f32 = 0.48;

/// How far its shadow and what it bends go past it, in points.
const AROUND: f32 = 24.0;
/// How many copies are kept: one for each size of glass on screen.
const COPIES: usize = 48;

/// The card could not: plain fills from now on.
static FAILED: AtomicBool = AtomicBool::new(false);

const CORNERS: &str = "#version 330
void main() { vec2 at = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2); gl_Position = vec4(at * 2.0 - 1.0, 0.0, 1.0); }";

const GLASS: &str = "#version 330
uniform sampler2D under;
uniform vec4 copied;  // the copy's place in the window, in pixels from the bottom left
uniform vec4 box;     // the glass: its middle, half its size
uniform float radius;
uniform float unit;   // pixels in a point
uniform vec4 tint;
uniform float opacity;
uniform float shadow;  // how much of its shadow it casts
out vec4 colour;

float outside(vec2 p) {
    vec2 q = abs(p) - box.zw + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

void main() {
    vec2 p = gl_FragCoord.xy - box.xy;
    float far = outside(p);
    vec2 way = vec2(outside(p + vec2(1.0, 0.0)) - outside(p - vec2(1.0, 0.0)), outside(p + vec2(0.0, 1.0)) - outside(p - vec2(0.0, 1.0)));
    way /= max(length(way), 0.0001);
    float edge = clamp(1.0 + far / (min(14.0 * unit, min(box.z, box.w))), 0.0, 1.0);
    vec2 at = gl_FragCoord.xy - way * edge * edge * 20.0 * unit;
    vec3 seen = vec3(0.0);
    for (int i = 0; i < 16; i++) {
        float turn = float(i) * 2.399963;
        vec2 spot = at + vec2(cos(turn), sin(turn)) * sqrt((float(i) + 0.5) / 16.0) * 9.0 * unit;
        seen += textureLod(under, clamp((spot - copied.xy) / copied.zw, 0.0, 1.0), log2(3.0 * unit)).rgb;
    }
    seen /= 16.0;
    float grey = dot(seen, vec3(0.2126, 0.7152, 0.0722));
    seen = clamp(mix(vec3(grey), seen, 1.5), 0.0, 1.0);
    seen = mix(seen, tint.rgb, tint.a);
    float rim = smoothstep(-1.6 * unit, -0.6 * unit, far);
    seen += rim * (0.12 + 0.30 * max(way.y, 0.0) + 0.10 * max(-way.y, 0.0)) + 0.05 * edge * edge;
    float inside = clamp(0.5 - far, 0.0, 1.0);
    float cast = clamp(1.0 - outside(p + vec2(0.0, 5.0 * unit)) / (18.0 * unit), 0.0, 1.0);
    // Light glass casts a light shadow.
    float dark = mix(0.30, 0.10, dot(tint.rgb, vec3(0.2126, 0.7152, 0.0722)));
    float shade = (1.0 - inside) * cast * cast * dark * shadow;
    colour = vec4(clamp(seen, 0.0, 1.0) * inside, inside + shade) * opacity;
}";

/// A place of glass, as a shape to put under what is on it. `tint` is mixed in, `amount` of it.
pub fn shape(rect: Rect, radius: f32, tint: Color32, amount: f32, opacity: f32) -> Shape {
    made(rect, radius, tint, amount, opacity, false, true)
}

/// The window's background is drawn, and nothing else yet: one copy of it for all
/// the cards laid on it, instead of one each.
pub fn ground(painter: &Painter, window: Rect) {
    let paint = CallbackFn::new(move |info, painter| {
        KIT.with_borrow_mut(|kit| if let Some(kit) = kit { kit.keep_ground(painter, info.screen_size_px) });
    });
    painter.add(PaintCallback { rect: window, callback: Arc::new(paint) });
}

/// `card`: it may use the copy of the background, when no other glass is under it.
/// `shadow`: it casts one around it.
fn made(rect: Rect, radius: f32, tint: Color32, amount: f32, opacity: f32, card: bool, shadow: bool) -> Shape {
    if FAILED.load(Ordering::Relaxed) {
        return Shape::rect_filled(rect, radius, tint.gamma_multiply(opacity));
    }
    let [r, g, b] = [tint.r(), tint.g(), tint.b()].map(|c| c as f32 / 255.0);
    let paint = CallbackFn::new(move |info, painter| {
        KIT.with_borrow_mut(|kit| {
            if kit.is_none() {
                match Kit::new(painter) {
                    Ok(made) => *kit = Some(made),
                    Err(_) => FAILED.store(true, Ordering::Relaxed),
                }
            }
            if let Some(kit) = kit {
                // The place may have been moved since: it is read here, not above.
                kit.paint(painter, info.viewport, info.clip_rect, info.pixels_per_point, info.screen_size_px, radius, [r, g, b, amount], opacity, card, shadow);
            }
        });
    });
    Shape::Callback(PaintCallback { rect, callback: Arc::new(paint) })
}

/// The same, drawn at once.
pub fn pane(painter: &Painter, rect: Rect, radius: f32, tint: Color32, amount: f32) {
    painter.add(shape(rect, radius, tint, amount, painter.opacity()));
}

/// Whether the window wears glass and the card can draw it.
pub fn worn() -> bool {
    theme::is_glass() && !FAILED.load(Ordering::Relaxed)
}

/// The edge of a card of glass: its rim is light enough, so only one that says something is drawn.
fn edge(rect: Rect, radius: f32, stroke: Stroke) -> Shape {
    if stroke.is_empty() || stroke.color == theme::EDGE() {
        return Shape::Noop;
    }
    Shape::rect_stroke(rect, radius, stroke, StrokeKind::Inside)
}

/// A card painted at a set place: of glass, or plain when the window wears none.
pub fn slab(painter: &Painter, rect: Rect, radius: f32, fill: Color32, stroke: Stroke) {
    if !worn() {
        painter.rect(rect, radius, fill, stroke, StrokeKind::Inside);
    } else if painter.clip_rect().intersects(rect) {
        painter.add(made(rect, radius, fill, CARD, painter.opacity(), painter.layer_id().order == Order::Background, true));
        painter.add(edge(rect, radius, stroke));
    }
}

/// The band at the top of a session: what scrolls goes on under it. Its lower side is
/// straight, so the glass goes on past it, out of sight. It casts no shadow: cut at the
/// band's place, it would only show as a dark square behind each round corner.
pub fn band(painter: &Painter, place: Rect, radius: f32) {
    let painter = painter.with_clip_rect(painter.clip_rect().intersect(place));
    painter.add(made(place.with_max_y(place.bottom() + 24.0), radius, theme::PANEL(), BAND, painter.opacity(), false, false));
}

/// A frame whose fill is glass when the window wears it.
pub trait Glazed {
    fn glazed<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R>;
}

/// A field's dark ground, letting the glass under it through.
pub fn sunk(fill: Color32) -> Color32 {
    if worn() { fill.gamma_multiply(0.45) } else { fill }
}

fn framed<R>(frame: Frame, ui: &mut Ui, (tint, amount): (Color32, f32), add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    let (stroke, radius, out) = (frame.stroke, frame.corner_radius.nw as f32, frame.outer_margin);
    let under = ui.painter().add(Shape::Noop);
    // The edge keeps its room, so nothing moves from a finish to another.
    let bare = Frame { fill: Color32::TRANSPARENT, stroke: Stroke::new(stroke.width, Color32::TRANSPARENT), shadow: Default::default(), ..frame };
    let shown = bare.show(ui, add);
    let rect = shown.response.rect - out;
    if ui.is_rect_visible(rect) {
        let card = ui.layer_id().order == Order::Background;
        ui.painter().set(under, Shape::Vec(vec![made(rect, radius, tint, amount, ui.opacity(), card, true), edge(rect, radius, stroke)]));
    }
    shown
}

impl Glazed for Frame {
    fn glazed<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
        if !worn() {
            return self.show(ui, add);
        }
        let fill = self.fill;
        framed(self, ui, (fill, CARD), add)
    }
}

/// Dialogs, menus and bubbles, once they are all drawn: egui paints their frames with
/// the colour of a card, and glass takes its place.
pub fn glaze_overlays(ctx: &Context) {
    if !worn() {
        return;
    }
    let card = theme::CARD();
    let over: Vec<_> = ctx.memory(|m| m.areas().visible_layer_ids().into_iter().filter(|layer| layer.order != Order::Background).collect());
    ctx.graphics_mut(|graphics| {
        for layer in over {
            let Some(list) = graphics.get_mut(layer) else { continue };
            let found: Vec<_> = list.all_entries().enumerate().filter_map(|(at, entry)| {
                let shape = match &entry.shape { Shape::Vec(all) if all.len() == 2 => &all[1], shape => shape };
                let Shape::Rect(rect) = shape else { return None };
                // Fading in, it is the same colour with less of it.
                let seen = rect.fill.a() as f32 / 255.0;
                let same = rect.fill.to_array().into_iter().zip(card.gamma_multiply(seen).to_array()).all(|(a, b)| a.abs_diff(b) <= 2);
                (seen > 0.02 && same).then(|| (at, rect.rect, rect.corner_radius.nw as f32, rect.stroke, seen))
            }).collect();
            for (at, rect, radius, stroke, seen) in found {
                list.mutate_shape(eframe::egui::layers::ShapeIdx(at), |entry| entry.shape = Shape::Vec(vec![shape(rect, radius, card, OVER, seen), edge(rect, radius, stroke)]));
            }
        }
    });
}

thread_local! {
    static KIT: RefCell<Option<Kit>> = const { RefCell::new(None) };
}

struct Copy {
    size: [i32; 2],
    texture: glow::Texture,
}

/// What the graphics card needs, made once.
struct Kit {
    program: glow::Program,
    /// Where each of its values goes, in the order of `VALUES`.
    places: Vec<Option<glow::UniformLocation>>,
    corners: glow::VertexArray,
    /// The last used at the end.
    copies: Vec<Copy>,
    /// The background alone, in this picture, and the glass laid on it since.
    ground: Option<Copy>,
    laid: Vec<Rect>,
}

const VALUES: [&str; 8] = ["under", "copied", "box", "radius", "unit", "tint", "opacity", "shadow"];

impl Kit {
    fn new(painter: &GlPainter) -> Result<Self, String> {
        let gl = painter.gl();
        unsafe {
            let program = gl.create_program()?;
            for (kind, text) in [(glow::VERTEX_SHADER, CORNERS), (glow::FRAGMENT_SHADER, GLASS)] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, text);
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let places = VALUES.map(|name| gl.get_uniform_location(program, name)).into();
            Ok(Self { program, places, corners: gl.create_vertex_array()?, copies: Vec::new(), ground: None, laid: Vec::new() })
        }
    }

    /// The copy of that size, left bound; a new one takes the place of the one unused the longest.
    fn copy(&mut self, gl: &glow::Context, size: [i32; 2]) -> Result<(), String> {
        unsafe {
            if let Some(at) = self.copies.iter().position(|c| c.size == size) {
                let known = self.copies.remove(at);
                gl.bind_texture(glow::TEXTURE_2D, Some(known.texture));
                self.copies.push(known);
                return Ok(());
            }
            if self.copies.len() >= COPIES {
                gl.delete_texture(self.copies.remove(0).texture);
            }
            self.copies.push(blank(gl, size)?);
            Ok(())
        }
    }

    fn keep_ground(&mut self, painter: &GlPainter, screen: [u32; 2]) {
        let gl = painter.gl();
        let size = [screen[0] as i32, screen[1] as i32];
        self.laid.clear();
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            match &self.ground {
                Some(known) if known.size == size => gl.bind_texture(glow::TEXTURE_2D, Some(known.texture)),
                _ => {
                    if let Some(old) = self.ground.take() {
                        gl.delete_texture(old.texture);
                    }
                    self.ground = blank(gl, size).ok();
                    if self.ground.is_none() {
                        return;
                    }
                }
            }
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, 0, 0, size[0], size[1]);
            gl.generate_mipmap(glow::TEXTURE_2D);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&mut self, painter: &GlPainter, rect: Rect, clip: Rect, unit: f32, screen: [u32; 2], radius: f32, tint: [f32; 4], opacity: f32, card: bool, shadow: bool) {
        let gl = painter.gl();
        let tall = screen[1] as f32;
        let Some([x, y, w, h]) = pixels(rect.expand(AROUND), unit, screen) else { return };
        let Some([cx, cy, cw, ch]) = pixels(rect.expand(AROUND).intersect(clip), unit, screen) else { return };
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            let whole = [screen[0] as i32, screen[1] as i32];
            let ground = self.ground.as_ref().filter(|ground| card && ground.size == whole && !self.laid.iter().any(|other| other.intersects(rect)));
            let copied = if let Some(ground) = ground {
                gl.bind_texture(glow::TEXTURE_2D, Some(ground.texture));
                [0, 0, whole[0], whole[1]]
            } else {
                if self.copy(gl, [w, h]).is_err() {
                    return;
                }
                gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, x, y, w, h);
                gl.generate_mipmap(glow::TEXTURE_2D);
                [x, y, w, h]
            };
            self.laid.push(rect);
            gl.viewport(0, 0, screen[0] as i32, screen[1] as i32);
            gl.scissor(cx, cy, cw, ch);
            gl.use_program(Some(self.program));
            let [under, place, shape, round, points, colour, seen, casts] = std::array::from_fn(|at| self.places[at].as_ref());
            let (half, middle) = (rect.size() * unit / 2.0, rect.center() * unit);
            gl.uniform_1_i32(under, 0);
            gl.uniform_4_f32(place, copied[0] as f32, copied[1] as f32, copied[2] as f32, copied[3] as f32);
            gl.uniform_4_f32(shape, middle.x, tall - middle.y, half.x, half.y);
            gl.uniform_1_f32(round, (radius * unit).min(half.x).min(half.y));
            gl.uniform_1_f32(points, unit);
            gl.uniform_4_f32(colour, tint[0], tint[1], tint[2], tint[3]);
            gl.uniform_1_f32(seen, opacity);
            gl.uniform_1_f32(casts, if shadow { 1.0 } else { 0.0 });
            gl.bind_vertex_array(Some(self.corners));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
        }
    }
}

/// An empty copy, left bound.
fn blank(gl: &glow::Context, size: [i32; 2]) -> Result<Copy, String> {
    unsafe {
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, size[0], size[1], 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
        for (key, value) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                             (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, key, value as i32);
        }
        Ok(Copy { size, texture })
    }
}

/// A place in the window's pixels, from the bottom left as the card counts them:
/// what of it is in the window, or None.
fn pixels(rect: Rect, unit: f32, screen: [u32; 2]) -> Option<[i32; 4]> {
    let (wide, tall) = (screen[0] as i32, screen[1] as i32);
    let across = |x: f32| ((x * unit).round() as i32).clamp(0, wide);
    let down = |y: f32| ((y * unit).round() as i32).clamp(0, tall);
    let (left, right, top, bottom) = (across(rect.left()), across(rect.right()), down(rect.top()), down(rect.bottom()));
    (right > left && bottom > top).then_some([left, tall - bottom, right - left, bottom - top])
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn a_place_is_counted_from_the_bottom_and_stays_in_the_window() {
        let rect = |a: f32, b: f32, c: f32, d: f32| Rect::from_min_max(pos2(a, b), pos2(c, d));
        assert_eq!(pixels(rect(10.0, 20.0, 110.0, 70.0), 1.0, [400, 300]), Some([10, 230, 100, 50]));
        assert_eq!(pixels(rect(10.0, 20.0, 110.0, 70.0), 2.0, [400, 300]), Some([20, 160, 200, 100]));
        assert_eq!(pixels(rect(-30.0, 280.0, 50.0, 340.0), 1.0, [400, 300]), Some([0, 0, 50, 20]), "cut at the edges");
        assert_eq!(pixels(rect(-30.0, 10.0, -5.0, 40.0), 1.0, [400, 300]), None, "out of sight");
    }
}
