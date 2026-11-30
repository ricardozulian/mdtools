//! mdperfect terminal Markdown editor.
//!
//! The process owns terminal setup and restoration; [`app::App`] owns editor
//! state and rendering. Document positions are UTF-8 byte offsets throughout
//! the core, with grapheme-aware movement at user interaction boundaries.
#![warn(missing_docs)]

mod app;
mod clipboard;
mod config;
mod emergency;
mod term;
mod theme;
mod ui;
mod view;

// The Markdown model lives in the shared `mdcore` crate; `crate::md`
// keeps resolving inside this crate.
use mdcore::md;

use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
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
    if !cfg!(windows) {
        let _ = execute!(out, DisableBracketedPaste);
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
        // a terminal paste arrives as one event, not as typed keys (the
        // Windows console reports a paste as keys and has no such mode)
        if !cfg!(windows) {
            let _ = execute!(out, EnableBracketedPaste);
        }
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
    // the keeper process of the last copy (see mdcore::clipkeep)
    if mdcore::clipkeep::requested() {
        mdcore::clipkeep::serve();
        return Ok(());
    }
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    let mut app = match App::new(path) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("mdperfect: {e}");
            std::process::exit(1);
        }
    };

    emergency::install();
    let guard = TerminalGuard::init()?;

    // A panic unwinds to here (release builds use panic = "unwind" for
    // this): the panic hook has already restored the terminal and printed
    // the message; save the unsaved work before the process ends.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut app)));
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => {
            // the terminal went away (closed window, lost connection)
            app.emergency_snapshot();
            Err(e)
        }
        Err(_) => {
            let saved = app.emergency_snapshot();
            drop(guard);
            if saved {
                eprintln!(
                    "mdperfect: your unsaved changes were kept; start mdperfect again to recover them."
                );
            }
            std::process::exit(101);
        }
    }
}

/// With the `MDPERFECT_TEST_PANIC` environment variable set, F12 makes
/// mdperfect panic: the check scripts use it to test the crash snapshot.
fn test_panic(ev: &event::Event) {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if let event::Event::Key(k) = ev
        && k.code == event::KeyCode::F(12)
        && k.kind != event::KeyEventKind::Release
        && *ON.get_or_init(|| std::env::var_os("MDPERFECT_TEST_PANIC").is_some())
    {
        panic!("test panic (F12 with MDPERFECT_TEST_PANIC set)");
    }
}

/// The event loop. Returns on quit, or with an error when the terminal is
/// gone; a closing terminal also ends it through [`emergency::requested`].
fn run(app: &mut App) -> io::Result<()> {
    let (w, h) = terminal::size()?;
    let mut screen = Screen::new(w, h);
    let mut out = io::stdout();

    loop {
        app.draw(&mut screen);
        screen.flush(&mut out)?;

        // wait for input, but wake up for a due snapshot and to notice a
        // closing terminal
        loop {
            let wait = app.tick_recovery();
            if emergency::requested() {
                app.emergency_snapshot();
                emergency::done();
                return Ok(());
            }
            let timeout = wait.map_or(emergency::POLL, |w| w.min(emergency::POLL));
            if event::poll(timeout)? {
                break;
            }
        }

        // drain the queue (fast paste, key repeat)
        let mut pending = vec![event::read()?];
        while event::poll(Duration::ZERO)? {
            pending.push(event::read()?);
        }
        for ev in &pending {
            test_panic(ev);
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
