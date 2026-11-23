//! System clipboard only — the editor keeps no clipboard ring. (It keeps
//! its last copy only to recognize it on paste and insert its Markdown.)
//! `arboard` talks to the OS; over SSH (or when arboard can't initialize)
//! we fall back to the OSC 52 escape sequence, which asks the *local*
//! terminal emulator to set the local clipboard.

use std::io::Write;

use mdcore::editor::Clip;

enum Backend {
    Arboard(Box<arboard::Clipboard>),
    Osc52,
}

/// System clipboard adapter with an OSC 52 fallback for remote sessions.
pub struct Clipboard {
    backend: Backend,
}

impl Clipboard {
    /// Selects the native backend locally and OSC 52 under SSH.
    pub fn new() -> Self {
        let force_osc52 =
            std::env::var_os("SSH_TTY").is_some() || std::env::var_os("SSH_CONNECTION").is_some();
        let backend = if force_osc52 {
            Backend::Osc52
        } else {
            match arboard::Clipboard::new() {
                Ok(c) => Backend::Arboard(Box::new(c)),
                Err(_) => Backend::Osc52,
            }
        };
        Clipboard { backend }
    }

    /// Reads text from the native clipboard, if supported by the backend.
    ///
    /// OSC 52 sessions return `None` because clipboard reads are not broadly
    /// supported or safely permissioned by terminal emulators.
    pub fn get(&mut self) -> Option<String> {
        match &mut self.backend {
            Backend::Arboard(c) => c.get_text().ok(),
            // OSC 52 reads need terminal support+permission almost nobody
            // grants; paste over SSH via the terminal's own paste instead
            Backend::Osc52 => None,
        }
    }

    /// Reads the clipboard's HTML (a copy from a browser, Word, mail), if
    /// the native clipboard has some. OSC 52 sessions have none.
    pub fn get_html(&mut self) -> Option<String> {
        match &mut self.backend {
            Backend::Arboard(c) => c.get().html().ok().filter(|h| !h.trim().is_empty()),
            Backend::Osc52 => None,
        }
    }

    /// Puts a copy on the clipboard: its plain text, plus its HTML where
    /// the native clipboard takes rich text (a terminal pastes the plain
    /// text, a word processor the HTML). OSC 52 carries plain text only.
    /// Returns a human-readable error on failure.
    pub fn set(&mut self, clip: &Clip) -> Result<(), String> {
        let text = clip.plain.as_str();
        match &mut self.backend {
            Backend::Arboard(c) => match &clip.html {
                Some(html) => c.set_html(html.as_str(), Some(text)),
                None => c.set_text(text),
            }
            .map_err(|e| e.to_string()),
            Backend::Osc52 => {
                let mut out = std::io::stdout();
                write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()))
                    .map_err(|e| e.to_string())?;
                out.flush().map_err(|e| e.to_string())
            }
        }
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
        out.push(B64[(n >> 18 & 63) as usize] as char);
        out.push(B64[(n >> 12 & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6 & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_encodes_rfc4648_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
