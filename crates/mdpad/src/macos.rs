//! macOS only: the app menu's Quit item (Cmd+Q) asks about unsaved changes,
//! and files from Finder (Open With, a double-click, a drop on the Dock
//! icon) open in mdpad.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use eframe::egui;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{ClassType, MainThreadMarker, class, define_class, msg_send, sel};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSString, NSURL};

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

/// Files from Finder that mdpad did not open yet. When Finder starts mdpad
/// for a file, the file comes before the window exists.
static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// mdpad's egui context: a file from Finder wakes mdpad when it is idle.
static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

// Apple Event codes (four characters as one big-endian number)
const K_CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const K_AE_OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
const KEY_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and OpenHandler
    // does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "MdpadOpenHandler"]
    struct OpenHandler;

    impl OpenHandler {
        /// NSApplicationWillFinishLaunchingNotification. NSApplication's
        /// own Apple Event handlers are in place now: this one replaces its
        /// "open documents" handler before the launch's file comes. (winit
        /// has no event for files from Finder.)
        #[unsafe(method(willFinishLaunching:))]
        fn will_finish_launching(&self, _note: &AnyObject) {
            // SAFETY: NSAppleEventManager's documented API; the selector
            // is a method of this class with the expected arguments
            unsafe {
                let manager: Retained<AnyObject> =
                    msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
                let _: () = msg_send![
                    &*manager,
                    setEventHandler: self,
                    andSelector: sel!(handleOpenDocuments:withReplyEvent:),
                    forEventClass: K_CORE_EVENT_CLASS,
                    andEventID: K_AE_OPEN_DOCUMENTS
                ];
            }
        }

        /// The "open documents" Apple Event: a list of file URLs.
        #[unsafe(method(handleOpenDocuments:withReplyEvent:))]
        fn handle_open_documents(&self, event: &AnyObject, _reply: &AnyObject) {
            let paths = file_paths(event);
            if paths.is_empty() {
                return;
            }
            OPENED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend(paths);
            if let Some(ctx) = CONTEXT.get() {
                ctx.request_repaint();
            }
        }
    }
);

/// The file paths in an "open documents" event.
fn file_paths(event: &AnyObject) -> Vec<PathBuf> {
    // SAFETY: NSAppleEventDescriptor's documented API (macOS 10.11 and
    // later for fileURLValue); `event` is an NSAppleEventDescriptor
    unsafe {
        let list: Option<Retained<AnyObject>> =
            msg_send![event, paramDescriptorForKeyword: KEY_DIRECT_OBJECT];
        let Some(list) = list else {
            return Vec::new();
        };
        let count: isize = msg_send![&*list, numberOfItems];
        let items: Vec<Retained<AnyObject>> = if count <= 0 {
            // one file, not in a list
            vec![list]
        } else {
            (1..=count)
                .filter_map(|i| -> Option<Retained<AnyObject>> {
                    msg_send![&*list, descriptorAtIndex: i]
                })
                .collect()
        };
        items
            .iter()
            .filter_map(|item| {
                let url: Option<Retained<NSURL>> = msg_send![&**item, fileURLValue];
                url?.path().map(|p| PathBuf::from(p.to_string()))
            })
            .collect()
    }
}

/// Starts the reception of files from Finder. Call it in `main`, before
/// the event loop starts: the handler must be in place at launch.
pub fn receive_opened_files() {
    // SAFETY: NSNotificationCenter's documented API; the selector is a
    // method of OpenHandler that takes the notification
    unsafe {
        let handler: Retained<OpenHandler> = msg_send![OpenHandler::class(), new];
        let center: Retained<AnyObject> = msg_send![class!(NSNotificationCenter), defaultCenter];
        let name = NSString::from_str("NSApplicationWillFinishLaunchingNotification");
        let _: () = msg_send![
            &*center,
            addObserver: &*handler,
            selector: sel!(willFinishLaunching:),
            name: &*name,
            object: Option::<&AnyObject>::None
        ];
        // the notification center and the Apple Event manager do not keep
        // their handler: it lives as long as mdpad
        std::mem::forget(handler);
    }
}

/// Gives the egui context to the Finder handler (in the app creator).
pub fn set_context(ctx: &egui::Context) {
    let _ = CONTEXT.set(ctx.clone());
}

/// The next file from Finder. mdpad has one document: when Finder sends
/// some files at once, mdpad opens the first one.
pub fn take_opened() -> Option<PathBuf> {
    let mut opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    let first = (!opened.is_empty()).then(|| opened.remove(0));
    opened.clear();
    first
}
