//! Draws one terminal and turns the mouse and keyboard into what its program expects.

use std::sync::atomic::{AtomicBool, Ordering};

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use eframe::egui;
use egui::{Color32, Event, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

use crate::terminal::{Size, Terminal};

/// What the clipboard holds, as far as a paste cares.
#[derive(Clone, Default)]
pub struct Copied {
    pub text: bool,
    pub image: Option<Vec<u8>>,
}

pub fn read_clipboard() -> Copied {
    let Ok(mut clipboard) = arboard::Clipboard::new() else {
        return Copied::default();
    };
    Copied {
        text: clipboard.get_text().is_ok_and(|text| !text.is_empty()),
        image: clipboard.get_image().ok().map(|image| png_from_rgba(image.width, image.height, &image.bytes)),
    }
}

static PASTE_ASKED: AtomicBool = AtomicBool::new(false);

/// The window reads this at its next frame, and pastes what the clipboard holds if it is a picture.
pub fn ask_paste() {
    PASTE_ASKED.store(true, Ordering::SeqCst);
}

pub fn take_paste() -> bool {
    PASTE_ASKED.swap(false, Ordering::SeqCst)
}

/// Sees the keys before the window does. egui says nothing of Ctrl+V when the
/// clipboard holds no text, which is just what a screenshot looks like.
pub fn watch_paste_key(message: *const std::ffi::c_void) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_INSERT, VK_MENU, VK_SHIFT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, WM_KEYDOWN};
    // SAFETY: the event loop hands over a message that lives for this call.
    let message = unsafe { &*(message as *const MSG) };
    let held_before = message.lParam & (1 << 30) != 0;
    if message.message == WM_KEYDOWN && !held_before {
        // SAFETY: asks for the state of a key, with nothing to free.
        let down = |key: u16| unsafe { GetKeyState(key as i32) } < 0;
        // Ctrl+Alt is AltGr on a French keyboard.
        if (message.wParam == 'V' as usize && down(VK_CONTROL) && !down(VK_MENU)) || (message.wParam == VK_INSERT as usize && down(VK_SHIFT)) {
            ask_paste();
        }
    }
    false
}

/// Writes in a terminal as a paste would, the way its program expects one.
pub fn paste(terminal: &Terminal, text: &str) {
    let bracketed = {
        let mut term = terminal.term.lock();
        term.scroll_display(Scroll::Bottom);
        term.mode().contains(TermMode::BRACKETED_PASTE)
    };
    if let Some(bytes) = bytes_for(&Event::Paste(text.to_owned()), false, bracketed) {
        terminal.write(bytes);
    }
}

const FONT_SIZE: f32 = 13.0;
pub const BACKGROUND: Color32 = Color32::from_rgb(16, 18, 24);
const FOREGROUND: Color32 = Color32::from_rgb(220, 222, 228);
const SELECTED: Color32 = Color32::from_rgb(60, 80, 130);

const ANSI: [(u8, u8, u8); 16] = [
    (29, 31, 38), (224, 108, 117), (152, 195, 121), (229, 192, 123),
    (97, 175, 239), (198, 120, 221), (86, 182, 194), (200, 204, 212),
    (92, 99, 112), (240, 128, 136), (172, 215, 141), (240, 208, 140),
    (120, 190, 250), (214, 140, 235), (106, 200, 212), (240, 242, 246),
];

fn indexed(index: u8) -> Color32 {
    let index = index as usize;
    if index < 16 {
        let (r, g, b) = ANSI[index];
        return Color32::from_rgb(r, g, b);
    }
    if index < 232 {
        let step = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
        let v = index - 16;
        return Color32::from_rgb(step(v / 36), step(v / 6 % 6), step(v % 6));
    }
    let grey = (8 + (index - 232) * 10) as u8;
    Color32::from_rgb(grey, grey, grey)
}

fn colour(color: Color, fallback: Color32) -> Color32 {
    match color {
        Color::Spec(rgb) => Color32::from_rgb(rgb.r, rgb.g, rgb.b),
        Color::Indexed(index) => indexed(index),
        Color::Named(named) => match named {
            NamedColor::Foreground | NamedColor::Background | NamedColor::Cursor => fallback,
            NamedColor::BrightForeground => Color32::WHITE,
            NamedColor::DimForeground => FOREGROUND.gamma_multiply(0.7),
            other => {
                let number = other as usize;
                if number < 16 { indexed(number as u8) } else { fallback }
            }
        },
    }
}

struct Run {
    column: usize,
    text: String,
    fg: Color32,
    bg: Color32,
    cells: usize,
}

/// Which rows of the program's grid show, from the top, when `reserved` pixels at the
/// bottom are the bar's and its own input line is hidden. The program keeps the whole
/// height: only what is drawn changes. Rows that do not fit go from the top, or from
/// the bottom when the player has scrolled back.
pub fn rows_shown(lines: usize, hidden: Option<(usize, usize)>, room: usize, scrolled: bool) -> Vec<usize> {
    let mut rows: Vec<usize> = (0..lines).filter(|row| !hidden.is_some_and(|(first, last)| (first..=last).contains(row))).collect();
    if rows.len() > room {
        let extra = rows.len() - room;
        if scrolled { rows.truncate(room) } else { rows.drain(..extra); }
    }
    rows
}

/// The wheel as a program with its own scrolling expects it, or None if it has none.
pub fn wheel_bytes(up: bool, mode: TermMode, column: usize, row: usize) -> Option<Vec<u8>> {
    if mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE) {
        return Some(format!("\x1b[<{};{};{}M", if up { 64 } else { 65 }, column + 1, row + 1).into_bytes());
    }
    if mode.contains(TermMode::ALT_SCREEN) {
        return Some(if up { b"\x1b[A".to_vec() } else { b"\x1b[B".to_vec() });
    }
    None
}

/// The terminal's screen, in `rect`, which goes down to the bottom of the panel; the
/// bar takes `reserved` of it. Returns true when it was clicked.
pub fn screen(ui: &mut egui::Ui, terminal: &Terminal, rect: Rect, reserved: f32, focused: bool) -> bool {
    let font = FontId::monospace(FONT_SIZE);
    let (cell_w, cell_h) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
    let size = Size {
        columns: ((rect.width() - 8.0) / cell_w).floor().max(10.0) as usize,
        lines: ((rect.height() - 6.0) / cell_h).floor().max(3.0) as usize,
    };
    terminal.resize(size, (cell_w.ceil() as u16, cell_h.ceil() as u16));
    let origin = rect.min + vec2(4.0, 2.0);
    let drawn = Rect::from_min_max(rect.min, rect.max - vec2(0.0, reserved));
    let response = ui.interact(drawn, egui::Id::new(("screen", &terminal.id)), Sense::click_and_drag());
    let scrolled = terminal.term.lock().grid().display_offset() > 0;
    let hidden = if reserved > 0.0 { terminal.prompt_box().filter(|found| found.empty).map(|found| (found.first, found.last)) } else { None };
    let room = ((drawn.height() - 6.0) / cell_h).floor().max(1.0) as usize;
    let shown = rows_shown(size.lines, hidden, room, scrolled);
    let clicked = response.clicked() || response.drag_started() || response.secondary_clicked();
    if clicked || (focused && !response.has_focus()) {
        response.request_focus();
    }
    let point_at = |pos: Pos2, display_offset: i32| {
        let column = (((pos.x - origin.x) / cell_w).floor().max(0.0) as usize).min(size.columns - 1);
        let at = ((pos.y - origin.y) / cell_h).floor().max(0.0) as usize;
        let row = shown.get(at).or(shown.last()).copied().unwrap_or(0) as i32;
        Point::new(Line(row - display_offset), Column(column))
    };
    if let Some(pos) = response.interact_pointer_pos() {
        let mut term = terminal.term.lock();
        let offset = term.grid().display_offset() as i32;
        if response.drag_started() {
            term.selection = Some(Selection::new(SelectionType::Simple, point_at(pos, offset), Side::Left));
        } else if response.dragged() {
            let point = point_at(pos, offset);
            if let Some(selection) = term.selection.as_mut() {
                selection.update(point, Side::Right);
            }
        }
    }
    if response.clicked() {
        terminal.term.lock().selection = None;
    }
    if response.secondary_clicked() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        ask_paste();
    }
    if response.has_focus() {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(response.id, egui::EventFilter {
                tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true,
            })
        });
        keyboard(ui, terminal);
    }
    if ui.rect_contains_pointer(drawn) {
        // Added up: at each frame the wheel moves far less than a line.
        let id = egui::Id::new(("wheel", &terminal.id));
        let wheel = ui.input(|input| input.smooth_scroll_delta().y) + ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(0.0);
        let lines = (wheel / cell_h).trunc() as i32;
        ui.data_mut(|data| data.insert_temp(id, wheel - lines as f32 * cell_h));
        if lines != 0 {
            let mode = *terminal.term.lock().mode();
            let pointer = ui.input(|input| input.pointer.hover_pos()).unwrap_or(rect.center());
            let cell = point_at(pointer, 0);
            match wheel_bytes(lines > 0, mode, cell.column.0, cell.line.0.max(0) as usize) {
                Some(bytes) => terminal.write(bytes.repeat(lines.unsigned_abs() as usize)),
                None => terminal.scroll(lines),
            }
        }
    }
    draw(&ui.painter_at(drawn), terminal, origin, cell_w, cell_h, &font, focused, &shown, hidden.is_some());
    clicked
}

fn keyboard(ui: &mut egui::Ui, terminal: &Terminal) {
    let mode = *terminal.term.lock().mode();
    let events = ui.input(|input| input.events.clone());
    for event in events {
        // Ctrl+C with text selected copies it; with nothing selected it interrupts.
        if matches!(event, Event::Copy) {
            let selected = {
                let mut term = terminal.term.lock();
                let text = term.selection_to_string().filter(|text| !text.is_empty());
                if text.is_some() {
                    term.selection = None;
                }
                text
            };
            if let Some(text) = selected {
                ui.ctx().copy_text(text);
                continue;
            }
        }
        if let Some(bytes) = bytes_for(&event, mode.contains(TermMode::APP_CURSOR), mode.contains(TermMode::BRACKETED_PASTE)) {
            terminal.term.lock().scroll_display(Scroll::Bottom);
            terminal.write(bytes);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw(painter: &egui::Painter, terminal: &Terminal, origin: Pos2, cell_w: f32, cell_h: f32, font: &FontId, focused: bool, shown: &[usize], no_cursor: bool) {
    let term = terminal.term.lock();
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let cursor = content.cursor;
    let selection = content.selection;
    let mode = content.mode;
    let mut rows: Vec<(i32, Vec<Run>)> = Vec::new();
    for item in content.display_iter {
        let cell = item.cell;
        if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let row = item.point.line.0 + offset;
        if rows.last().map(|r| r.0) != Some(row) {
            rows.push((row, Vec::new()));
        }
        let (mut fg, mut bg) = (colour(cell.fg, FOREGROUND), colour(cell.bg, BACKGROUND));
        if cell.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if cell.flags.contains(Flags::DIM) {
            fg = fg.gamma_multiply(0.7);
        }
        if selection.is_some_and(|range| range.contains(item.point)) {
            bg = SELECTED;
        }
        let wide = cell.flags.contains(Flags::WIDE_CHAR);
        let runs = &mut rows.last_mut().expect("a row was just pushed").1;
        match runs.last_mut() {
            // Only plain letters share a run: a symbol from a fallback font has
            // its own width, and would push what follows off the grid.
            Some(run) if cell.c.is_ascii() && run.text.is_ascii() && !wide
                && run.fg == fg && run.bg == bg && run.column + run.cells == item.point.column.0 => {
                run.text.push(cell.c);
                run.cells += 1;
            }
            _ => runs.push(Run { column: item.point.column.0, text: cell.c.to_string(), fg, bg, cells: if wide { 2 } else { 1 } }),
        }
    }
    let place_of = |row: i32| shown.iter().position(|line| *line as i32 == row);
    for (row, runs) in &rows {
        let Some(place) = place_of(*row) else { continue };
        let y = origin.y + place as f32 * cell_h;
        for run in runs {
            let x = origin.x + run.column as f32 * cell_w;
            if run.bg != BACKGROUND {
                painter.rect_filled(Rect::from_min_size(pos2(x, y), vec2(run.cells as f32 * cell_w, cell_h)), 0.0, run.bg);
            }
            let text = run.text.trim_end();
            if !text.is_empty() {
                painter.text(pos2(x, y), egui::Align2::LEFT_TOP, text, font.clone(), run.fg);
            }
        }
    }
    let place = place_of(cursor.point.line.0 + offset);
    if let Some(place) = place.filter(|_| !no_cursor && mode.contains(TermMode::SHOW_CURSOR)) {
        let at = pos2(origin.x + cursor.point.column.0 as f32 * cell_w, origin.y + place as f32 * cell_h);
        let shape = Rect::from_min_size(at, vec2(cell_w, cell_h));
        if focused {
            painter.rect_filled(shape, 0.0, FOREGROUND.gamma_multiply(0.45));
        } else {
            painter.rect_stroke(shape, 0.0, Stroke::new(1.0, FOREGROUND.gamma_multiply(0.5)), StrokeKind::Inside);
        }
    }
}

/// What one keyboard event sends to the program, as a real terminal would.
pub fn bytes_for(event: &Event, app_cursor: bool, bracketed_paste: bool) -> Option<Vec<u8>> {
    match event {
        Event::Text(text) => Some(text.as_bytes().to_vec()),
        Event::Paste(text) => {
            let body = text.replace("\r\n", "\r").replace('\n', "\r");
            // A program in this mode takes a paste as one block, not as typed lines.
            Some(if bracketed_paste { format!("\x1b[200~{body}\x1b[201~") } else { body }.into_bytes())
        }
        // egui reads these two chords as clipboard commands; to a program they are control keys.
        Event::Copy => Some(vec![0x03]),
        Event::Cut => Some(vec![0x18]),
        Event::Key { key, pressed: true, modifiers, .. } => key_bytes(*key, *modifiers, app_cursor),
        _ => None,
    }
}

fn key_bytes(key: Key, modifiers: egui::Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    let arrow = |letter: char| {
        let lead = if app_cursor { "\x1bO" } else { "\x1b[" };
        Some(format!("{lead}{letter}").into_bytes())
    };
    // Ctrl+Alt is AltGr on a French keyboard: it types @, # or €, which arrive as text.
    if modifiers.ctrl && !modifiers.alt {
        let name = key.name();
        if name.len() == 1 && name.as_bytes()[0].is_ascii_alphabetic() {
            return Some(vec![name.as_bytes()[0].to_ascii_uppercase() - b'@']);
        }
    }
    match key {
        Key::Enter => Some(b"\r".to_vec()),
        Key::Backspace => Some(b"\x7f".to_vec()),
        Key::Tab if modifiers.shift => Some(b"\x1b[Z".to_vec()),
        Key::Tab => Some(b"\t".to_vec()),
        Key::Escape => Some(b"\x1b".to_vec()),
        Key::ArrowUp => arrow('A'),
        Key::ArrowDown => arrow('B'),
        Key::ArrowRight => arrow('C'),
        Key::ArrowLeft => arrow('D'),
        Key::Home => arrow('H'),
        Key::End => arrow('F'),
        Key::PageUp => Some(b"\x1b[5~".to_vec()),
        Key::PageDown => Some(b"\x1b[6~".to_vec()),
        Key::Delete => Some(b"\x1b[3~".to_vec()),
        Key::Insert => Some(b"\x1b[2~".to_vec()),
        _ => None,
    }
}

/// Saves a picture as a PNG.
pub fn encode_png(image: &egui::ColorImage) -> Vec<u8> {
    let (width, height) = (image.size[0], image.size[1]);
    let mut rgba = Vec::with_capacity(width * height * 4);
    for pixel in &image.pixels {
        rgba.extend(pixel.to_srgba_unmultiplied());
    }
    png_from_rgba(width, height, &rgba)
}

pub fn png_from_rgba(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    // Nothing written is refused later as not being an image: never a crash with sessions open.
    let written = encoder.write_header().and_then(|mut writer| writer.write_image_data(rgba));
    if written.is_err() {
        out.clear();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, modifiers: egui::Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    fn bytes(event: &Event) -> Option<Vec<u8>> {
        bytes_for(event, false, false)
    }

    #[test]
    fn control_keys_reach_the_program() {
        assert_eq!(bytes(&Event::Copy), Some(vec![3]), "Ctrl+C interrupts when nothing is selected");
        assert_eq!(bytes(&key(Key::D, egui::Modifiers::CTRL)), Some(vec![4]));
        assert_eq!(bytes(&key(Key::Enter, egui::Modifiers::NONE)), Some(b"\r".to_vec()));
        assert_eq!(bytes(&key(Key::Tab, egui::Modifiers::SHIFT)), Some(b"\x1b[Z".to_vec()));
    }

    #[test]
    fn altgr_is_not_a_control_key() {
        let altgr = egui::Modifiers { ctrl: true, alt: true, ..Default::default() };
        assert_eq!(bytes(&key(Key::E, altgr)), None, "AltGr+E is €, which comes as text");
        assert_eq!(bytes(&Event::Text("€".to_owned())), Some("€".as_bytes().to_vec()));
    }

    #[test]
    fn arrows_follow_the_programs_mode() {
        assert_eq!(bytes_for(&key(Key::ArrowUp, egui::Modifiers::NONE), false, false), Some(b"\x1b[A".to_vec()));
        assert_eq!(bytes_for(&key(Key::ArrowUp, egui::Modifiers::NONE), true, false), Some(b"\x1bOA".to_vec()));
    }

    #[test]
    fn a_paste_uses_the_terminals_line_ending() {
        let paste = Event::Paste("a\r\nb\nc".to_owned());
        assert_eq!(bytes(&paste), Some(b"a\rb\rc".to_vec()));
        assert_eq!(bytes_for(&paste, false, true), Some(b"\x1b[200~a\rb\rc\x1b[201~".to_vec()), "one block for Claude Code");
    }

    #[test]
    fn colours() {
        assert_eq!(indexed(1), Color32::from_rgb(224, 108, 117));
        assert_eq!(indexed(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(indexed(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(indexed(232), Color32::from_rgb(8, 8, 8));
        assert_eq!(colour(Color::Named(NamedColor::Foreground), FOREGROUND), FOREGROUND);
        assert_eq!(colour(Color::Named(NamedColor::Red), FOREGROUND), indexed(1));
        assert_eq!(colour(Color::Named(NamedColor::BrightRed), FOREGROUND), indexed(9));
    }

    #[test]
    fn a_png_has_its_signature_and_size() {
        let png = png_from_rgba(2, 1, &[255, 0, 0, 255, 0, 255, 0, 255]);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(&png[16..24], &[0, 0, 0, 2, 0, 0, 0, 1]);
        assert_eq!(crate::atelier::image_kind(&png), Some("png"));
    }

    #[test]
    fn hiding_the_input_line_keeps_the_rest_in_order() {
        // Claude Code: its box on rows 26 to 28, its status under it.
        let rows = rows_shown(30, Some((26, 28)), 27, false);
        assert_eq!(rows.len(), 27);
        assert_eq!(rows[..3], [0, 1, 2]);
        assert_eq!(rows[rows.len() - 2..], [25, 29], "the status comes right after what was above the box");

        // Less room: the oldest go, never the end.
        let rows = rows_shown(30, Some((26, 28)), 20, false);
        assert_eq!((rows[0], *rows.last().unwrap()), (7, 29));

        // Nothing hidden and all the room: as it is.
        assert_eq!(rows_shown(5, None, 5, false), vec![0, 1, 2, 3, 4]);
        // Scrolled back: the top is what is being read.
        assert_eq!(rows_shown(5, None, 3, true), vec![0, 1, 2]);
    }

    #[test]
    fn the_wheel_speaks_the_language_of_the_program() {
        let sgr = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert_eq!(wheel_bytes(true, sgr, 4, 9), Some(b"\x1b[<64;5;10M".to_vec()), "Claude Code scrolls itself");
        assert_eq!(wheel_bytes(false, sgr | TermMode::ALT_SCREEN, 0, 0), Some(b"\x1b[<65;1;1M".to_vec()));
        assert_eq!(wheel_bytes(true, TermMode::ALT_SCREEN, 0, 0), Some(b"\x1b[A".to_vec()), "a full-screen program without the mouse");
        assert_eq!(wheel_bytes(true, TermMode::empty(), 0, 0), None, "the terminal's own history");
    }

    #[test]
    fn a_big_screenshot_stays_small_and_intact() {
        // A 4K screen, in flat areas as a screenshot mostly is.
        let (width, height) = (3840, 2160);
        let rgba: Vec<u8> = (0..width * height).flat_map(|at| [(at / 90000 % 256) as u8, 40, 200, 255]).collect();
        let picture = png_from_rgba(width, height, &rgba);
        assert!(picture.len() < 2 * 1024 * 1024, "{} bytes", picture.len());
        let mut reader = png::Decoder::new(std::io::Cursor::new(&picture)).read_info().unwrap();
        let mut back = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut back).unwrap();
        assert!(back == rgba, "the same pixels");
    }

    #[test]
    fn an_impossible_picture_gives_nothing_rather_than_a_crash() {
        assert!(png_from_rgba(2, 2, &[1, 2, 3]).is_empty());
        assert_eq!(crate::atelier::image_kind(&png_from_rgba(2, 2, &[1, 2, 3])), None);
    }
}
