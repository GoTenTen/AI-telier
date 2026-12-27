//! What an agent writes on a line of the chat: **bold**, `code`, links and files to open; and
//! its tables. See `chat::markdown` for the rest.

use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use egui::text::{LayoutJob, TextFormat};
use egui::text_selection::LabelSelectionState;
use egui::{FontId, Galley, Pos2, Rect, Stroke, pos2};

use super::chat::append_marked;
use super::*;

/// A cell wider than this goes to the next line, when the table is too wide.
const CELL_MOST: f32 = 240.0;
const CELL_MARGIN: egui::Vec2 = vec2(12.0, 7.0);

/// Where a link leads.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Web(String),
    /// As it was written, and the line in it.
    File(String, Option<u32>),
}

/// A piece of a line, all written the same way.
#[derive(Clone, Debug, Default, PartialEq)]
struct Run {
    words: String,
    bold: bool,
    code: bool,
    target: Option<Target>,
}

/// Where an address leads; None for what is not opened from here.
fn target(written: &str) -> Option<Target> {
    // [words](address "title")
    let address = written.trim().split(" \"").next().unwrap_or("").trim_matches(['<', '>']);
    let lower = address.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return Some(Target::Web(address.to_owned()));
    }
    let path = if lower.starts_with("file:///") { &address[8..] } else { address };
    // Another machine's folder: looking at it would already sign in there.
    if path.is_empty() || path.starts_with(['#', '?']) || path.starts_with("//") || path.starts_with("\\\\") {
        return None;
    }
    // "C:" is a disk, "mailto:" is not a file.
    if path.split_once(':').is_some_and(|(scheme, rest)| scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && !rest.starts_with(|c: char| c.is_ascii_digit())) {
        return None;
    }
    let (path, line) = with_line(path);
    let path = unescaped(path);
    (!path.is_empty() && !path.starts_with("//") && !path.starts_with("\\\\")).then_some(Target::File(path, line))
}

/// "a.rs:42", "a.rs:42:7" or "a.rs#L42": the file, and the line.
fn with_line(path: &str) -> (&str, Option<u32>) {
    if let Some((file, line)) = path.rsplit_once("#L") {
        return (file, line.split('-').next().and_then(|line| line.parse().ok()));
    }
    let mut found = (path, None);
    for _ in 0..2 {
        match found.0.rsplit_once(':').and_then(|(file, line)| Some((file, line.split('-').next()?.parse().ok()?))) {
            Some((file, line)) if file.len() > 1 => found = (file, Some(line)),
            _ => break,
        }
    }
    found
}

/// "a%20b" is "a b".
fn unescaped(path: &str) -> String {
    let bytes = path.as_bytes();
    let (mut out, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        let hex = (bytes[at] == b'%').then(|| path.get(at + 1..at + 3).and_then(|two| u8::from_str_radix(two, 16).ok())).flatten();
        out.push(hex.unwrap_or(bytes[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| path.to_owned())
}

/// The pieces of a line.
fn runs(text: &str) -> Vec<Run> {
    let (mut out, mut run) = (Vec::<Run>::new(), Run::default());
    let flush = |out: &mut Vec<Run>, run: &mut Run| {
        if !run.words.is_empty() {
            out.push(run.clone());
            run.words.clear();
        }
    };
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '`' {
            flush(&mut out, &mut run);
            run.code = !run.code;
            rest = &rest[1..];
        } else if !run.code && rest.starts_with("**") {
            flush(&mut out, &mut run);
            run.bold = !run.bold;
            rest = &rest[2..];
        } else if !run.code && let Some((words, target, after)) = link(rest, text.len() == rest.len() || !text[..text.len() - rest.len()].ends_with(|c: char| c.is_alphanumeric())) {
            flush(&mut out, &mut run);
            out.push(Run { words, target: Some(target), ..run.clone() });
            rest = after;
        } else {
            run.words.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    flush(&mut out, &mut run);
    out
}

/// A link at the start of `text`: its words, where it leads, and what comes after. `fresh`:
/// not in the middle of a word.
fn link(text: &str, fresh: bool) -> Option<(String, Target, &str)> {
    let bracket = text.strip_prefix("![").or_else(|| text.strip_prefix('['));
    if let Some(inside) = bracket {
        let middle = inside.find("](")?;
        let words = &inside[..middle];
        let mut deep = 1;
        let end = inside[middle + 2..].char_indices().find(|(_, c)| {
            deep += match c { '(' => 1, ')' => -1, _ => 0 };
            deep == 0
        })?.0 + middle + 2;
        if words.contains('[') {
            return None;
        }
        let target = target(&inside[middle + 2..end])?;
        let mut words = words.replace("**", "").replace('`', "");
        if words.trim().is_empty() {
            words = inside[middle + 2..end].to_owned();
        }
        if let Target::File(_, Some(line)) = &target {
            let bare = with_line(&words).0.to_owned();
            words = format!("{bare} · ligne {line}");
        }
        return Some((words, target, &inside[end + 1..]));
    }
    // An address on its own.
    let (start, closed) = match text.strip_prefix('<') { Some(start) => (start, true), None => (text, false) };
    if !(fresh && (start.starts_with("https://") || start.starts_with("http://"))) {
        return None;
    }
    let mut address = &start[..start.find(|c: char| c.is_whitespace() || "<>\"`|*".contains(c)).unwrap_or(start.len())];
    if !closed {
        address = address.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']);
        while address.ends_with(')') && address.matches(')').count() > address.matches('(').count() {
            address = &address[..address.len() - 1];
        }
    }
    let after = &start[address.len()..];
    (address.split_once("//")?.1.contains('.') || address.contains("localhost"))
        .then(|| (address.to_owned(), Target::Web(address.to_owned()), if closed { after.strip_prefix('>').unwrap_or(after) } else { after }))
}

/// A text as it reads once drawn, without the signs.
pub(super) fn bare(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let words = |line: &str| runs(line).into_iter().map(|run| run.words).collect::<String>();
    let (mut out, mut at, mut code) = (Vec::new(), 0, false);
    while at < lines.len() {
        code ^= lines[at].trim_start().starts_with("```");
        if !code && let Some((table, long)) = table(&lines[at..]) {
            out.extend(std::iter::once(&table.head).chain(&table.rows).map(|row| row.iter().map(|cell| words(cell)).collect::<Vec<_>>().join(" · ")));
            at += long;
            continue;
        }
        out.push(if code { lines[at].to_owned() } else { words(lines[at]) });
        at += 1;
    }
    out.join("\n")
}

/// A line's text laid as it is written, with where its links are, by letters.
struct Line {
    job: LayoutJob,
    links: Vec<(Range<usize>, Target)>,
}

impl Line {
    fn new(lead: &str, text: &str, body: &FontId, ink: Color32) -> Self {
        let mut line = Self { job: LayoutJob::default(), links: Vec::new() };
        if !lead.is_empty() {
            line.job.append(lead, 0.0, TextFormat::simple(body.clone(), theme::WEAK()));
        }
        for run in runs(text) {
            let start = line.job.text.chars().count();
            let format = match (&run.target, run.code, run.bold) {
                (Some(Target::Web(_)), ..) => TextFormat::simple(if run.bold { theme::bold(body.size) } else { body.clone() }, theme::ACCENT()),
                (Some(Target::File(..)), ..) => TextFormat::simple(FontId::proportional(body.size - 1.0), theme::TEXT()),
                (None, true, _) => TextFormat { font_id: FontId::monospace(13.0), color: ink, background: theme::IDLE(), ..Default::default() },
                (None, false, true) => TextFormat::simple(theme::bold(body.size), ink),
                _ => TextFormat::simple(body.clone(), ink),
            };
            let file = matches!(run.target, Some(Target::File(..)));
            // A file is a small button: room inside, more on the left for its picture, drawn after.
            if file {
                line.job.append(&"\u{a0}".repeat(if theme::icon_font(1.0).is_some() { 6 } else { 2 }), 0.0, format.clone());
            }
            // It stays in one piece at the end of a line.
            let words = if file { run.words.replace(' ', "\u{a0}") } else { run.words };
            append_marked(&mut line.job, &words, &format);
            if file {
                line.job.append("\u{a0}\u{a0}", 0.0, format);
            }
            if let Some(target) = run.target {
                line.links.push((start..line.job.text.chars().count(), target));
            }
        }
        line
    }

    /// Draws it, and opens what is clicked; a file is looked for from `base`.
    fn show(self, ui: &mut egui::Ui, base: &Path) {
        if self.links.is_empty() {
            ui.add(egui::Label::new(self.job).wrap());
            return;
        }
        let (at, galley, response) = egui::Label::new(self.job).wrap().layout_in_ui(ui);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, galley.text()));
        let mut under = Vec::new();
        for (index, (letters, target)) in self.links.iter().enumerate() {
            let words: String = galley.text().chars().skip(letters.start).take(letters.len()).collect::<String>().replace('\u{a0}', " ");
            let places = places(&galley, at, letters);
            let shown: Vec<egui::Response> = places.iter().enumerate().map(|(row, place)| {
                let response = ui.interact(*place, response.id.with(("link", index, row)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, words.trim()));
                response
            }).collect();
            let lit = shown.iter().any(|r| r.hovered() || r.has_focus());
            let along = ui.ctx().animate_bool_with_time(response.id.with(("lit", index)), lit, theme::lasts(0.12));
            for (row, place) in places.iter().enumerate() {
                match target {
                    Target::File(..) => {
                        let place = place.expand2(vec2(-1.0, 0.5));
                        let edge = theme::mix(theme::mix(theme::CARD(), theme::STRONG(), 0.24), theme::ACCENT(), along);
                        ui.painter().rect(place, place.height() / 2.0, theme::mix(theme::IDLE(), theme::HOVER(), along), Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                        if row == 0 && let Some(font) = theme::icon_font(11.5) {
                            ui.painter().text(pos2(place.left() + 13.0, place.center().y), egui::Align2::CENTER_CENTER, icon::DOCUMENT, font, theme::WEAK());
                        }
                    }
                    Target::Web(_) => under.push((*place, along)),
                }
            }
            for response in shown {
                let clicked = response.clicked();
                response.on_hover_ui(|ui| {
                    ui.set_max_width(460.0);
                    ui.label(match target {
                        Target::Web(address) => address.clone(),
                        Target::File(path, line) => match found(base, path) {
                            Some(path) => format!("{}{}", path.display(), line.map(|line| format!(", ligne {line}")).unwrap_or_default()),
                            None => format!("Fichier introuvable : {path}"),
                        },
                    });
                });
                if clicked {
                    match target {
                        Target::Web(address) => ui.ctx().open_url(egui::OpenUrl::new_tab(address)),
                        Target::File(path, line) => match found(base, path) {
                            // A page is looked at here.
                            Some(path) if crate::page::is_page(&path) => {
                                let name = path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                                mockup::ask(ui.ctx(), path, name);
                            }
                            Some(path) => open_file(&path, *line),
                            None => {}
                        },
                    }
                }
            }
        }
        for (place, along) in under {
            ui.painter().hline(place.x_range(), place.bottom() - 1.0, Stroke::new(1.0, theme::ACCENT().gamma_multiply(along)));
        }
        LabelSelectionState::label_text_selection(ui, &response, at, galley, theme::TEXT(), Stroke::NONE);
    }
}

/// One line of the chat, `lead` before it (the dot of a list).
pub(super) fn line(ui: &mut egui::Ui, lead: &str, text: &str, body: &FontId, ink: Color32, base: &Path) {
    Line::new(lead, text, body, ink).show(ui, base);
}

/// Where some letters are once drawn: a box for each row they are on.
fn places(galley: &Galley, at: Pos2, letters: &Range<usize>) -> Vec<Rect> {
    let mut start = 0;
    let mut out = Vec::new();
    for placed in &galley.rows {
        let count = placed.row.char_count_excluding_newline().0;
        let (from, to) = (letters.start.max(start), letters.end.min(start + count));
        if from < to {
            // The first row can be taller than its words, which are at its foot.
            let bottom = at.y + placed.rect().bottom();
            let tall = placed.row.glyphs.iter().map(|glyph| glyph.line_height).fold(0.0, f32::max);
            let x = |letter: usize| at.x + placed.pos.x + placed.row.x_offset(egui::text::CharIndex(letter - start));
            out.push(Rect::from_min_max(pos2(x(from), bottom - tall), pos2(x(to), bottom)));
        }
        start += count + usize::from(placed.ends_with_newline);
    }
    out
}

/// The file a link names, if it is there.
fn found(base: &Path, path: &str) -> Option<PathBuf> {
    let path = base.join(path.replace('/', "\\"));
    // Never another machine's.
    let there = matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)));
    (there && path.exists()).then_some(path)
}

/// Files Windows shows or edits when they are opened. Any other could be a program: an agent
/// wrote the link, so it is only shown in its folder.
const SHOWN: [&str; 14] = ["txt", "md", "log", "json", "toml", "yaml", "yml", "csv", "png", "jpg", "jpeg", "gif", "webp", "pdf"];
const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "pdf"];

/// How a file is opened, never by running it: the program, and what it is given.
fn opener(path: &Path, line: Option<u32>, code: Option<PathBuf>) -> (PathBuf, Vec<String>) {
    let shown = path.display().to_string();
    let kind = path.extension().map(|kind| kind.to_string_lossy().to_lowercase()).unwrap_or_default();
    match code {
        Some(code) if !path.is_dir() && !PICTURES.contains(&kind.as_str()) =>
            (code, vec!["--goto".to_owned(), line.map(|line| format!("{shown}:{line}")).unwrap_or(shown)]),
        _ if path.is_dir() || SHOWN.contains(&kind.as_str()) => ("explorer".into(), vec![shown]),
        _ => ("explorer".into(), vec![format!("/select,{shown}")]),
    }
}

/// Visual Studio Code, if it is on this PC: it goes to the line.
fn vs_code() -> Option<PathBuf> {
    [("LOCALAPPDATA", "Programs"), ("ProgramFiles", "")].into_iter()
        .filter_map(|(top, under)| Some(PathBuf::from(std::env::var_os(top)?).join(under).join("Microsoft VS Code").join("Code.exe")))
        .find(|path| path.is_file())
}

pub(super) fn open_file(path: &Path, line: Option<u32>) {
    let (program, given) = opener(path, line, vs_code());
    let _ = std::process::Command::new(program).args(given).env_remove("ELECTRON_RUN_AS_NODE").spawn();
}

/// A table, as written.
pub(super) struct Table {
    head: Vec<String>,
    /// Columns said to be on the right, or full of numbers.
    right: Vec<bool>,
    rows: Vec<Vec<String>>,
}

fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = if line.ends_with("\\|") { line } else { line.strip_suffix('|').unwrap_or(line) };
    let (mut out, mut cell, mut code, mut letters) = (Vec::new(), String::new(), false, line.chars().peekable());
    while let Some(c) = letters.next() {
        match c {
            '\\' if letters.peek() == Some(&'|') => { cell.push('|'); letters.next(); }
            '|' if !code => out.push(std::mem::take(&mut cell).trim().to_owned()),
            _ => { code ^= c == '`'; cell.push(c); }
        }
    }
    out.push(cell.trim().to_owned());
    out
}

fn is_number(cell: &str) -> bool {
    let cell = cell.replace("**", "").replace('`', "");
    cell.contains(|c: char| c.is_ascii_digit()) && cell.chars().all(|c| c.is_ascii_digit() || ".,%+-−×x/€$ \u{a0}\u{202f}".contains(c))
}

/// The table that starts on the first line, and how many lines it takes.
pub(super) fn table(lines: &[&str]) -> Option<(Table, usize)> {
    let [first, rule, ..] = lines else { return None };
    if !first.contains('|') || !rule.contains('-') || !rule.contains('|') {
        return None;
    }
    let (head, rule) = (cells(first), cells(rule));
    let is_rule = |cell: &String| { let bare = cell.trim_matches(':'); !bare.is_empty() && bare.chars().all(|c| c == '-') };
    if head.len() != rule.len() || !rule.iter().all(is_rule) {
        return None;
    }
    let rows: Vec<Vec<String>> = lines[2..].iter().take_while(|line| line.contains('|')).map(|line| {
        let mut row = cells(line);
        row.resize(head.len(), String::new());
        row
    }).collect();
    let right = rule.iter().enumerate().map(|(at, rule)| match (rule.starts_with(':'), rule.ends_with(':')) {
        (false, true) => true,
        (false, false) => !rows.is_empty() && rows.iter().all(|row| is_number(&row[at])),
        _ => false,
    }).collect();
    let long = 2 + rows.len();
    Some((Table { head, right, rows }, long))
}

impl Table {
    /// Draws it, no wider than there is room: it slides sideways beyond.
    pub(super) fn show(&self, ui: &mut egui::Ui, id: egui::Id, ink: Color32, base: &Path) {
        let body = FontId::proportional(13.5);
        let (small, count) = (FontId::proportional(12.5), self.head.len());
        let lines = || std::iter::once((&self.head, &small, theme::WEAK())).chain(self.rows.iter().map(|row| (row, &body, ink)));
        let size = |ui: &egui::Ui, text: &str, font: &FontId, most: f32| {
            let mut job = Line::new("", text, font, ink).job;
            job.wrap.max_width = most;
            ui.fonts_mut(|fonts| fonts.layout_job(job)).size()
        };
        let mut wide = vec![0.0f32; count];
        for (row, font, _) in lines() {
            for (at, cell) in row.iter().enumerate() {
                wide[at] = wide[at].max(size(ui, cell, font, f32::INFINITY).x.ceil() + 1.0);
            }
        }
        let room = ui.available_width();
        let around = CELL_MARGIN.x * 2.0 * count as f32;
        if wide.iter().sum::<f32>() + around > room {
            // The widest give way first, down to what still reads well.
            let mut most = CELL_MOST;
            while most > 110.0 && wide.iter().map(|w| w.min(most)).sum::<f32>() + around > room {
                most -= 10.0;
            }
            wide.iter_mut().for_each(|w| *w = w.min(most));
        }
        let full = wide.iter().sum::<f32>() + around;
        ui.add_space(3.0);
        egui::ScrollArea::horizontal().id_salt(id).auto_shrink([true, true]).show(ui, |ui| {
            let tall: Vec<f32> = lines().map(|(row, font, _)| {
                row.iter().zip(&wide).map(|(cell, wide)| size(ui, cell, font, *wide).y).fold(0.0, f32::max).ceil() + CELL_MARGIN.y * 2.0
            }).collect();
            let (rect, _) = ui.allocate_exact_size(vec2(full, tall.iter().sum()), Sense::hover());
            let round = theme::round(9.0).min(9.0) as u8;
            let last = tall.len() - 1;
            let mut top = rect.top();
            for (at, (row, font, ink)) in lines().enumerate() {
                let place = Rect::from_min_size(pos2(rect.left(), top), vec2(full, tall[at]));
                top = place.bottom();
                let corners = egui::CornerRadius {
                    nw: if at == 0 { round } else { 0 }, ne: if at == 0 { round } else { 0 },
                    sw: if at == last { round } else { 0 }, se: if at == last { round } else { 0 },
                };
                if at == 0 {
                    ui.painter().rect_filled(place, corners, theme::STRONG().gamma_multiply(0.07));
                } else {
                    let lit = ui.ctx().animate_bool_with_time(id.with(("row", at)), ui.rect_contains_pointer(place), theme::lasts(0.12));
                    if lit > 0.0 {
                        ui.painter().rect_filled(place, corners, theme::ACCENT().gamma_multiply(0.14 * lit));
                    }
                    ui.painter().hline(place.x_range(), place.top(), Stroke::new(1.0, theme::STRONG().gamma_multiply(0.09)));
                }
                let mut left = place.left();
                for (column, cell) in row.iter().enumerate() {
                    let mut inside = Rect::from_min_size(pos2(left, place.top()), vec2(wide[column] + CELL_MARGIN.x * 2.0, tall[at])).shrink2(CELL_MARGIN);
                    left += wide[column] + CELL_MARGIN.x * 2.0;
                    if self.right[column] {
                        inside.min.x = inside.max.x - size(ui, cell, font, wide[column]).x.ceil() - 1.0;
                    }
                    let mut within = ui.new_child(egui::UiBuilder::new().id_salt((id, at, column)).max_rect(inside).layout(Layout::top_down(Align::Min)));
                    Line::new("", cell, font, ink).show(&mut within, base);
                }
            }
            ui.painter().rect_stroke(rect, f32::from(round), Stroke::new(1.0, theme::STRONG().gamma_multiply(0.16)), egui::StrokeKind::Inside);
        });
        ui.add_space(3.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn led(text: &str) -> Vec<(String, Option<Target>)> {
        runs(text).into_iter().map(|run| (run.words, run.target)).collect()
    }

    #[test]
    fn links_are_told_from_words() {
        let web = |address: &str| Some(Target::Web(address.to_owned()));
        let file = |path: &str, line| Some(Target::File(path.to_owned(), line));
        assert_eq!(led("Voir la [doc](https://a.fr/x_(y)), puis"), [("Voir la ".into(), None), ("doc".into(), web("https://a.fr/x_(y)")), (", puis".into(), None)]);
        assert_eq!(led("(https://a.fr/b)."), [("(".into(), None), ("https://a.fr/b".into(), web("https://a.fr/b")), (").".into(), None)]);
        assert_eq!(led("<https://a.fr>"), [("https://a.fr".into(), web("https://a.fr"))]);
        assert_eq!(led("[`Armes.luau`](src/Armes.luau:42)"), [("Armes.luau · ligne 42".into(), file("src/Armes.luau", Some(42)))]);
        assert_eq!(led("[Armes.luau:42](src/Armes.luau#L42)")[0].0, "Armes.luau · ligne 42");
        assert_eq!(led(r"[a](C:\Dev\a%20b.rs:3:7)"), [("a · ligne 3".into(), file(r"C:\Dev\a b.rs", Some(3)))]);
        // Left as they are.
        for text in ["un [choix] simple", "t[0](x", "[a](mailto:x@y.fr)", "[a](javascript:alert)", "[a](#titre)", r"[a](\\serveur\x)", "[a](//serveur/x)", "[a](%5C%5Cserveur/x)", "xhttps://a.fr"] {
            assert_eq!(led(text), [(text.to_owned(), None)], "{text}");
        }
        assert_eq!(led("`[a](b.rs)`"), [("[a](b.rs)".into(), None)], "code stays code");
    }

    #[test]
    fn a_table_is_read_with_its_numbers_on_the_right() {
        let lines = ["| Arme | Dégâts | État |", "|---|---|:--|", "| Arc | 55 | `a|b` |", "| Fusil | 3,5 % |", "", "Fin"];
        let (table, long) = table(&lines).unwrap();
        assert_eq!((long, table.head.len(), table.right), (4, 3, vec![false, true, false]));
        assert_eq!(table.rows, [vec!["Arc", "55", "`a|b`"], vec!["Fusil", "3,5 %", ""]]);
        for lines in [["a | b", "c | d"], ["| a |", "texte - | b"], ["| a | b |", "|---|"]] {
            assert!(super::table(&lines).is_none(), "{lines:?}");
        }
    }

    #[test]
    fn a_text_reads_without_its_signs() {
        assert_eq!(bare("**Le** [lien](https://a.fr)\n| a | b |\n|--|--|\n| 1 | `2` |\n```\n[a](b)\n```"), "Le lien\na · b\n1 · 2\n```\n[a](b)\n");
    }

    #[test]
    fn a_link_never_runs_a_program() {
        let code = || Some(PathBuf::from("Code.exe"));
        assert_eq!(opener(Path::new(r"C:\a\x.bat"), None, None), ("explorer".into(), vec![r"/select,C:\a\x.bat".to_owned()]));
        assert_eq!(opener(Path::new(r"C:\a\x.md"), Some(3), None), ("explorer".into(), vec![r"C:\a\x.md".to_owned()]));
        assert_eq!(opener(Path::new(r"C:\a\x.bat"), Some(3), code()), ("Code.exe".into(), vec!["--goto".to_owned(), r"C:\a\x.bat:3".to_owned()]));
        assert_eq!(opener(Path::new(r"C:\a\x.png"), None, code()).0, PathBuf::from("explorer"));
        assert!(found(Path::new(r"\\serveur\part"), "x").is_none() && found(&std::env::temp_dir(), "pas-la.txt").is_none());
    }
}
