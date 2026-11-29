//! macOS only: the app menu's Quit item (Cmd+Q) asks about unsaved changes.

use objc2::{MainThreadMarker, sel};
use objc2_app_kit::NSApplication;

/// winit's default app menu sends Quit (Cmd+Q) to `terminate:`, which ends
/// the process at once: no save question, and no `Drop`. This points that
/// item at `performClose:` instead. The key window then gets a close
/// request, as from its close button, and mdpad asks before it closes.
pub fn quit_asks_first() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(menu) = NSApplication::sharedApplication(mtm).mainMenu() else {
        return;
    };
    for i in 0..menu.numberOfItems() {
        let Some(sub) = menu.itemAtIndex(i).and_then(|item| item.submenu()) else {
            continue;
        };
        for j in 0..sub.numberOfItems() {
            let Some(item) = sub.itemAtIndex(j) else {
                continue;
            };
            if item.action() == Some(sel!(terminate:)) {
                // SAFETY: performClose: is a valid selector; NSWindow, the
                // first responder chain's end, implements it
                unsafe { item.setAction(Some(sel!(performClose:))) };
            }
        }
    }
}
