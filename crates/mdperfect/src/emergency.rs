//! Emergency save when the terminal goes away.
//!
//! Closing the terminal window is the most common way to lose work in a
//! terminal editor: Unix sends `SIGHUP` (or `SIGTERM` at logout), Windows
//! sends `CTRL_CLOSE_EVENT` to the console process. The handlers here only
//! raise a flag; the main loop sees it within [`POLL`], writes a recovery
//! snapshot and exits. On Windows the process ends as soon as the handler
//! returns, so that handler waits (at most [`WINDOWS_WAIT`]) for the main
//! loop to report the snapshot done.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Longest time the main loop sleeps before it checks the flag again.
pub const POLL: Duration = Duration::from_millis(250);

/// How long the Windows handler holds the process open for the save.
#[cfg_attr(not(windows), allow(dead_code))]
const WINDOWS_WAIT: Duration = Duration::from_secs(4);

static REQUESTED: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);

/// True once the terminal is closing (or the process is told to stop).
pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}

/// The main loop finished its emergency save; the process may end.
pub fn done() {
    DONE.store(true, Ordering::SeqCst);
}

/// Installs the handlers. Failure only means no emergency save.
pub fn install() {
    imp::install();
}

#[cfg(unix)]
mod imp {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::REQUESTED;

    pub fn install() {
        // signal-hook sets an Arc'd flag from the handler (async-signal-safe);
        // a watcher thread forwards it to the static the main loop reads
        let flag = Arc::new(AtomicBool::new(false));
        for sig in [signal_hook::consts::SIGHUP, signal_hook::consts::SIGTERM] {
            let _ = signal_hook::flag::register(sig, Arc::clone(&flag));
        }
        std::thread::spawn(move || {
            loop {
                if flag.load(Ordering::SeqCst) {
                    REQUESTED.store(true, Ordering::SeqCst);
                    return;
                }
                std::thread::sleep(super::POLL / 2);
            }
        });
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT,
        SetConsoleCtrlHandler,
    };
    use windows_sys::core::BOOL;

    use super::{DONE, REQUESTED, WINDOWS_WAIT};

    unsafe extern "system" fn handler(kind: u32) -> BOOL {
        match kind {
            CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT => {
                REQUESTED.store(true, Ordering::SeqCst);
                let start = Instant::now();
                while !DONE.load(Ordering::SeqCst) && start.elapsed() < WINDOWS_WAIT {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                1 // handled; Windows now ends the process
            }
            // in raw mode Ctrl+C arrives as a key; never let it kill us
            CTRL_C_EVENT | CTRL_BREAK_EVENT => 1,
            _ => 0,
        }
    }

    pub fn install() {
        // SAFETY: registers a plain function with the console; the handler
        // touches only atomics and sleeps.
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 1);
        }
    }
}
