//! Diagnostic lines on stderr, for checks on a desktop that Claude or the
//! developer cannot see. Set the `MDPAD_TRACE` environment variable to get
//! them.

use std::sync::OnceLock;

/// True when `MDPAD_TRACE` is set.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MDPAD_TRACE").is_some())
}

/// Writes `[tag] msg` to stderr when tracing is on.
pub fn line(tag: &str, msg: impl FnOnce() -> String) {
    if on() {
        eprintln!("[{tag}] {}", msg());
    }
}
