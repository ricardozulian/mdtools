//! Portable mode. With a file `portable.txt` next to the program, the
//! programs keep their settings, config and recovery snapshots in a
//! `data` folder next to the program, not in the user's folders. Each
//! program has its own subfolder: `data/mdpad`, `data/mdperfect`.
//!
//! When that folder cannot be written (a read-only medium, or a program
//! folder that needs admin rights), the programs use the normal folders
//! and tell the user.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The marker file next to the program that turns portable mode on.
pub const MARKER: &str = "portable.txt";

/// The portable mode of the running program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Portable {
    /// No marker file: the normal user folders.
    Off,
    /// The data folder next to the program (it exists and is writable).
    On(PathBuf),
    /// The marker file is there, but this data folder cannot be written:
    /// the normal user folders are used.
    ReadOnly(PathBuf),
}

impl Portable {
    /// The folder of `program` in portable mode, or `None` (normal
    /// folders: Off or ReadOnly).
    pub fn dir(&self, program: &str) -> Option<PathBuf> {
        match self {
            Portable::On(data) => Some(data.join(program)),
            _ => None,
        }
    }

    /// The message for the user at start, for ReadOnly only.
    pub fn message(&self) -> Option<String> {
        match self {
            Portable::ReadOnly(data) => Some(format!(
                "Portable mode: cannot write {}; the settings go to the normal folder",
                data.display()
            )),
            _ => None,
        }
    }
}

/// The portable mode of the running program (found once).
pub fn mode() -> &'static Portable {
    static MODE: OnceLock<Portable> = OnceLock::new();
    MODE.get_or_init(|| {
        match std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
        {
            Some(dir) => mode_in(&dir),
            None => Portable::Off,
        }
    })
}

/// The portable mode for a program in the folder `dir`. Makes the data
/// folder when the marker is there.
pub fn mode_in(dir: &Path) -> Portable {
    if !dir.join(MARKER).is_file() {
        return Portable::Off;
    }
    let data = dir.join("data");
    if writable(&data) {
        Portable::On(data)
    } else {
        Portable::ReadOnly(data)
    }
}

/// Makes `dir` if necessary and checks that a file can be written in it.
fn writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".write-test");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mdcore-portable-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn no_marker_means_the_normal_folders() {
        let d = temp("off");
        assert_eq!(mode_in(&d), Portable::Off);
        assert!(
            !d.join("data").exists(),
            "no data folder without the marker"
        );
        assert_eq!(Portable::Off.dir("mdpad"), None);
        assert_eq!(Portable::Off.message(), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_marker_puts_the_data_next_to_the_program() {
        let d = temp("on");
        std::fs::write(d.join(MARKER), "portable").unwrap();
        let m = mode_in(&d);
        assert_eq!(m, Portable::On(d.join("data")));
        assert!(d.join("data").is_dir());
        assert!(!d.join("data").join(".write-test").exists());
        assert_eq!(m.dir("mdperfect"), Some(d.join("data").join("mdperfect")));
        assert_eq!(m.message(), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_unwritable_data_folder_falls_back_with_a_message() {
        let d = temp("ro");
        std::fs::write(d.join(MARKER), "portable").unwrap();
        // a file where the folder must be: the folder cannot be made
        std::fs::write(d.join("data"), "not a folder").unwrap();
        let m = mode_in(&d);
        assert_eq!(m, Portable::ReadOnly(d.join("data")));
        assert_eq!(m.dir("mdpad"), None);
        assert!(m.message().unwrap().contains("cannot write"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
