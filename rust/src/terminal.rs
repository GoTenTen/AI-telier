//! One program in a pseudo-console, and what it has drawn so far: the part of
//! the Atelier that the web version got from pywinpty and xterm.js.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, Options, Shell};
use eframe::egui;

const SCROLLBACK: usize = 2000;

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

/// Wakes the window only when the program has drawn something, so a quiet
/// Atelier spends nothing, and answers the program's own questions at once.
#[derive(Clone)]
pub struct Listener {
    wake: egui::Context,
    sender: Arc<OnceLock<EventLoopSender>>,
    ended: Arc<AtomicBool>,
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
                self.ended.store(true, Ordering::Relaxed);
                self.wake.request_repaint();
            }
            Event::Wakeup | Event::Title(_) | Event::ResetTitle => self.wake.request_repaint(),
            _ => {}
        }
    }
}

pub struct Terminal {
    pub title: String,
    pub term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    ended: Arc<AtomicBool>,
    size: Size,
    cell: (u16, u16),
}

impl Terminal {
    pub fn start(
        title: &str,
        program: &str,
        args: &[&str],
        folder: Option<PathBuf>,
        env: HashMap<String, String>,
        size: Size,
        cell: (u16, u16),
        wake: egui::Context,
    ) -> std::io::Result<Self> {
        let options = Options {
            shell: Some(Shell::new(program.to_owned(), args.iter().map(|a| a.to_string()).collect())),
            working_directory: folder,
            drain_on_exit: false,
            env,
            escape_args: true,
        };
        let sender_slot = Arc::new(OnceLock::new());
        let ended = Arc::new(AtomicBool::new(false));
        let listener = Listener { wake, sender: sender_slot.clone(), ended: ended.clone() };
        let config = Config { scrolling_history: SCROLLBACK, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let pty = tty::new(&options, window_size(size, cell), 0)?;
        let event_loop = EventLoop::new(term.clone(), listener, pty, false, false)?;
        let sender = event_loop.channel();
        let _ = sender_slot.set(sender.clone());
        event_loop.spawn();
        Ok(Self { title: title.to_owned(), term, sender, ended, size, cell })
    }

    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }

    pub fn write(&self, bytes: Vec<u8>) {
        let _ = self.sender.send(Msg::Input(Cow::Owned(bytes)));
    }

    pub fn resize(&mut self, size: Size, cell: (u16, u16)) {
        if size == self.size && cell == self.cell {
            return;
        }
        self.size = size;
        self.cell = cell;
        self.term.lock().resize(size);
        let _ = self.sender.send(Msg::Resize(window_size(size, cell)));
    }

    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

fn window_size(size: Size, cell: (u16, u16)) -> WindowSize {
    WindowSize {
        num_lines: size.lines as u16,
        num_cols: size.columns as u16,
        cell_width: cell.0,
        cell_height: cell.1,
    }
}
