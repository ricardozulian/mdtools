//! Keeps the last copy on the clipboard after the program ends (Linux).
//!
//! On Wayland and X11 the program that copied serves the clipboard data
//! itself, so a copy goes away when that program ends. At exit, a front
//! end calls [`hand_over`]: it starts the same executable again with
//! [`ARG`], in a new session, and sends it the copy on stdin. That process
//! calls [`serve`], which puts the copy on the clipboard and serves it
//! until another program copies something (as `wl-copy` does).
//!
//! On Windows and macOS the system keeps the copy, so [`hand_over`] does
//! nothing.

/// The command-line argument that makes a front end run [`serve`].
pub const ARG: &str = "--keep-clipboard";

/// True when the process was started to keep a copy (see [`serve`]).
pub fn requested() -> bool {
    std::env::args_os().nth(1).is_some_and(|a| a == ARG)
}

/// Starts the keeper process for a copy that this program put on the
/// clipboard, when the clipboard still holds that copy. Returns what it
/// did, for a trace line.
pub fn hand_over(plain: &str, html: Option<&str>) -> String {
    imp::hand_over(plain, html)
}

/// The keeper process: reads the copy from stdin, puts it on the
/// clipboard and returns when another program replaces it.
pub fn serve() {
    imp::serve();
}

/// The message on stdin: the byte lengths of the text and the HTML on
/// one line, then the text, then the HTML.
#[cfg(any(test, target_os = "linux"))]
fn encode(plain: &str, html: Option<&str>) -> Vec<u8> {
    let html = html.unwrap_or("");
    let mut out = format!("{} {}\n", plain.len(), html.len()).into_bytes();
    out.extend_from_slice(plain.as_bytes());
    out.extend_from_slice(html.as_bytes());
    out
}

#[cfg(any(test, target_os = "linux"))]
fn decode(data: &[u8]) -> Option<(String, Option<String>)> {
    let nl = data.iter().position(|&b| b == b'\n')?;
    let head = std::str::from_utf8(&data[..nl]).ok()?;
    let (a, b) = head.split_once(' ')?;
    let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
    let rest = &data[nl + 1..];
    if rest.len() != a + b {
        return None;
    }
    let plain = String::from_utf8(rest[..a].to_vec()).ok()?;
    let html = String::from_utf8(rest[a..].to_vec()).ok()?;
    Some((plain, (!html.is_empty()).then_some(html)))
}

#[cfg(target_os = "linux")]
mod imp {
    use std::io::{Read, Write};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    use arboard::SetExtLinux;

    pub fn hand_over(plain: &str, html: Option<&str>) -> String {
        if plain.is_empty() {
            return "keep: nothing to keep".into();
        }
        // another program copied after us: its copy stays, we keep nothing
        let now = arboard::Clipboard::new()
            .ok()
            .and_then(|mut c| c.get_text().ok());
        if now.as_deref() != Some(plain) {
            return "keep: the clipboard has another copy now".into();
        }
        // in an AppImage, the program runs from a mount that ends with the
        // program: the keeper starts the AppImage file again (its own mount)
        let appimage = std::env::var_os("APPIMAGE")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file());
        let exe = match appimage.map_or_else(std::env::current_exe, Ok) {
            Ok(p) => p,
            Err(e) => return format!("keep: no executable path ({e})"),
        };
        let mut cmd = Command::new(exe);
        cmd.arg(super::ARG)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // a new session: no terminal, so a closing window does not stop it
        // SAFETY: setsid is async-signal-safe and touches no Rust state.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return format!("keep: could not start the keeper ({e})"),
        };
        let sent = child
            .stdin
            .take()
            .map(|mut s| s.write_all(&super::encode(plain, html)));
        match sent {
            Some(Ok(())) => format!("keep: keeper {} holds the copy", child.id()),
            Some(Err(e)) => format!("keep: could not send the copy ({e})"),
            None => "keep: no pipe to the keeper".into(),
        }
    }

    pub fn serve() {
        let mut data = Vec::new();
        if std::io::stdin().read_to_end(&mut data).is_err() {
            return;
        }
        let Some((plain, html)) = super::decode(&data) else {
            return;
        };
        let Ok(mut clip) = arboard::Clipboard::new() else {
            return;
        };
        // wait(): set() returns only when another program copies
        let _ = match &html {
            Some(h) => clip.set().wait().html(h.as_str(), Some(plain.as_str())),
            None => clip.set().wait().text(plain.as_str()),
        };
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    pub fn hand_over(_plain: &str, _html: Option<&str>) -> String {
        "keep: the system keeps the copy".into()
    }

    pub fn serve() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_carries_text_and_html() {
        let m = encode("a\nb é", Some("<p>a</p>"));
        assert_eq!(
            decode(&m),
            Some(("a\nb é".to_string(), Some("<p>a</p>".to_string())))
        );
        assert_eq!(decode(&encode("x", None)), Some(("x".to_string(), None)));
        assert_eq!(decode(b"5 0\nabc"), None);
        assert_eq!(decode(b"junk"), None);
    }
}
