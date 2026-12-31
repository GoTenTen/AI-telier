//! One program in a pseudo-console, what it has drawn so far, and whether it
//! is working or waiting for the player.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, Options, Shell};
use serde_json::{Value, json};

use crate::system::{now, random_id};

const SCROLLBACK: usize = 5000;
// A session "waits for you" when it worked for a while and then went quiet:
// Claude Code animates while it works and stops when it asks or has finished.
pub const QUIET: f64 = 3.0; // seconds without output: no longer working
pub const WORKED: f64 = 4.0; // seconds of output since your last keystroke, to count as work

/// Working or waiting, worked out from when output and keys came.
#[derive(Default, Clone, Debug)]
pub struct Activity {
    pub last_output: f64,
    pub seen: f64,
    pub ended: f64,
    pub burst: Option<f64>, // when output started again after your last keystroke
    pub worked: f64,        // seconds spent working, all bursts together
}

impl Activity {
    pub fn output(&mut self, at: f64) {
        if self.burst.is_none() {
            self.burst = Some(at);
        }
        if at - self.last_output < QUIET {
            self.worked += at - self.last_output;
        }
        self.last_output = at;
    }

    pub fn input(&mut self, at: f64) {
        self.seen = at;
        self.burst = None;
    }

    /// (working, waiting for you)
    pub fn state(&self, alive: bool, at: f64) -> (bool, bool) {
        let working = alive && at - self.last_output < QUIET;
        let worked = self.burst.is_some_and(|burst| self.last_output - burst >= WORKED);
        let waiting = !working && self.seen < self.last_output && (worked || self.ended > self.seen);
        (working, waiting)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Size {
    pub columns: usize,
    pub lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Wakes the window only when the program has drawn something, so a quiet
/// Atelier spends nothing, and answers the program's own questions at once.
#[derive(Clone)]
pub struct Listener {
    wake: Wake,
    sender: Arc<OnceLock<EventLoopSender>>,
    alive: Arc<AtomicBool>,
    activity: Arc<Mutex<Activity>>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(text) => {
                if let Some(sender) = self.sender.get() {
                    let _ = sender.send(Msg::Input(Cow::Owned(text.into_bytes())));
                }
            }
            Event::ChildExit(_) | Event::Exit => {
                self.alive.store(false, Ordering::SeqCst);
                self.activity.lock().unwrap().ended = now();
                (self.wake)();
            }
            Event::Wakeup => {
                self.activity.lock().unwrap().output(now());
                (self.wake)();
            }
            Event::Title(_) | Event::ResetTitle => (self.wake)(),
            _ => {}
        }
    }
}

pub struct Spec {
    pub title: String,
    pub argv: Vec<String>,
    pub folder: PathBuf,
    pub env: HashMap<String, String>,
    pub kind: String, // claude, antigravity, shell, login
    pub task: Option<String>,
    pub model: String,
    pub effort: String,
}

/// How a session's last message ends, its turn over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LastWords {
    pub text: String,
    pub question: bool,
    /// It answered its chief, not the player.
    pub for_chief: bool,
}

pub struct Terminal {
    pub id: String,
    pub spec: Spec,
    pub term: Arc<FairMutex<Term<Listener>>>,
    pub started: f64,
    pub live_model: Mutex<String>,
    /// Its conversation so far: {"read", "written", "again"} in tokens, what it is "doing", and its "steps".
    pub spent: Mutex<Value>,
    pub last_words: Mutex<LastWords>,
    pub activity: Arc<Mutex<Activity>>,
    sender: EventLoopSender,
    alive: Arc<AtomicBool>,
    size: Mutex<(Size, (u16, u16))>,
}

/// The input line Claude Code and Antigravity draw at the bottom of their screen:
/// between two rules, starting with their prompt sign.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PromptBox {
    pub first: usize,
    pub last: usize,
    /// Nothing written in it. A dim suggestion is nothing.
    pub empty: bool,
}

/// A line drawn across. In a narrow window the session's name takes nearly all of
/// it, and only a few strokes are left at each end.
fn is_rule(row: &[(char, bool)]) -> bool {
    let text: Vec<char> = row.iter().map(|cell| cell.0).filter(|c| !c.is_whitespace()).collect();
    text.first() == Some(&'─') && text.last() == Some(&'─') && text.iter().filter(|c| **c == '─').count() >= 2
}

/// Looks from the bottom up. A menu has a rule too, but no prompt sign right under it
/// and no second rule: there, nothing is found, and the session's screen stays whole.
pub fn find_prompt_box(rows: &[Vec<(char, bool)>]) -> Option<PromptBox> {
    let last = rows.iter().rposition(|row| is_rule(row))?;
    // Under it, a status at most. Below that the screen may simply be blank.
    let used = rows.iter().rposition(|row| row.iter().any(|cell| cell.0 != ' '))?;
    if used - last > 6 {
        return None;
    }
    let first = rows[..last].iter().rposition(|row| is_rule(row))?;
    if last - first < 2 || last - first > 12 {
        return None;
    }
    let lines: Vec<Vec<(char, bool)>> = rows[first + 1..last].iter().map(|row| row.iter().copied().skip_while(|cell| cell.0.is_whitespace()).collect()).collect();
    let sign = lines[0].first()?.0;
    if sign != '❯' && sign != '>' {
        return None;
    }
    let written = lines.iter().enumerate().flat_map(|(at, row)| row.iter().skip(usize::from(at == 0)))
        .any(|cell| !cell.0.is_whitespace() && !cell.1); // Claude Code puts a no-break space after its sign
    Some(PromptBox { first, last, empty: !written })
}

/// What Claude Code shows in its empty line without predicting anything: how to start, and its own tips.
const NOT_PREDICTED: [&str; 4] = ["Try \"", "Press ", "Type /", "Message @"];

/// The next message Claude Code predicts, dim in its empty input line. Cut over
/// several rows in a narrow window, it is put back in one.
pub fn find_suggestion(rows: &[Vec<(char, bool)>]) -> Option<String> {
    let found = find_prompt_box(rows).filter(|found| found.empty)?;
    let text: String = rows[found.first + 1..found.last].iter().flat_map(|row| row.iter().map(|cell| cell.0).chain([' '])).collect();
    let text = text.trim().trim_start_matches(['❯', '>']).split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty() && !NOT_PREDICTED.iter().any(|tip| text.starts_with(tip))).then_some(text)
}

/// A session stopped on a question only the player answers, with its own words for it.
pub fn asks_the_player(screen: &str) -> bool {
    ["Requesting permission for", "Run this command?", "Do you trust", "Do you want to"].iter().any(|words| screen.contains(words))
}

impl Terminal {
    pub fn start(spec: Spec, wake: Wake) -> std::io::Result<Arc<Self>> {
        let size = Size { columns: 100, lines: 30 };
        let cell = (8, 16);
        let (program, args) = spec.argv.split_first().ok_or_else(|| std::io::Error::other("nothing to run"))?;
        let options = Options {
            shell: Some(Shell::new(program.clone(), args.to_vec())),
            working_directory: Some(spec.folder.clone()),
            drain_on_exit: false,
            env: spec.env.clone(),
            escape_args: true,
        };
        let sender_slot = Arc::new(OnceLock::new());
        let alive = Arc::new(AtomicBool::new(true));
        let activity = Arc::new(Mutex::new(Activity::default()));
        let listener = Listener { wake, sender: sender_slot.clone(), alive: alive.clone(), activity: activity.clone() };
        let config = Config { scrolling_history: SCROLLBACK, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let pty = tty::new(&options, window_size(size, cell), 0)?;
        let event_loop = EventLoop::new(term.clone(), listener, pty, false, false)?;
        let sender = event_loop.channel();
        let _ = sender_slot.set(sender.clone());
        event_loop.spawn();
        Ok(Arc::new(Self {
            id: random_id(),
            spec,
            term,
            started: now(),
            live_model: Mutex::new(String::new()),
            spent: Mutex::new(Value::Null),
            last_words: Default::default(),
            activity,
            sender,
            alive,
            size: Mutex::new((size, cell)),
        }))
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn write(&self, bytes: Vec<u8>) {
        self.activity.lock().unwrap().input(now());
        if self.alive() {
            let _ = self.sender.send(Msg::Input(Cow::Owned(bytes)));
        }
    }

    pub fn acknowledge(&self) {
        self.activity.lock().unwrap().seen = now();
    }

    pub fn resize(&self, size: Size, cell: (u16, u16)) {
        let mut current = self.size.lock().unwrap();
        if *current == (size, cell) {
            return;
        }
        *current = (size, cell);
        self.term.lock().resize(size);
        let _ = self.sender.send(Msg::Resize(window_size(size, cell)));
    }

    /// Where the program's own input line is on its screen, when it shows one.
    pub fn prompt_box(&self) -> Option<PromptBox> {
        find_prompt_box(&self.rows()?)
    }

    /// The next message its program predicts, while nothing is written in its line.
    pub fn suggestion(&self) -> Option<String> {
        if self.spec.kind != "claude" || !self.alive() {
            return None;
        }
        find_suggestion(&self.rows()?)
    }

    /// Its screen, each letter with whether it is dim. Nothing while scrolled back.
    fn rows(&self) -> Option<Vec<Vec<(char, bool)>>> {
        use alacritty_terminal::term::cell::Flags;
        let term = self.term.lock();
        if term.grid().display_offset() != 0 {
            return None;
        }
        let mut rows: Vec<Vec<(char, bool)>> = Vec::new();
        let mut line = None;
        let mut cursor = false;
        for item in term.renderable_content().display_iter {
            if line != Some(item.point.line) {
                cursor = false;
                rows.push(Vec::new());
                line = Some(item.point.line);
            }
            let row = rows.last_mut().expect("just pushed");
            let dim = item.cell.flags.contains(Flags::DIM);
            // The cursor drawn on a suggestion's first letter hides that it is dim too.
            if dim && cursor && let Some(before) = row.last_mut() {
                before.1 = true;
            }
            cursor = item.cell.flags.contains(Flags::INVERSE);
            row.push((item.cell.c, dim));
        }
        Some(rows)
    }

    /// The row of a shell's prompt: where its cursor is, while nothing full-screen
    /// runs in it and the player has not scrolled back.
    pub fn cursor_row(&self) -> Option<usize> {
        let term = self.term.lock();
        if term.grid().display_offset() != 0 || term.mode().contains(alacritty_terminal::term::TermMode::ALT_SCREEN) {
            return None;
        }
        usize::try_from(term.grid().cursor.point.line.0).ok()
    }

    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    pub fn close(&self) {
        self.alive.store(false, Ordering::SeqCst);
        let _ = self.sender.send(Msg::Shutdown);
    }

    pub fn worked(&self) -> f64 {
        self.activity.lock().unwrap().worked
    }

    /// The text on the screen, for the tests and the conductors.
    pub fn screen_text(&self) -> String {
        let term = self.term.lock();
        let mut text = String::new();
        let mut line = None;
        for item in term.renderable_content().display_iter {
            if line != Some(item.point.line) {
                if line.is_some() {
                    text.push('\n');
                }
                line = Some(item.point.line);
            }
            text.push(item.cell.c);
        }
        text
    }

    pub fn view(&self) -> Value {
        let screen = self.screen_text();
        let asking = self.alive() && (asks_the_player(&screen) || crate::chat::menu(&screen).is_some_and(|menu| menu.by_cursor));
        let (working, waiting) = self.activity.lock().unwrap().state(self.alive(), now());
        json!({"id": self.id, "title": self.spec.title, "alive": self.alive(), "kind": self.spec.kind,
               "model": self.spec.model, "effort": self.spec.effort, "task": self.spec.task,
               "working": working, "waiting": waiting, "asking": asking, "worked": self.worked().round() as i64,
               "live_model": self.live_model.lock().unwrap().clone(),
               "spent": self.spent.lock().unwrap().clone()})
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

fn window_size(size: Size, cell: (u16, u16)) -> WindowSize {
    WindowSize { num_lines: size.lines as u16, num_cols: size.columns as u16, cell_width: cell.0, cell_height: cell.1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet_since(activity: &Activity) -> f64 {
        activity.last_output + QUIET + 1.0
    }

    #[test]
    fn quiet_from_the_start() {
        let activity = Activity::default();
        assert_eq!(activity.state(true, 100.0), (false, false));
    }

    #[test]
    fn working_then_quiet_is_waiting_until_seen() {
        let mut activity = Activity::default();
        activity.input(10.0);
        for at in [11.0, 12.0, 13.0, 14.0, 15.0, 16.0] {
            activity.output(at);
        }
        assert_eq!(activity.state(true, 16.5), (true, false));
        let later = quiet_since(&activity);
        assert_eq!(activity.state(true, later), (false, true), "it worked and stopped: it waits for you");
        activity.seen = later;
        assert_eq!(activity.state(true, later + 1.0), (false, false), "looked at");
    }

    #[test]
    fn your_own_typing_is_not_work() {
        let mut activity = Activity::default();
        activity.input(10.0);
        activity.output(10.1); // the echo
        activity.input(10.5);
        activity.output(10.6);
        assert_eq!(activity.state(true, quiet_since(&activity)), (false, false));
    }

    #[test]
    fn a_session_that_ends_waits_for_you() {
        let mut activity = Activity::default();
        activity.output(10.0);
        activity.ended = 10.5;
        assert_eq!(activity.state(false, 20.0), (false, true));
    }

    #[test]
    fn work_time_counts_output_but_not_long_silences() {
        let mut activity = Activity::default();
        activity.output(100.0);
        activity.output(102.0);
        activity.output(103.0);
        activity.output(200.0); // a long silence
        activity.output(201.0);
        assert_eq!(activity.worked, 4.0);
    }

    fn start(argv: Vec<String>) -> Arc<Terminal> {
        let spec = Spec { title: "t".into(), argv, folder: std::env::temp_dir(), env: HashMap::new(), kind: "shell".into(),
                          task: None, model: String::new(), effort: String::new() };
        Terminal::start(spec, Arc::new(|| {})).unwrap()
    }

    fn wait_until(what: &str, check: impl Fn() -> bool) {
        for _ in 0..200 {
            if check() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("never happened: {what}");
    }

    #[test]
    fn a_real_console_runs_a_program_and_takes_keys() {
        let terminal = start(vec!["cmd.exe".to_owned(), "/k".to_owned(), "echo hello-from-console".to_owned()]);
        wait_until("the program's output", || terminal.screen_text().contains("hello-from-console"));
        assert!(terminal.alive());
        terminal.write(b"echo typed-%OS%\r".to_vec());
        wait_until("the typed command's output", || terminal.screen_text().contains("typed-Windows_NT"));
        terminal.resize(Size { columns: 60, lines: 10 }, (8, 16));
        terminal.write(b"exit\r".to_vec());
        wait_until("the program's end", || !terminal.alive());
    }

    #[test]
    fn a_program_that_does_not_exist_is_an_error() {
        let spec = Spec { title: "t".into(), argv: vec!["no-such-program-at-all.exe".into()], folder: std::env::temp_dir(),
                          env: HashMap::new(), kind: "shell".into(), task: None, model: String::new(), effort: String::new() };
        assert!(Terminal::start(spec, Arc::new(|| {})).is_err());
    }
}

#[cfg(test)]
mod prompt_box_tests {
    use super::*;

    fn rows(lines: &[&str]) -> Vec<Vec<(char, bool)>> {
        // ~ makes the letter that follows dim.
        lines.iter().map(|line| {
            let mut dim = false;
            let mut row = Vec::new();
            for c in line.chars() {
                if c == '~' {
                    dim = true;
                    continue;
                }
                row.push((c, dim));
                dim = false;
            }
            row.resize(row.len().max(90), (' ', false));
            row
        }).collect()
    }

    const RULE: &str = "────────────────────────────────────────";

    #[test]
    fn claude_codes_box_is_found_with_its_suggestion_as_nothing() {
        let screen = rows(&["talk", "", "◐ medium", RULE, "❯\u{a0}~T~r~y ~i~t", RULE, "⏵⏵ auto mode on"]);
        assert_eq!(find_prompt_box(&screen), Some(PromptBox { first: 3, last: 5, empty: true }));
    }

    #[test]
    fn what_claude_code_predicts_is_read_and_its_tips_are_not() {
        let said = |lines: &[&str]| find_suggestion(&rows(lines));
        assert_eq!(said(&[RULE, "❯\u{a0}~l~a~n~c~e ~l~e~s ~t~e~s~t~s", RULE]).as_deref(), Some("lance les tests"));
        assert_eq!(said(&[RULE, "❯\u{a0}~l~a~n~c~e", "  ~l~e~s ~t~e~s~t~s", RULE]).as_deref(), Some("lance les tests"), "over two rows");
        assert_eq!(said(&[RULE, "❯\u{a0}", RULE]), None);
        assert_eq!(said(&[RULE, "❯\u{a0}lance", RULE]), None, "written by the player");
        assert_eq!(said(&[RULE, "❯\u{a0}~T~r~y ~\"~f~i~x ~i~t~\"", RULE]), None, "how to start");
        assert_eq!(said(&[RULE, "❯\u{a0}~P~r~e~s~s ~u~p", RULE]), None, "a tip");
    }

    #[test]
    fn a_session_with_a_long_name_keeps_its_box() {
        let named = "──────────────── Gros chantier de nuit sur LaMenace : refonte complète du jeu… ─";
        let screen = rows(&["talk", named, "❯\u{a0}", RULE, "  ⏵⏵ auto mode on"]);
        assert_eq!(find_prompt_box(&screen), Some(PromptBox { first: 1, last: 3, empty: true }));
    }

    #[test]
    fn a_narrow_window_leaves_few_strokes_around_the_name() {
        let named = "──── Gros chantier de nuit sur LaMenace : refonte complète du jeu… ─";
        let screen = rows(&["ended", "", named, "❯", "──────────────────────────────", "  ⏵⏵ auto mode on · status"]);
        assert_eq!(find_prompt_box(&screen), Some(PromptBox { first: 2, last: 4, empty: true }));
    }

    #[test]
    fn antigravitys_box_is_found() {
        let screen = rows(&["talk", RULE, ">", RULE, "? for shortcuts", "", "", ""]);
        assert_eq!(find_prompt_box(&screen), Some(PromptBox { first: 1, last: 3, empty: true }));
    }

    #[test]
    fn what_is_written_there_counts() {
        let screen = rows(&[RULE, "❯ [Image #1] look", RULE]);
        assert_eq!(find_prompt_box(&screen).unwrap().empty, false);
        let screen = rows(&[RULE, "> hello", "  more", RULE]);
        assert_eq!(find_prompt_box(&screen), Some(PromptBox { first: 0, last: 3, empty: false }));
    }

    #[test]
    fn a_menu_is_not_a_box() {
        for screen in [
            rows(&["talk", RULE, "Do you want to proceed?", "❯ 1. Yes", "  2. No", "Esc to cancel"]),
            rows(&[RULE, "Run this command?", "❯ 1. Yes", RULE, "  2. No"]),
            rows(&["no rule at all", "❯ 1. Yes"]),
            rows(&[RULE, RULE, "❯ x"]),
        ] {
            assert_eq!(find_prompt_box(&screen), None, "{screen:?}");
        }
    }

    #[test]
    fn a_rule_far_above_the_bottom_is_only_talk() {
        let mut lines = vec![RULE, "❯ quoted", RULE];
        lines.extend(std::iter::repeat_n("talk", 20));
        assert_eq!(find_prompt_box(&rows(&lines)), None);
    }

    #[test]
    fn a_narrow_rule_with_a_title_still_counts_and_words_do_not() {
        assert!(is_rule(&rows(&["────────────────── title ──────────────────"])[0]));
        assert!(!is_rule(&rows(&["-- not a rule at all, only some words ---"])[0]));
        assert!(!is_rule(&rows(&["─"])[0]), "a single stroke");
        assert!(!is_rule(&rows(&["──────── a heading the text ends on"])[0]), "a line of talk");
    }
}

