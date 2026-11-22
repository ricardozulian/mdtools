//! mdpad — a light, fast WYSIWYG Markdown editor (GUI sibling of mdperfect).
//!
//! The editing rules live in the shared `mdcore` crate; this crate draws the
//! document with egui and maps mouse, keyboard and IME input to editor
//! commands.
#![warn(missing_docs)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod dialogs;
mod fonts;
mod formatted;
mod markup;
mod page;
mod recovery;
mod theme;
mod widget;

use std::path::PathBuf;

fn main() -> eframe::Result {
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("mdpad")
            .with_icon(eframe::egui::IconData {
                // 64x64 RGBA, generated with the .ico (see assets/)
                rgba: include_bytes!("../assets/icon-64.rgba").to_vec(),
                width: 64,
                height: 64,
            })
            .with_inner_size([1000.0, 760.0])
            .with_min_inner_size([480.0, 320.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "mdpad",
        options,
        Box::new(move |cc| Ok(Box::new(app::MdPad::new(cc, path)))),
    )
}
