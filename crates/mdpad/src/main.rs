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
#[cfg(target_os = "macos")]
mod macos;
mod markup;
mod page;
mod sysclip;
mod theme;
mod trace;
mod widget;

use std::path::PathBuf;

/// The folder of mdpad's settings and recovery snapshots: `data/mdpad`
/// next to the program in portable mode, else eframe's folder.
pub(crate) fn storage_dir() -> Option<PathBuf> {
    mdcore::portable::mode()
        .dir("mdpad")
        .or_else(|| eframe::storage_dir("mdpad"))
}

fn main() -> eframe::Result {
    // the keeper process of the last copy (see mdcore::clipkeep)
    if mdcore::clipkeep::requested() {
        mdcore::clipkeep::serve();
        return Ok(());
    }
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
        // mdpad turns the clipboard keys into events itself
        // (`sysclip::clipboard_keys`): egui-winit's clipboard read gets no
        // text on some Wayland desktops (Omarchy), and then it drops the key
        clipboard_shortcuts: false,
        // portable mode: data/mdpad next to the program (a file path)
        persistence_path: mdcore::portable::mode()
            .dir("mdpad")
            .map(|d| d.join("app.ron")),
        ..Default::default()
    };
    // files from Finder: the handler must be in place before the launch
    #[cfg(target_os = "macos")]
    macos::receive_opened_files();
    eframe::run_native(
        "mdpad",
        options,
        Box::new(move |cc| {
            // winit made the app menu before this call
            #[cfg(target_os = "macos")]
            {
                macos::quit_asks_first();
                macos::set_context(&cc.egui_ctx);
            }
            Ok(Box::new(app::MdPad::new(cc, path)))
        }),
    )
}

/// Test builds count live heap bytes, for the memory breakdown test
/// (`formatted::tests::mem_breakdown`).
#[cfg(test)]
pub(crate) mod heap {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicIsize, Ordering};

    static LIVE: AtomicIsize = AtomicIsize::new(0);

    struct Counting;

    // SAFETY: every call goes to the system allocator unchanged.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let p = unsafe { System.alloc(l) };
            if !p.is_null() {
                LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
            }
            p
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            unsafe { System.dealloc(p, l) };
            LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        }
    }

    #[global_allocator]
    static A: Counting = Counting;

    /// Live heap bytes of the whole test process.
    pub fn live() -> isize {
        LIVE.load(Ordering::Relaxed)
    }
}
