//! The system clipboard. Test builds use a clipboard in memory (one per
//! test thread), so the tests never change the user's clipboard.

use eframe::egui;
use mdcore::editor::Clip;

/// Writes a clipboard event to stderr when the `MDPAD_TRACE` environment
/// variable is set (for checks on a Linux desktop).
pub fn trace(msg: impl FnOnce() -> String) {
    crate::trace::line("clipboard", msg);
}

/// The start of `text` for a trace line.
pub fn preview(text: Option<&str>) -> String {
    match text {
        Some(t) => format!(
            "{} bytes {:?}",
            t.len(),
            t.chars().take(60).collect::<String>()
        ),
        None => "none".into(),
    }
}

/// Turns the clipboard keys (Ctrl+X/C/V, Cmd on macOS, and the Cut, Copy
/// and Paste keys) into cut, copy and paste events, as egui-winit does
/// with `clipboard_shortcuts`. The paste text comes from [`text`], the
/// clipboard read of the Edit menu. A paste with an empty clipboard is
/// removed.
pub fn clipboard_keys(events: &mut Vec<egui::Event>) {
    use egui::{Event, Key};
    events.retain_mut(|ev| {
        let Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = *ev
        else {
            return true;
        };
        let cmd = modifiers.command_only();
        let new = if key == Key::Cut || (cmd && key == Key::X) {
            Event::Cut
        } else if key == Key::Copy || (cmd && key == Key::C) {
            Event::Copy
        } else if key == Key::Paste || (cmd && key == Key::V) {
            let t = text();
            trace(|| format!("paste key {key:?}: text {}", preview(t.as_deref())));
            match t {
                Some(t) => Event::Paste(t),
                None => return false,
            }
        } else {
            return true;
        };
        *ev = new;
        true
    });
}

/// Writes copies to the clipboard. The native clipboard object stays open:
/// on X11 the copied data goes away with the last clipboard object.
pub struct Writer {
    #[cfg(not(test))]
    native: Option<arboard::Clipboard>,
    /// The last copy that reached the clipboard, for [`Drop`].
    #[cfg(not(test))]
    last: Option<Clip>,
    /// Keep the last copy on the clipboard after exit (the setting
    /// `keep_clipboard`, Linux).
    pub keep: bool,
}

/// At exit, the last copy stays on the clipboard: on Linux a keeper
/// process serves it (see `mdcore::clipkeep`).
impl Drop for Writer {
    fn drop(&mut self) {
        #[cfg(not(test))]
        if let Some(clip) = self.last.take().filter(|_| self.keep) {
            let done = mdcore::clipkeep::hand_over(&clip.plain, clip.html.as_deref());
            trace(|| done);
        }
    }
}

impl Writer {
    /// A writer; `keep` is the setting `keep_clipboard`.
    pub fn new(keep: bool) -> Self {
        Writer {
            #[cfg(not(test))]
            native: None,
            #[cfg(not(test))]
            last: None,
            keep,
        }
    }

    /// Puts a copy on the clipboard: plain text for terminals and plain
    /// editors, plus HTML for rich-text apps. False when it failed.
    pub fn put(&mut self, clip: &Clip) -> bool {
        #[cfg(not(test))]
        {
            if self.native.is_none() {
                self.native = arboard::Clipboard::new().ok();
            }
            let ok = match (self.native.as_mut(), &clip.html) {
                (Some(c), Some(html)) => {
                    c.set_html(html.as_str(), Some(clip.plain.as_str())).is_ok()
                }
                (Some(c), None) => c.set_text(clip.plain.as_str()).is_ok(),
                (None, _) => false,
            };
            if ok {
                self.last = Some(clip.clone());
            }
            trace(|| {
                format!(
                    "copy ok={ok} plain {} html {}",
                    preview(Some(&clip.plain)),
                    preview(clip.html.as_deref())
                )
            });
            ok
        }
        #[cfg(test)]
        {
            fake::set(&clip.plain, clip.html.as_deref());
            true
        }
    }
}

/// The text on the clipboard, with Windows line ends made `\n`.
pub fn text() -> Option<String> {
    #[cfg(not(test))]
    let text = arboard::Clipboard::new()
        .ok()
        .and_then(|mut c| c.get_text().ok());
    #[cfg(test)]
    let text = fake::get().0;
    text.map(|t| t.replace("\r\n", "\n"))
        .filter(|t| !t.is_empty())
}

/// The HTML on the clipboard (a copy from a browser, Word, mail).
pub fn html() -> Option<String> {
    #[cfg(not(test))]
    let html = arboard::Clipboard::new()
        .ok()
        .and_then(|mut c| c.get().html().ok());
    #[cfg(test)]
    let html = fake::get().1;
    html.filter(|h| !h.trim().is_empty())
}

/// The clipboard of test builds.
#[cfg(test)]
pub mod fake {
    use std::cell::RefCell;

    thread_local! {
        static CLIP: RefCell<(Option<String>, Option<String>)> = const { RefCell::new((None, None)) };
    }

    /// Puts text and, optionally, HTML on the test clipboard.
    pub fn set(text: &str, html: Option<&str>) {
        CLIP.with(|c| *c.borrow_mut() = (Some(text.to_string()), html.map(str::to_string)));
    }

    /// The text and HTML on the test clipboard.
    pub fn get() -> (Option<String>, Option<String>) {
        CLIP.with(|c| c.borrow().clone())
    }
}
