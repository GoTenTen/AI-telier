//! Draws one terminal and turns the keyboard into what its program expects.

use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use eframe::egui;
use egui::{Color32, Event, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

use crate::terminal::{Size, Terminal};

const FONT_SIZE: f32 = 13.0;
const TITLE_HEIGHT: f32 = 24.0;
const BACKGROUND: Color32 = Color32::from_rgb(16, 18, 24);
const FOREGROUND: Color32 = Color32::from_rgb(220, 222, 228);

pub enum Action {
    None,
    Focus,
    Close,
}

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

pub fn panel(ui: &mut egui::Ui, terminal: &mut Terminal, rect: Rect, focused: bool) -> Action {
    let mut action = Action::None;
    let font = FontId::monospace(FONT_SIZE);
    let (cell_w, cell_h) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
    let title = Rect::from_min_size(rect.min, vec2(rect.width(), TITLE_HEIGHT));
    let body = Rect::from_min_max(pos2(rect.left(), title.bottom()), rect.max);
    let size = Size {
        columns: ((body.width() - 8.0) / cell_w).floor().max(10.0) as usize,
        lines: ((body.height() - 6.0) / cell_h).floor().max(3.0) as usize,
    };
    terminal.resize(size, (cell_w.ceil() as u16, cell_h.ceil() as u16));

    let id = egui::Id::new(("terminal", &terminal.title, rect.left() as i32));
    let response = ui.interact(rect, id, Sense::click());
    if response.clicked() {
        response.request_focus();
        action = Action::Focus;
    }
    if focused && !response.has_focus() {
        response.request_focus();
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, BACKGROUND);
    let accent = if focused { Color32::from_rgb(110, 140, 255) } else { Color32::from_gray(60) };
    painter.rect_stroke(rect, 4.0, Stroke::new(1.0, accent), StrokeKind::Inside);
    painter.text(title.left_center() + vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, &terminal.title,
                 FontId::proportional(13.0), FOREGROUND);
    let close = Rect::from_min_size(title.right_top() - vec2(58.0, -2.0), vec2(54.0, TITLE_HEIGHT - 4.0));
    let close_button = ui.interact(close, id.with("close"), Sense::click());
    painter.text(close.center(), egui::Align2::CENTER_CENTER, "Fermer", FontId::proportional(12.0),
                 if close_button.hovered() { Color32::WHITE } else { Color32::from_gray(150) });
    if close_button.clicked() {
        return Action::Close;
    }

    if response.has_focus() {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(response.id, egui::EventFilter {
                tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true,
            })
        });
        let app_cursor = terminal.term.lock().mode().contains(TermMode::APP_CURSOR);
        let events = ui.input(|input| input.events.clone());
        for event in events {
            if let Some(bytes) = bytes_for(&event, app_cursor) {
                terminal.term.lock().scroll_display(alacritty_terminal::grid::Scroll::Bottom);
                terminal.write(bytes);
            }
        }
    }
    if response.hovered() {
        let wheel = ui.input(|input| input.smooth_scroll_delta().y);
        if wheel != 0.0 {
            terminal.scroll((wheel / cell_h).round() as i32);
        }
    }
    draw(&painter, terminal, body, cell_w, cell_h, &font, focused);
    action
}

fn draw(painter: &egui::Painter, terminal: &Terminal, body: Rect, cell_w: f32, cell_h: f32, font: &FontId, focused: bool) {
    let origin: Pos2 = body.min + vec2(4.0, 2.0);
    let term = terminal.term.lock();
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let cursor = content.cursor;
    let mut rows: Vec<Vec<Run>> = Vec::new();
    let mut row_numbers: Vec<i32> = Vec::new();
    for item in content.display_iter {
        let cell = item.cell;
        if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let row = item.point.line.0 + offset;
        if row_numbers.last() != Some(&row) {
            row_numbers.push(row);
            rows.push(Vec::new());
        }
        let (mut fg, mut bg) = (colour(cell.fg, FOREGROUND), colour(cell.bg, BACKGROUND));
        if cell.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if cell.flags.contains(Flags::DIM) {
            fg = fg.gamma_multiply(0.7);
        }
        let wide = cell.flags.contains(Flags::WIDE_CHAR);
        let runs = rows.last_mut().expect("a row was just pushed");
        match runs.last_mut() {
            // Wide glyphs get a run of their own: they must sit on the grid.
            Some(run) if !wide && run.fg == fg && run.bg == bg && run.column + run.cells == item.point.column.0 => {
                run.text.push(cell.c);
                run.cells += 1;
            }
            _ => runs.push(Run {
                column: item.point.column.0,
                text: cell.c.to_string(),
                fg,
                bg,
                cells: if wide { 2 } else { 1 },
            }),
        }
    }
    for (row, runs) in row_numbers.iter().zip(&rows) {
        let y = origin.y + *row as f32 * cell_h;
        for run in runs {
            let x = origin.x + run.column as f32 * cell_w;
            if run.bg != BACKGROUND {
                let size = vec2(run.cells as f32 * cell_w, cell_h);
                painter.rect_filled(Rect::from_min_size(pos2(x, y), size), 0.0, run.bg);
            }
            let text = run.text.trim_end();
            if !text.is_empty() {
                painter.text(pos2(x, y), egui::Align2::LEFT_TOP, text, font.clone(), run.fg);
            }
        }
    }
    let row = cursor.point.line.0 + offset;
    if row >= 0 && content.mode.contains(TermMode::SHOW_CURSOR) {
        let at = pos2(origin.x + cursor.point.column.0 as f32 * cell_w, origin.y + row as f32 * cell_h);
        let box_ = Rect::from_min_size(at, vec2(cell_w, cell_h));
        if focused {
            painter.rect_filled(box_, 0.0, FOREGROUND.gamma_multiply(0.45));
        } else {
            painter.rect_stroke(box_, 0.0, Stroke::new(1.0, FOREGROUND.gamma_multiply(0.5)), StrokeKind::Inside);
        }
    }
}

/// What one keyboard event sends to the program, as a real terminal would.
pub fn bytes_for(event: &Event, app_cursor: bool) -> Option<Vec<u8>> {
    match event {
        Event::Text(text) => Some(text.as_bytes().to_vec()),
        Event::Paste(text) => Some(text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()),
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

/// Saves a picture as an uncompressed PNG: only the probe uses it, no need for a library.
pub fn save_png(path: &std::path::Path, image: &egui::ColorImage) -> std::io::Result<()> {
    fn crc(data: &[u8]) -> u32 {
        let mut value = !0u32;
        for byte in data {
            value ^= *byte as u32;
            for _ in 0..8 {
                value = if value & 1 == 1 { (value >> 1) ^ 0xEDB8_8320 } else { value >> 1 };
            }
        }
        !value
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let (width, height) = (image.size[0], image.size[1]);
    let mut raw = Vec::with_capacity((width * 3 + 1) * height);
    for row in image.pixels.chunks(width) {
        raw.push(0);
        for pixel in row {
            raw.extend([pixel.r(), pixel.g(), pixel.b()]);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    while let Some(block) = blocks.next() {
        zlib.push(u8::from(blocks.peek().is_none()));
        zlib.extend((block.len() as u16).to_le_bytes());
        zlib.extend((!(block.len() as u16)).to_le_bytes());
        zlib.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + *byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    zlib.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend((width as u32).to_be_bytes());
    header.extend((height as u32).to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    std::fs::write(path, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, modifiers: egui::Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn control_keys_reach_the_program() {
        assert_eq!(bytes_for(&Event::Copy, false), Some(vec![3]), "Ctrl+C interrupts, it does not copy");
        assert_eq!(bytes_for(&key(Key::D, egui::Modifiers::CTRL), false), Some(vec![4]));
        assert_eq!(bytes_for(&key(Key::Enter, egui::Modifiers::NONE), false), Some(b"\r".to_vec()));
        assert_eq!(bytes_for(&key(Key::Tab, egui::Modifiers::SHIFT), false), Some(b"\x1b[Z".to_vec()));
    }

    #[test]
    fn arrows_follow_the_programs_mode() {
        assert_eq!(bytes_for(&key(Key::ArrowUp, egui::Modifiers::NONE), false), Some(b"\x1b[A".to_vec()));
        assert_eq!(bytes_for(&key(Key::ArrowUp, egui::Modifiers::NONE), true), Some(b"\x1bOA".to_vec()));
    }

    #[test]
    fn a_paste_uses_the_terminals_line_ending() {
        let paste = Event::Paste("a\r\nb\nc".to_owned());
        assert_eq!(bytes_for(&paste, false), Some(b"a\rb\rc".to_vec()));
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
}
