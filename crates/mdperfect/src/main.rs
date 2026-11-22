//! mdperfect terminal Markdown editor.
//!
//! The process owns terminal setup and restoration; [`app::App`] owns editor
//! state and rendering. Document positions are UTF-8 byte offsets throughout
//! the core, with grapheme-aware movement at user interaction boundaries.
#![warn(missing_docs)]

mod app;
mod clipboard;
mod config;
mod term;
mod theme;
mod ui;
mod view;

// The editing core lives in the shared `mdcore` crate; re-export its modules
// so `crate::buffer`, `crate::md`, ... keep resolving inside this crate.
use mdcore::{buffer, find, history, md};

use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::{cursor, execute, terminal};

use app::App;
use term::input::{self, Action};
use term::screen::Screen;

fn restore_terminal(kbd_enhanced: bool) {
    let mut out = io::stdout();
    if kbd_enhanced {
        let _ = execute!(out, PopKeyboardEnhancementFlags);
    }
    let _ = execute!(
        out,
        DisableMouseCapture,
        terminal::LeaveAlternateScreen,
        cursor::Show
    );
    let _ = terminal::disable_raw_mode();
    let _ = out.flush();
}

/// RAII terminal setup; the panic hook guarantees restoration even on crash.
struct TerminalGuard {
    kbd_enhanced: bool,
}

impl TerminalGuard {
    fn init() -> io::Result<Self> {
        let mut out = io::stdout();
        terminal::enable_raw_mode()?;
        execute!(out, terminal::EnterAlternateScreen, EnableMouseCapture)?;
        let kbd_enhanced = !cfg!(windows)
            && terminal::supports_keyboard_enhancement().unwrap_or(false)
            && execute!(
                out,
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            )
            .is_ok();
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_terminal(kbd_enhanced);
            default_hook(info);
        }));
        Ok(TerminalGuard { kbd_enhanced })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal(self.kbd_enhanced);
    }
}

fn main() -> io::Result<()> {
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    let mut app = match App::new(path) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("mdperfect: {e}");
            std::process::exit(1);
        }
    };

    let _guard = TerminalGuard::init()?;
    let (w, h) = terminal::size()?;
    let mut screen = Screen::new(w, h);
    let mut out = io::stdout();

    loop {
        app.draw(&mut screen);
        screen.flush(&mut out)?;

        // block for the first event, then drain the queue (fast paste, key repeat)
        let mut pending = vec![event::read()?];
        while event::poll(Duration::ZERO)? {
            pending.push(event::read()?);
        }
        for ev in &pending {
            match input::translate(ev) {
                Action::Resize(nw, nh) => screen.resize(nw, nh),
                action => app.handle(action),
            }
            if app.want_quit {
                return Ok(());
            }
        }
    }
}
