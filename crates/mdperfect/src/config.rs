//! Best-effort persistence for small user preferences.
//!
//! Configuration failures never prevent the editor from starting or exiting;
//! malformed or unreadable configuration falls back to defaults.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
/// User preferences stored below the operating system's configuration folder.
pub struct Config {
    /// Persisted theme name, or `None` to use the default DOS theme.
    pub theme: Option<String>,
    /// Linux: keep the last copy on the clipboard after exit (a keeper
    /// process serves it until another program copies). `None` = on.
    pub keep_clipboard: Option<bool>,
}

fn config_path() -> Option<PathBuf> {
    // portable mode: data/mdperfect next to the program
    let dir = match mdcore::portable::mode().dir("mdperfect") {
        Some(d) => d,
        None => dirs::config_dir()?.join("mdperfect"),
    };
    Some(dir.join("config.toml"))
}

/// Loads configuration, falling back to defaults on any error.
pub fn load() -> Config {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

/// Saves configuration on a best-effort basis.
///
/// Preference persistence errors are intentionally non-fatal.
pub fn save(config: &Config) {
    let Some(path) = config_path() else { return };
    let Ok(body) = toml::to_string_pretty(config) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, body);
}
