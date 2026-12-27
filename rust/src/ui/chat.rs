//! The aesthetic mode: a Claude Code or Antigravity session drawn as a chat, over its terminal,
//! which keeps running behind. See `crate::chat` for what is read and how.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use egui::text::{LayoutJob, TextFormat};
use egui::{FontId, Stroke};

use super::*;
use crate::chat::{Family, Follower, Item, Menu, Picture};

/// How often the conversation's file is looked for again (a new conversation
/// can start in the same session), and read for what is new.
const FIND_EVERY: f32 = 3.0;
const READ_EVERY: f32 = 0.4;
/// The widest a bubble gets, as a share of the pane.
const BUBBLE_SHARE: f32 = 0.78;
/// How many of the last things said are drawn; older ones on demand, as many again.
const SHOWN: usize = 150;
/// A message of the player's longer than this is folded, to unfold on demand.
const FOLD_LINES: usize = 8;
const FOLD_CHARS: usize = 600;

/// One session's chat, kept between frames.
pub(super) struct Chat {
    /// It waits for an answer of the player, seen the last time it was drawn.
    pub(super) asks: bool,
    /// Read in the background: a long conversation takes a moment the first time.
    follower: Arc<Mutex<Follower>>,
    reading: Arc<AtomicBool>,
    /// What the reader last published, for drawing.
    items: Arc<Mutex<Arc<Vec<Item>>>>,
    found_at: Option<Instant>,
    read_at: Option<Instant>,
    shown: usize,
    draft: String,
    /// Pictures to send with what is written.
    pub pictures: Vec<Picture>,
    /// A message with pictures is on its way: they take a moment.
    pub sending: Arc<AtomicBool>,
    /// The tool lines unfolded, by their place in the conversation.
    open: HashSet<usize>,
    /// The player asked to see the terminal instead.
    pub terminal: bool,
    /// How tall the bottom part was drawn last time.
    pub bottom: f32,
    /// A dictation started here goes into `draft`, not the terminal.
    pub dictating: bool,
    /// The keyboard goes to `draft` at the next frame.
    pub focus_draft: bool,
    /// What names the session across openings, and what is kept of `draft` under it.
    lasting: Option<String>,
    kept: String,
    kept_at: Option<Instant>,
    /// The line to write in, to know if it has the keyboard before drawing it.
    field: Option<egui::Id>,
    /// An earlier message brought back with the arrows: how many back, and its words.
    recalled: Option<(usize, String)>,
    /// Looking for words in what was said (Ctrl+F).
    find: Option<Find>,
    /// How many things said were there at the last frame, and those that came since, with when.
    known: Option<usize>,
    arrived: HashMap<usize, f64>,
}

/// How long a message takes to come in from its side, how far from, and between two that come together.
const COMES: f64 = 0.32;
const COMES_FROM: f32 = 26.0;
const COMES_APART: f64 = 0.09;
/// More than this at once is a conversation being read, not messages coming.
const COMES_MOST: usize = 8;

/// What is looked for in a conversation.
#[derive(Default)]
struct Find {
    text: String,
    /// What was last looked through: the conversation's length, and the words.
    seen: (usize, String),
    /// The messages that have the words, the newest first.
    hits: Vec<usize>,
    at: usize,
    /// To bring into sight at the next frame.
    jump: bool,
    /// The line takes the keyboard at the next frame.
    focus: bool,
}

impl Find {
    fn look(&mut self, items: &[Item]) {
        if self.seen.0 == items.len() && self.seen.1 == self.text {
            return;
        }
        let (new_words, held) = (self.seen.1 != self.text, self.hits.get(self.at).copied());
        self.seen = (items.len(), self.text.clone());
        let wanted: Vec<char> = plain(self.text.trim());
        self.hits = if wanted.is_empty() { Vec::new() } else {
            items.iter().enumerate().rev().filter(|(_, item)| match item {
                Item::Asked(text) => !places(&plain(&asked_words(text)), &wanted).is_empty(),
                // As it is drawn: without its signs.
                Item::Said(text) => !places(&plain(&written::bare(text)), &wanted).is_empty(),
                _ => false,
            }).map(|(at, _)| at).collect()
        };
        // Something new was said: the one being looked at stays.
        self.at = if new_words { 0 } else { held.and_then(|held| self.hits.iter().position(|hit| *hit == held)).unwrap_or(0) };
        self.jump |= new_words && !self.hits.is_empty();
    }

    /// The next older one, or newer; round to the other end after the last.
    fn step(&mut self, older: bool) {
        if !self.hits.is_empty() {
            let count = self.hits.len();
            self.at = (self.at + if older { 1 } else { count - 1 }) % count;
            self.jump = true;
        }
    }
}

/// A text's letters without capitals or accents, as many as it has.
fn plain(text: &str) -> Vec<char> {
    text.chars().map(|c| {
        let c = c.to_lowercase().next().unwrap_or(c);
        match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            '’' => '\'',
            '\u{a0}' | '\u{202f}' => ' ',
            other => other,
        }
    }).collect()
}

/// Where the words are in a text, by letters, one after the other.
fn places(text: &[char], wanted: &[char]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut at = 0;
    while !wanted.is_empty() && at + wanted.len() <= text.len() {
        if text[at..at + wanted.len()] == *wanted {
            found.push(at);
            at += wanted.len();
        } else {
            at += 1;
        }
    }
    found
}

thread_local! {
    /// The words looked for, marked in what is being drawn.
    static MARKED: std::cell::RefCell<Vec<char>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Adds a text to a line, the words looked for on a light of their own.
pub(super) fn append_marked(job: &mut LayoutJob, text: &str, format: &TextFormat) {
    MARKED.with_borrow(|wanted| {
        let letters: Vec<char> = text.chars().collect();
        let mut from = 0;
        for at in places(&plain(text), wanted) {
            if at > from {
                job.append(&letters[from..at].iter().collect::<String>(), 0.0, format.clone());
            }
            from = at + wanted.len();
            job.append(&letters[at..from].iter().collect::<String>(), 0.0, TextFormat { background: WAIT.gamma_multiply(0.45), ..format.clone() });
        }
        if from < letters.len() {
            job.append(&letters[from..].iter().collect::<String>(), 0.0, format.clone());
        }
    });
}

impl Default for Chat {
    fn default() -> Self {
        Chat { asks: false, follower: Default::default(), reading: Default::default(), items: Default::default(), found_at: None, read_at: None,
               shown: SHOWN, draft: String::new(), pictures: Vec::new(), sending: Default::default(), open: HashSet::new(), terminal: false, bottom: 56.0, dictating: false, focus_draft: false,
               lasting: None, kept: String::new(), kept_at: None, field: None, recalled: None, find: None, known: None, arrived: HashMap::new() }
    }
}

impl Chat {
    /// Something to send, and nothing still on its way.
    fn ready(&self) -> bool {
        (!self.draft.trim().is_empty() || !self.pictures.is_empty()) && !self.sending.load(Ordering::SeqCst)
    }

    /// The up arrow in an empty line brings back what the player sent before, older
    /// and older; the down arrow comes back. A line being written keeps its arrows.
    fn recall(&mut self, ui: &egui::Ui) {
        let browsing = self.recalled.as_ref().is_some_and(|(_, words)| *words == self.draft);
        if !self.field.is_some_and(|id| ui.memory(|m| m.has_focus(id))) || !(browsing || self.draft.is_empty()) {
            return;
        }
        let (up, down) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)));
        let back = if browsing { self.recalled.as_ref().map_or(0, |(back, _)| *back) } else { 0 };
        let wanted = if up { back + 1 } else if down && back > 0 { back - 1 } else { return };
        if wanted == 0 {
            self.recalled = None;
            self.draft.clear();
            return;
        }
        let items = self.said();
        let mut sent: Vec<String> = items.iter().rev().filter_map(|item| match item {
            Item::Asked(text) if !text.contains("[Ai-telier") => Some(asked_words(text)),
            _ => None,
        }).collect();
        sent.dedup();
        let Some(words) = sent.into_iter().nth(wanted - 1) else { return };
        self.draft = words.clone();
        self.recalled = Some((wanted, words));
        self.focus_draft = true;
    }

    /// Tab or the right arrow in an empty line writes what Claude Code predicts there, without sending it.
    fn complete(&mut self, ui: &egui::Ui, suggestion: &str) {
        if !self.field.is_some_and(|id| ui.memory(|m| m.has_focus(id))) {
            return;
        }
        let none = egui::Modifiers::NONE;
        if ui.input_mut(|i| i.modifiers.is_none() && (i.consume_key(none, egui::Key::Tab) || i.consume_key(none, egui::Key::ArrowRight))) {
            self.draft = suggestion.to_owned();
            self.focus_draft = true;
        }
    }

    /// How many messages are still sliding in.
    pub(super) fn arriving(&self) -> usize {
        self.arrived.len()
    }

    /// What was said, as last read.
    pub(super) fn said(&self) -> Arc<Vec<Item>> {
        self.items.lock().unwrap().clone()
    }
}

/// It works on an answer.
fn works(ui: &mut egui::Ui, terminal: &Terminal) {
    ui.horizontal(|ui| {
        busy(ui);
        ui.weak(format!("{} travaille…", who(terminal)));
    });
    ui.add_space(4.0);
}

pub(super) type Chats = HashMap<String, Chat>;

impl App {
    /// Whether this session is drawn as a chat now.
    pub(super) fn shows_chat(&self, terminal: &Terminal) -> bool {
        self.chat_wanted(terminal)
            && !self.chats.get(&terminal.id).is_some_and(|chat| chat.terminal)
    }

    /// Whether the aesthetic mode is on for this program: Claude and Antigravity,
    /// or only one of them, as the player chose.
    fn chat_wanted(&self, terminal: &Terminal) -> bool {
        let settings = &self.state["settings"];
        let kind = terminal.spec.kind.as_str();
        let chosen = settings["aesthetic_for"].as_str().unwrap_or("both");
        settings["aesthetic"] == "on" && matches!(kind, "claude" | "antigravity") && (chosen == "both" || chosen == kind)
    }

    /// The small switch in the session's top bar: the chat or the terminal behind it.
    pub(super) fn chat_switch(&mut self, ui: &mut egui::Ui, terminal: &Terminal) {
        if !self.chat_wanted(terminal) {
            return;
        }
        let chat = self.chats.entry(terminal.id.clone()).or_default();
        let label = if chat.terminal { "Voir le chat" } else { "Voir le terminal" };
        if tiny(ui, label).on_hover_text("Le terminal tourne toujours derrière le chat").clicked() {
            chat.terminal = !chat.terminal;
        }
    }

    /// The session as a chat: the conversation, a menu waiting for an answer, the box to write in.
    pub(super) fn chat_view(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>, rect: egui::Rect) {
        let view = terminal.view();
        let alive = view["alive"] == true;
        self.refresh_chat(ui, terminal, READ_EVERY);
        let screen = if alive { terminal.screen_text() } else { String::new() };
        let menu = crate::chat::menu(&screen);
        // A question the chat cannot draw as buttons (Antigravity's own): answered in the terminal.
        let elsewhere = alive && menu.is_none() && crate::terminal::asks_the_player(&screen);
        // In the roulette, the card is its frame.
        if !self.one_by_one() {
            ui.painter().rect_filled(rect, 8.0, theme::PANEL());
            ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, theme::EDGE()), egui::StrokeKind::Inside);
        }
        let inner = rect.shrink2(vec2(14.0, 10.0));
        // Under the roulette's controls, the conversation goes on to the card's end.
        let covered = self.covered(&terminal.id);
        // The bottom part (menu, "working", the box to write in) as tall as it was
        // last time; the conversation takes the rest.
        let reserve = self.chats.get(&terminal.id).map_or(56.0, |chat| chat.bottom).clamp(if self.bar_to.is_some() { 0.0 } else { 40.0 }, inner.height() * 0.7);
        let bottom = inner.with_min_y(inner.bottom() - reserve).with_max_y(inner.bottom() + 400.0);
        let mut above = inner.with_max_y(bottom.top() - 8.0);
        // Under a band of glass, the conversation goes on to the card's top.
        let mut band = self.roulette.band;
        if band > 0.0 {
            above.min.y = rect.top() + 1.0;
        }
        if self.finds_here(ui, terminal) {
            if band > 0.0 {
                above.min.y += band + 8.0;
                band = 0.0;
            }
            let line = above.with_max_y(above.top() + 34.0);
            above.min.y = line.bottom() + 8.0;
            ui.scope_builder(egui::UiBuilder::new().max_rect(line), |ui| self.find_line(ui, terminal));
        }
        let used = ui.scope_builder(egui::UiBuilder::new().max_rect(bottom), |ui| {
            if view["working"] == true && menu.is_none() && covered == 0.0 {
                works(ui, terminal);
            }
            if let Some(menu) = &menu {
                choices(ui, terminal, menu);
                ui.add_space(6.0);
            }
            if elsewhere {
                let mut go = false;
                egui::Frame::new().fill(theme::CARD()).corner_radius(10.0).inner_margin(egui::Margin::symmetric(12, 8)).glazed(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{} attend ta réponse dans le terminal.", who(terminal)));
                        go = push(ui, "Répondre dans le terminal").clicked();
                    });
                });
                if go {
                    self.chats.entry(terminal.id.clone()).or_default().terminal = true;
                }
                ui.add_space(6.0);
            }
            if alive && self.bar_to.is_some() {
                // The roulette has one bar for them all.
            } else if alive {
                if self.composer(ui, terminal) {
                    self.send_draft(terminal);
                }
            } else {
                ui.weak("Session fermée.");
            }
        }).response.rect.height();
        let chat = self.chats.entry(terminal.id.clone()).or_default();
        chat.asks = menu.is_some() || elsewhere;
        if (chat.bottom - used).abs() > 0.5 {
            chat.bottom = used;
            ui.ctx().request_repaint();
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(above), |ui| {
            egui::ScrollArea::vertical().id_salt(("chat", &terminal.id)).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                if band > 0.0 {
                    ui.add_space(band + 6.0);
                }
                self.conversation(ui, terminal);
                if covered > 0.0 {
                    if view["working"] == true {
                        works(ui, terminal);
                    }
                    ui.add_space((covered - 10.0).max(0.0));
                }
            });
        });
        self.voice_bubble(ui, terminal, above.with_max_y(above.bottom() - covered));
        if alive && view["working"] == true {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(READ_EVERY));
        }
    }

    /// Whether words are being looked for in this chat. Ctrl+F starts it in the one written to.
    fn finds_here(&mut self, ui: &egui::Ui, terminal: &Terminal) -> bool {
        let written_to = match &self.bar_to {
            Some(to) => *to == terminal.id,
            None => self.focused.as_ref().is_none_or(|id| *id == terminal.id),
        };
        let chat = self.chats.entry(terminal.id.clone()).or_default();
        if written_to && matches!(self.dialog, Dialog::None) && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            chat.find.get_or_insert_default().focus = true;
        }
        // To see it in a probe's picture: ATELIER_PROBE_FIND=words.
        if chat.find.is_none() && self.probe.is_some() && let Ok(text) = std::env::var("ATELIER_PROBE_FIND") {
            chat.find = Some(Find { text, ..Find::default() });
        }
        chat.find.is_some()
    }

    /// The line to look for words: how many messages have them, and the arrows to go from one to the next.
    fn find_line(&mut self, ui: &mut egui::Ui, terminal: &Terminal) {
        let Some(chat) = self.chats.get_mut(&terminal.id) else { return };
        let items = chat.said();
        let Some(find) = chat.find.as_mut() else { return };
        let mut close = false;
        ui.painter().rect_filled(ui.max_rect(), 9.0, theme::CARD());
        ui.painter().rect_stroke(ui.max_rect(), 9.0, Stroke::new(1.0, theme::EDGE()), egui::StrokeKind::Inside);
        ui.scope_builder(egui::UiBuilder::new().max_rect(ui.max_rect().shrink2(vec2(8.0, 4.0))), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = |ui: &mut egui::Ui, sign: char, letter: &str, label: &str| {
                    let text = theme::icon_font(11.0).map_or_else(|| RichText::new(letter), |font| RichText::new(sign.to_string()).font(font));
                    let response = ui.add_sized(vec2(26.0, 24.0), egui::Button::new(text).frame_when_inactive(false));
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
                    response.on_hover_text(label).clicked()
                };
                close = button(ui, '\u{E711}', "×", "Fermer la recherche");
                if button(ui, icon::CHEVRON_DOWN, "v", "Résultat plus récent") {
                    find.step(false);
                }
                if button(ui, icon::CHEVRON_UP, "^", "Résultat plus ancien") {
                    find.step(true);
                }
                find.look(&items);
                let count = match (find.text.trim().is_empty(), find.hits.len()) {
                    (true, _) => String::new(),
                    (_, 0) => "rien trouvé".to_owned(),
                    (_, many) => format!("{} sur {many}", find.at + 1),
                };
                ui.label(RichText::new(count).small().color(theme::WEAK()));
                let field = ui.add(egui::TextEdit::singleline(&mut find.text).hint_text("Chercher dans la conversation")
                    .desired_width(ui.available_width()).frame(egui::Frame::NONE).id_salt(("find", &terminal.id)));
                field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Chercher dans la conversation"));
                if std::mem::take(&mut find.focus) {
                    field.request_focus();
                }
                let (enter, back, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.shift, i.key_pressed(egui::Key::Escape)));
                if field.lost_focus() && enter {
                    find.step(!back);
                    field.request_focus();
                }
                close |= escape && (field.has_focus() || field.lost_focus());
                // What was just typed, at once.
                find.look(&items);
            });
        });
        if close {
            chat.find = None;
            chat.focus_draft = true;
        }
    }

    /// Looks for what is new, in the background, now and then.
    pub(super) fn refresh_chat(&mut self, ui: &egui::Ui, terminal: &Arc<Terminal>, every: f32) {
        // To see one waiting, in a probe's picture: ATELIER_PROBE_PASTED=file.png.
        if self.probe.is_some() && self.chats.get(&terminal.id).is_none_or(|chat| chat.read_at.is_none())
            && let Some(raw) = std::env::var_os("ATELIER_PROBE_PASTED").and_then(|file| std::fs::read(file).ok()) {
            self.picture_in_chat(terminal, &raw);
        }
        let chat = self.chats.entry(terminal.id.clone()).or_default();
        let due = |at: Option<Instant>, every: f32| at.is_none_or(|at| at.elapsed().as_secs_f32() >= every);
        if !due(chat.read_at, every) || chat.reading.swap(true, Ordering::SeqCst) {
            return;
        }
        chat.read_at = Some(Instant::now());
        let find = due(chat.found_at, FIND_EVERY) || chat.follower.lock().unwrap().path.is_none();
        if find {
            chat.found_at = Some(Instant::now());
        }
        let (atelier, terminal, ctx) = (self.atelier.clone(), terminal.clone(), ui.ctx().clone());
        let (follower, reading, items) = (chat.follower.clone(), chat.reading.clone(), chat.items.clone());
        std::thread::spawn(move || {
            let mut follower = follower.lock().unwrap();
            let path = if find { atelier.transcript(&terminal) } else { follower.path.clone() };
            let before = follower.path.clone();
            if follower.follow(path) || follower.path != before {
                *items.lock().unwrap() = Arc::new(follower.conversation.items.clone());
                ctx.request_repaint();
            }
            reading.store(false, Ordering::SeqCst);
        });
    }

    fn conversation(&mut self, ui: &mut egui::Ui, terminal: &Terminal) {
        let moving = self.moving();
        let Some(chat) = self.chats.get_mut(&terminal.id) else { return };
        let items = chat.items.lock().unwrap().clone();
        if items.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| ui.weak("La conversation apparaîtra ici dès le premier message."));
            return;
        }
        let width = ui.available_width();
        let now = ui.input(|i| i.time);
        let before = chat.known.replace(items.len());
        if let Some(before) = before && items.len() > before && items.len() - before <= COMES_MOST && Clock::of(ui.ctx()).front && moving {
            chat.arrived.extend((before..items.len()).map(|at| (at, now + (at - before) as f64 * COMES_APART)));
        } else if before.is_some_and(|before| items.len() < before) {
            chat.arrived.clear();
        }
        chat.arrived.retain(|_, at| now - *at < COMES);
        if !chat.arrived.is_empty() {
            ui.ctx().request_repaint();
        }
        let sought = chat.find.as_ref().and_then(|find| find.hits.get(find.at).copied());
        let jump = chat.find.as_mut().is_some_and(|find| std::mem::take(&mut find.jump));
        if let (true, Some(at)) = (jump, sought) {
            // Further back than what is drawn, or folded: all of it shows.
            chat.shown = chat.shown.max(items.len() - at);
            if matches!(&items[at], Item::Asked(text) if folded(text).1 || text.contains("<pasted_content")) {
                chat.open.insert(at);
            }
        }
        MARKED.set(chat.find.as_ref().map(|find| plain(find.text.trim())).unwrap_or_default());
        let found = |ui: &egui::Ui, at: usize, place: egui::Rect| {
            if sought == Some(at) {
                ui.painter().rect_stroke(place.expand(2.0), 15.0, Stroke::new(1.5, WAIT), egui::StrokeKind::Outside);
                if jump {
                    ui.scroll_to_rect(place, Some(Align::Center));
                }
            }
        };
        let showing = self.mockup.as_ref().map(|open| open.file.clone());
        let first = items.len().saturating_sub(chat.shown);
        if first > 0 {
            ui.vertical_centered(|ui| {
                if tiny(ui, format!("Messages précédents ({first})")).clicked() {
                    chat.shown += SHOWN;
                }
            });
            ui.add_space(8.0);
        }
        for (at, item) in items.iter().enumerate().skip(first) {
            // One that just came slides in from its side: only its picture moves.
            let along = chat.arrived.get(&at).map_or(1.0, |from| ((now - from) / COMES).clamp(0.0, 1.0) as f32);
            let side = if matches!(item, Item::Asked(_) | Item::Pictures(_)) { 1.0 } else { -1.0 };
            let moved = vec2(side * COMES_FROM * (1.0 - egui::emath::easing::back_out(along)), 0.0);
            ui.scope(|ui| { ui.with_visual_transform(egui::emath::TSTransform::from_translation(moved), |ui| {
            if along < 1.0 {
                ui.set_opacity(egui::emath::easing::cubic_out(along));
            }
            match item {
                Item::Asked(text) => {
                    let open = chat.open.contains(&at);
                    let (toggled, place) = ui.with_layout(Layout::right_to_left(Align::Min), |ui| asked_bubble(ui, text, width, open)).inner;
                    found(ui, at, place);
                    copy_beside(ui, at, place, true, "Copier ce que tu as écrit", || asked_words(text));
                    if toggled {
                        if open { chat.open.remove(&at); } else { chat.open.insert(at); }
                    }
                }
                Item::Pictures(sent) => pictures::sent(ui, &mut self.textures, sent, width),
                Item::Said(text) => {
                    let place = bubble(ui, text, width, theme::CARD(), theme::TEXT(), &terminal.spec.folder);
                    found(ui, at, place);
                    copy_beside(ui, at, place, false, "Copier la réponse", || text.clone());
                }
                Item::Note(text) => {
                    ui.vertical_centered(|ui| ui.label(RichText::new(text).small().color(theme::WEAK())));
                }
                Item::Tools(tools) if tools.family == Family::Mockup && !tools.failed() => {
                    for call in &tools.calls {
                        let file = PathBuf::from(call.detail.replace('/', "\\"));
                        if mockup::card(ui, &call.title, &file, showing.as_ref() == Some(&file)) {
                            // Its discussion stays beside it.
                            self.reveal = Some(format!("t-{}", terminal.id));
                        }
                    }
                }
                Item::Tools(tools) => {
                    let open = chat.open.contains(&at);
                    if tool_line(ui, tools, open) {
                        if open { chat.open.remove(&at); } else { chat.open.insert(at); }
                    }
                    if open {
                        tool_detail(ui, tools);
                    }
                }
            }
            }) });
            ui.add_space(8.0);
        }
        MARKED.set(Vec::new());
    }

    /// The line to write in, with its tools. True when it asks to be sent.
    pub(super) fn composer(&mut self, ui: &mut egui::Ui, terminal: &Arc<Terminal>) -> bool {
        let mut send = false;
        self.waiting_pictures(ui, terminal);
        // Aligned at the top: centred, the line would take all the height there is.
        // From the right: send, the microphone, the line, the + for images.
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            send = self.send_button(ui, terminal);
            let (place, _) = ui.allocate_exact_size(vec2(TOOLS.y, 34.0), Sense::hover());
            let tool = |place: egui::Rect| egui::Rect::from_center_size(place.center(), vec2(TOOLS.y, TOOLS.y));
            ui.scope_builder(egui::UiBuilder::new().max_rect(tool(place)), |ui| self.microphone_button(ui, terminal));
            let room = ui.available_width() - TOOLS.y - ui.spacing().item_spacing.x;
            let hint = format!("Écris à {}…  (Maj+Entrée : à la ligne)", who(terminal));
            let (asked, field) = self.draft_field(ui, terminal, room, &hint, true);
            send |= asked;
            let led = self.state["tasks"].as_array().into_iter().flatten().any(|t| terminal.spec.task.as_deref() == t["id"].as_str() && (t["super"] == true || t["subagent"] == true));
            let time = self.drift(ui.ctx());
            theme::living_edge(ui.painter(), field.rect, 7.0, time, led);
            let (place, _) = ui.allocate_exact_size(vec2(TOOLS.y, 34.0), Sense::hover());
            ui.scope_builder(egui::UiBuilder::new().max_rect(tool(place)), |ui| self.bar_images_menu(ui, terminal));
        });
        send
    }

    /// The round button that sends what is written. True when clicked with something to send.
    pub(super) fn send_button(&mut self, ui: &mut egui::Ui, terminal: &Terminal) -> bool {
        let (rect, response) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
        let ready = self.chats.entry(terminal.id.clone()).or_default().ready();
        let fill = if !ready { if theme::is_glass() { theme::STRONG().gamma_multiply(0.12) } else { theme::IDLE() } } else if response.hovered() { theme::ACCENT_HOVER() } else { theme::ACCENT() };
        ui.painter().circle_filled(rect.center(), 17.0, fill);
        match theme::icon_font(15.0) {
            Some(font) => { ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, '\u{E74A}', font, theme::DEEP()); }
            None => { ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "↑", FontId::proportional(16.0), theme::DEEP()); }
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Envoyer à {}", who(terminal))));
        response.on_hover_text("Envoyer (Entrée)").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && ready
    }

    /// The line to write in, in a box of its own or not. True when Enter asks to send it.
    pub(super) fn draft_field(&mut self, ui: &mut egui::Ui, terminal: &Terminal, room: f32, hint: &str, boxed: bool) -> (bool, egui::Response) {
        let lasting = self.atelier.lasting_id(terminal);
        let chat = self.chats.entry(terminal.id.clone()).or_default();
        if chat.lasting.is_none() && let Some(lasting) = lasting {
            chat.kept = self.atelier.kept_draft(&lasting);
            chat.lasting = Some(lasting);
            if chat.draft.is_empty() {
                chat.draft = chat.kept.clone();
            }
        }
        chat.recall(ui);
        let suggestion = if chat.draft.is_empty() && chat.pictures.is_empty() { terminal.suggestion() } else { None };
        if let Some(suggestion) = &suggestion {
            chat.complete(ui, suggestion);
        }
        let hint = suggestion.as_ref().map_or_else(|| hint.to_owned(), |words| format!("{words}   (Tab : compléter)"));
        let mut field = egui::TextEdit::multiline(&mut chat.draft)
            .hint_text(hint)
            // Tab completes, instead of leaving the line.
            .lock_focus(suggestion.is_some())
            .desired_rows(1)
            .desired_width(room)
            .id_salt(("draft", &terminal.id));
        field = if boxed { field.margin(vec2(12.0, 9.0)) } else { field.frame(egui::Frame::NONE).margin(vec2(4.0, 6.0)) };
        let written = ui.add(field);
        chat.field = Some(written.id);
        written.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, format!("Message à {}", who(terminal))));
        if let Some(words) = &suggestion && chat.draft.is_empty() {
            written.ctx.accesskit_node_builder(written.id, |node| node.set_placeholder(words.as_str()));
        }
        if std::mem::take(&mut chat.focus_draft) {
            // What was just dictated: the keyboard goes after it.
            written.request_focus();
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), written.id) {
                let end = egui::text::CCursor::new(chat.draft.chars().count());
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                state.store(ui.ctx(), written.id);
            }
        }
        let mut send = false;
        if written.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
            // The Enter just typed went into the text: it is not part of the message.
            while chat.draft.ends_with('\n') {
                chat.draft.pop();
            }
            send = chat.ready();
            written.request_focus();
        }
        if written.has_focus() {
            // What is pasted or dropped now is for this session.
            self.focused = Some(terminal.id.clone());
        }
        (send, written)
    }

    /// Sends what is written to a session, and empties its line.
    pub(super) fn send_draft(&mut self, terminal: &Arc<Terminal>) {
        let chat = self.chats.entry(terminal.id.clone()).or_default();
        if chat.pictures.is_empty() {
            let text = std::mem::take(&mut chat.draft);
            self.atelier.send_text(terminal, text.trim());
        } else {
            let images: Vec<&[u8]> = chat.pictures.iter().map(|picture| picture.bytes()).collect();
            match self.atelier.send_with_images(terminal, &images, chat.draft.trim(), chat.sending.clone()) {
                Ok(()) => {
                    chat.pictures.clear();
                    chat.draft.clear();
                }
                // Nothing is lost: it can be sent again.
                Err(problem) => self.notice = problem.to_string(),
            }
        }
        terminal.acknowledge();
    }

    /// Keeps on disk what is being written, for the next opening: half a second apart, or now.
    pub(super) fn keep_drafts(&mut self, now: bool) {
        for chat in self.chats.values_mut() {
            let Some(lasting) = &chat.lasting else { continue };
            if chat.draft == chat.kept || (!now && chat.kept_at.is_some_and(|at| at.elapsed().as_millis() < 500)) {
                continue;
            }
            self.atelier.keep_draft(lasting, &chat.draft);
            chat.kept = chat.draft.clone();
            chat.kept_at = Some(Instant::now());
        }
    }

    /// What is being written to a session goes to another's line instead, unless something is there.
    pub(super) fn move_draft(&mut self, from: &str, to: &str) {
        if self.chats.get(to).is_some_and(|chat| !chat.draft.trim().is_empty() || !chat.pictures.is_empty()) {
            return;
        }
        let (text, pictures) = self.chats.get_mut(from).map(|chat| (std::mem::take(&mut chat.draft), std::mem::take(&mut chat.pictures))).unwrap_or_default();
        let chat = self.chats.entry(to.to_owned()).or_default();
        chat.draft = text;
        chat.pictures = pictures;
        chat.focus_draft = true;
    }

    /// A picture to send with what is written to a session shown as a chat.
    pub(super) fn picture_in_chat(&mut self, terminal: &Terminal, raw: &[u8]) {
        let chat = self.chats.entry(terminal.id.clone()).or_default();
        if chat.pictures.len() >= IMAGE_COUNT {
            self.notice = format!("{IMAGE_COUNT} images au plus par message.");
            return;
        }
        if let Err(problem) = crate::atelier::check_images(&[raw.to_vec()]) {
            self.notice = problem.to_string();
            return;
        }
        match Picture::new(raw.to_vec()) {
            Some(picture) => {
                chat.pictures.push(picture);
                chat.focus_draft = true;
            }
            None => self.notice = "Cette image est abîmée : elle ne peut pas être lue.".to_owned(),
        }
    }

    /// Whether the player writes to this session in a chat's line: its own, or the roulette's bar.
    pub(super) fn writes_in_chat(&self, terminal: &Terminal) -> bool {
        self.shows_chat(terminal) || self.bar_to.as_deref() == Some(&terminal.id)
    }

    /// What was dictated in a session shown as a chat goes into its line to write
    /// in, after what is there; the terminal's line if the player went back to it.
    pub(super) fn dictated_into_chat(&mut self, id: &str, said: &str) -> bool {
        let Some(terminal) = self.atelier.terminals().into_iter().find(|t| t.id == id) else { return false };
        if !self.chats.get_mut(id).is_some_and(|chat| std::mem::take(&mut chat.dictating)) {
            return false;
        }
        // Between frames, the roulette's bar is still the one last drawn.
        if self.writes_in_chat(&terminal) {
            let chat = self.chats.entry(id.to_owned()).or_default();
            if !chat.draft.trim().is_empty() && !chat.draft.ends_with(char::is_whitespace) {
                chat.draft.push(' ');
            }
            chat.draft.push_str(said);
            chat.focus_draft = true;
        } else if terminal.alive() {
            crate::view::paste(&terminal, said);
            self.focused = Some(id.to_owned());
        }
        true
    }
}


/// Who the player talks to in a session.
fn who(terminal: &Terminal) -> &'static str {
    if terminal.spec.kind == "antigravity" { "Antigravity" } else { "Claude" }
}

/// How long a button says it copied, in seconds.
const COPIED: f64 = 1.4;

/// A small button that copies: drawn only when `shown`, or just after, with a tick.
fn copy_button(ui: &egui::Ui, id: egui::Id, place: egui::Rect, shown: bool, label: &str, words: impl FnOnce() -> String) {
    let response = ui.interact(place, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let now = ui.input(|i| i.time);
    if response.clicked() {
        ui.ctx().copy_text(words());
        ui.data_mut(|d| d.insert_temp(id, now));
    }
    let left = ui.data(|d| d.get_temp::<f64>(id)).map_or(0.0, |at| COPIED - (now - at));
    let done = left > 0.0;
    if done {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    if !(shown || done || response.hovered()) {
        return;
    }
    if response.hovered() {
        ui.painter().rect_filled(place, 6.0, theme::IDLE());
    }
    let ink = if done { OK } else if response.hovered() { theme::TEXT() } else { theme::WEAK() };
    match theme::icon_font(13.0) {
        Some(font) => { ui.painter().text(place.center(), egui::Align2::CENTER_CENTER, if done { icon::CHECK } else { icon::COPY }, font, ink); }
        None => { ui.painter().text(place.center(), egui::Align2::CENTER_CENTER, if done { "ok" } else { "copier" }, FontId::proportional(10.0), ink); }
    }
    response.on_hover_text(if done { "Copié" } else { label });
}

/// The button to copy a message, beside its bubble while the pointer is over its line.
fn copy_beside(ui: &egui::Ui, at: usize, bubble: egui::Rect, left: bool, label: &str, words: impl FnOnce() -> String) {
    let x = if left { bubble.left() - 18.0 } else { bubble.right() + 18.0 };
    let place = egui::Rect::from_center_size(egui::pos2(x, bubble.top() + 18.0), vec2(26.0, 26.0));
    let line = bubble.union(place);
    copy_button(ui, ui.id().with(("copy", at)), place, ui.rect_contains_pointer(line), label, words);
}

/// What the player wrote, without the marks round a pasted text.
fn asked_words(text: &str) -> String {
    crate::chat::pieces(text).into_iter().map(|piece| match piece {
        crate::chat::Piece::Typed(words) | crate::chat::Piece::Pasted(words) => words,
    }).collect::<Vec<_>>().join("\n")
}

/// Claude's message, on the left. Where it was drawn.
fn bubble(ui: &mut egui::Ui, text: &str, width: f32, fill: Color32, ink: Color32, base: &Path) -> egui::Rect {
    let most = (width * BUBBLE_SHARE).max(160.0);
    egui::Frame::new().fill(fill).corner_radius(14.0).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_max_width(most);
        markdown(ui, text, ink, base);
    }).response.rect
}

/// The start of a long text, and whether anything was left out.
fn folded(text: &str) -> (String, bool) {
    let mut kept: String = text.lines().take(FOLD_LINES).collect::<Vec<_>>().join("\n");
    if kept.chars().count() > FOLD_CHARS {
        kept = kept.chars().take(FOLD_CHARS).collect();
    }
    let cut = kept.len() < text.trim_end().len();
    if cut {
        kept = format!("{}…", kept.trim_end());
    }
    (kept, cut)
}

/// The one line that stands for a pasted text.
fn pasted_words(pasted: &str) -> String {
    let lines = pasted.lines().count().max(1);
    format!("Texte collé · {lines} ligne{}", if lines > 1 { "s" } else { "" })
}

/// How wide a text is once wrapped in `most`: its longest line, no more.
fn fitted(ui: &egui::Ui, text: &str, font: FontId, most: f32) -> f32 {
    (ui.painter().layout(text.to_owned(), font, Color32::WHITE, most).size().x + 1.0).ceil().min(most)
}

/// What the player wrote, on the right, in a bubble as wide as its words: a pasted text as one line saying how long
/// it is, a long message cut short; all of it once unfolded. True when the player
/// asks to fold or unfold it, and where it was drawn.
fn asked_bubble(ui: &mut egui::Ui, text: &str, width: f32, open: bool) -> (bool, egui::Rect) {
    let most = (width * BUBBLE_SHARE).max(160.0);
    let mut toggled = false;
    let drawn = egui::Frame::new().fill(theme::ACCENT().gamma_multiply(0.28)).corner_radius(14.0).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
        // Laid from the right, the bubble would take all the room it may: its width is measured first.
        let pieces = crate::chat::pieces(text);
        let (body, small) = (egui::TextStyle::Body.resolve(ui.style()), egui::TextStyle::Small.resolve(ui.style()));
        let wide = pieces.iter().map(|piece| match piece {
            crate::chat::Piece::Typed(typed) => {
                let (shown, cut) = if open { (typed.clone(), false) } else { folded(typed) };
                fitted(ui, &shown, body.clone(), most).max(if cut || open { 60.0 } else { 0.0 })
            }
            crate::chat::Piece::Pasted(pasted) => {
                let head = fitted(ui, &pasted_words(pasted), small.clone(), most - 20.0);
                let all = if open { fitted(ui, pasted, FontId::monospace(small.size), most - 20.0) } else { 0.0 };
                head.max(all) + 20.0
            }
        }).fold(0.0, f32::max).min(most);
        ui.set_max_width(wide);
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            let mut folds = false;
            for piece in pieces {
                match piece {
                    crate::chat::Piece::Typed(typed) => {
                        let (shown, cut) = if open { (typed.clone(), false) } else { folded(&typed) };
                        folds |= cut;
                        let mut job = LayoutJob::default();
                        append_marked(&mut job, &shown, &TextFormat::simple(body.clone(), theme::TEXT()));
                        ui.add(egui::Label::new(job).wrap());
                    }
                    crate::chat::Piece::Pasted(pasted) => {
                        folds = true;
                        egui::Frame::new().fill(theme::PANEL().gamma_multiply(0.6)).corner_radius(8.0).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                            ui.label(RichText::new(pasted_words(&pasted)).small().color(theme::WEAK()));
                            if open {
                                ui.add(egui::Label::new(RichText::new(pasted.as_str()).monospace().small().color(theme::TEXT())).wrap());
                            }
                        });
                    }
                }
            }
            if folds || open {
                let label = if open { "Réduire" } else { "Voir tout" };
                let button = ui.add(egui::Button::new(RichText::new(label).small()).frame(false));
                button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
                toggled = button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            }
        });
    });
    (toggled, drawn.response.rect)
}

/// Claude writes in Markdown: titles, lists, tables, **bold**, `code`, links and code blocks.
/// The files it names are looked for from `base`.
pub(super) fn markdown(ui: &mut egui::Ui, text: &str, ink: Color32, base: &Path) {
    let mut code: Option<String> = None;
    let lines: Vec<&str> = text.lines().collect();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        at += 1;
        if line.trim_start().starts_with("```") {
            match code.take() {
                Some(block) => code_block(ui, &block),
                None => code = Some(String::new()),
            }
            continue;
        }
        if let Some(block) = code.as_mut() {
            if !block.is_empty() {
                block.push('\n');
            }
            block.push_str(line);
            continue;
        }
        if let Some((table, long)) = written::table(&lines[at - 1..]) {
            table.show(ui, ui.id().with(("table", at)), ink, base);
            at += long - 1;
            continue;
        }
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            ui.add_space(4.0);
            continue;
        }
        let heading = trimmed.chars().take_while(|c| *c == '#').count();
        if heading > 0 && trimmed[heading..].starts_with(' ') {
            ui.add_space(2.0);
            written::line(ui, "", trimmed[heading..].trim(), &theme::bold(if heading <= 2 { 15.0 } else { 14.0 }), ink, base);
            continue;
        }
        let indent = (line.len() - trimmed.len()) as f32 * 4.0;
        let (lead, rest) = if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            ("•  ".to_owned(), rest)
        } else if let Some(dot) = trimmed.find(". ").filter(|&d| d > 0 && d <= 3 && trimmed[..d].chars().all(|c| c.is_ascii_digit())) {
            (format!("{}.  ", &trimmed[..dot]), &trimmed[dot + 2..])
        } else {
            (String::new(), trimmed)
        };
        ui.horizontal_wrapped(|ui| {
            ui.add_space(indent);
            ui.spacing_mut().item_spacing.x = 0.0;
            written::line(ui, &lead, rest, &FontId::proportional(14.0), ink, base);
        });
    }
    if let Some(block) = code {
        code_block(ui, &block);
    }
}

fn code_block(ui: &mut egui::Ui, code: &str) {
    // Room on the right for its button.
    let margin = egui::Margin { left: 10, right: 34, top: 8, bottom: 8 };
    let drawn = egui::Frame::new().fill(theme::DEEP()).corner_radius(6.0).inner_margin(margin).show(ui, |ui| {
        ui.add(egui::Label::new(RichText::new(code).monospace().size(12.5).color(theme::TEXT())).wrap());
    }).response.rect;
    let place = egui::Rect::from_center_size(egui::pos2(drawn.right() - 17.0, drawn.top() + 17.0), vec2(24.0, 24.0));
    copy_button(ui, ui.next_auto_id().with("copy"), place, true, "Copier le code", || code.to_owned());
}

fn family_icon(family: Family) -> char {
    match family {
        Family::Read => '\u{E8A5}',   // a page
        Family::Search => icon::SEARCH,
        Family::Edit => '\u{E70F}',   // a pen
        Family::Run => icon::TERMINAL,
        Family::Web => '\u{E774}',    // the globe
        Family::Plan => icon::CHECK,
        Family::Agent => icon::ROBOT,
        Family::Atelier => icon::TASK,
        Family::Mockup => icon::SCREEN,
        Family::Other => '\u{E90F}',  // a tool
    }
}

/// A tool line, folded: its icon, what it did, and the lines it changed. True when clicked.
fn tool_line(ui: &mut egui::Ui, tools: &crate::chat::Tools, open: bool) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let edge = if tools.failed() { BAD.gamma_multiply(0.6) } else if response.hovered() { theme::HOVER() } else { theme::EDGE() };
    // In glass, only its words: a box under the pointer says that it opens.
    let bare = theme::is_glass();
    if bare {
        if response.hovered() {
            ui.painter().rect_filled(rect, 10.0, theme::IDLE());
        }
    } else {
        ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    }
    let mut x = rect.left() + if bare { 6.0 } else { 10.0 };
    let y = rect.center().y;
    if let Some(font) = theme::icon_font(13.0).filter(|_| !bare) {
        ui.painter().text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, family_icon(tools.family), font, theme::WEAK());
        x += 22.0;
    }
    let font = FontId::proportional(13.0);
    let right_room = 110.0;
    let (summary, _) = elide(ui, &tools.summary(), &font, rect.right() - x - right_room);
    let drawn = ui.painter().text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, &summary, font.clone(), theme::WEAK());
    x = drawn.right() + 10.0;
    if tools.family == Family::Edit {
        let added = ui.painter().text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, format!("+{}", tools.added()), font.clone(), OK);
        ui.painter().text(egui::pos2(added.right() + 6.0, y), egui::Align2::LEFT_CENTER, format!("−{}", tools.removed()), font.clone(), BAD);
    }
    let state = if tools.running() { "en cours" } else if tools.failed() { "échec" } else { "" };
    let arrow = if open { "▾" } else if bare && !response.hovered() { "" } else { "▸" };
    ui.painter().text(egui::pos2(rect.right() - 10.0, y), egui::Align2::RIGHT_CENTER, format!("{state}  {arrow}"), font,
                      if tools.failed() { BAD } else { theme::WEAK() });
    let label = format!("Outil : {}", tools.summary());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// What each tool was asked and what it answered.
fn tool_detail(ui: &mut egui::Ui, tools: &crate::chat::Tools) {
    egui::Frame::new().fill(theme::DEEP()).corner_radius(6.0).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        for call in &tools.calls {
            if !call.detail.is_empty() {
                ui.add(egui::Label::new(RichText::new(&call.detail).monospace().size(12.0).color(theme::TEXT())).wrap());
            }
            if !call.result.is_empty() {
                let colour = if call.failed { BAD } else { theme::WEAK() };
                ui.add(egui::Label::new(RichText::new(&call.result).monospace().size(11.5).color(colour)).wrap());
            }
            ui.add_space(4.0);
        }
    });
}

/// A menu of Claude Code's as buttons: pressing one types its number. True when one is pressed.
pub(super) fn choices(ui: &mut egui::Ui, terminal: &Terminal, menu: &Menu) -> bool {
    let mut chosen = false;
    egui::Frame::new().fill(WAIT.gamma_multiply(0.14)).stroke(Stroke::new(1.0, WAIT.gamma_multiply(0.7))).corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !menu.question.is_empty() {
                // The light theme needs a deeper yellow to be read.
                let ink = if theme::is_light() { Color32::from_rgb(140, 92, 10) } else { WAIT };
                ui.add(egui::Label::new(RichText::new(french_question(&menu.question)).color(ink)).wrap());
            }
            if !menu.about.is_empty() {
                ui.add(egui::Label::new(RichText::new(menu.about.join("\n")).monospace().size(12.0).color(theme::TEXT())).wrap());
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (at, option) in menu.options.iter().enumerate() {
                    let said = french_option(option);
                    let shown = if said.chars().count() > 60 { format!("{}…", said.chars().take(60).collect::<String>()) } else { said };
                    if push(ui, shown).on_hover_text(option).clicked() {
                        terminal.write((at + 1).to_string().into_bytes());
                        chosen = true;
                    }
                }
                if push(ui, "Annuler").on_hover_text("Échap").clicked() {
                    terminal.write(b"\x1b".to_vec());
                    chosen = true;
                }
            });
        });
    chosen
}

/// Claude Code asks in English: its usual questions, in French.
pub(super) fn french_question(question: &str) -> String {
    match question {
        "Do you want to proceed?" => "Claude peut continuer ?".to_owned(),
        _ if question.starts_with("Do you want to make this edit to ") => format!("Claude peut modifier {} ?", question.trim_start_matches("Do you want to make this edit to ").trim_end_matches('?')),
        _ if question.starts_with("Do you want to create ") => format!("Claude peut créer {} ?", question.trim_start_matches("Do you want to create ").trim_end_matches('?')),
        _ => question.to_owned(),
    }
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
    } else {
        option.to_owned()
    }
}
