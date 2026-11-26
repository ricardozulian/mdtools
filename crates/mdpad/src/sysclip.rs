//! The system clipboard. Test builds use a clipboard in memory (one per
//! test thread), so the tests never change the user's clipboard.

use mdcore::editor::Clip;

/// Writes copies to the clipboard. The native clipboard object stays open:
/// on X11 the copied data goes away with the last clipboard object.
#[derive(Default)]
pub struct Writer {
    #[cfg(not(test))]
    native: Option<arboard::Clipboard>,
}

impl Writer {
    /// Puts a copy on the clipboard: plain text for terminals and plain
    /// editors, plus HTML for rich-text apps. False when it failed.
    pub fn put(&mut self, clip: &Clip) -> bool {
        #[cfg(not(test))]
        {
            if self.native.is_none() {
                self.native = arboard::Clipboard::new().ok();
            }
            match (self.native.as_mut(), &clip.html) {
                (Some(c), Some(html)) => {
                    c.set_html(html.as_str(), Some(clip.plain.as_str())).is_ok()
                }
                (Some(c), None) => c.set_text(clip.plain.as_str()).is_ok(),
                (None, _) => false,
            }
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
