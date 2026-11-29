//! Static menu definitions, keyboard navigation, hit testing, and rendering.

use crate::term::screen::Screen;
use crate::theme::Theme;

/// Everything a menu item can ask the application to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    /// Start a blank document.
    New,
    /// Open a document picker.
    Open,
    /// Save to the current path.
    Save,
    /// Choose a path and save.
    SaveAs,
    /// Exit after any unsaved-change confirmation.
    Exit,
    /// Undo one edit group.
    Undo,
    /// Redo one edit group.
    Redo,
    /// Cut the selection.
    Cut,
    /// Copy the selection.
    Copy,
    /// Copy the code block at the caret (code only, no fences).
    CopyBlock,
    /// Paste clipboard text.
    Paste,
    /// Paste the clipboard text exactly (no Markdown from HTML).
    PastePlain,
    /// Select the entire source document.
    SelectAll,
    /// Open Find.
    Find,
    /// Open Find and Replace.
    Replace,
    /// Repeat the previous search.
    FindNext,
    /// Switch source/formatted presentation.
    ToggleView,
    /// Switch between the bundled themes.
    ThemeToggle,
    /// Linux: keep the last copy on the clipboard after exit, or not.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    KeepClipboardToggle,
    /// Show release and application information.
    About,
    /// Toggle inline formatting around the selection/caret.
    Bold,
    /// Toggle emphasis.
    Italic,
    /// Toggle combined strong emphasis.
    BoldItalic,
    /// Toggle strikethrough.
    Strike,
    /// Toggle inline code.
    InlineCode,
    /// Set the current line's heading level; 0 removes the heading.
    Heading(u8),
    /// Open the table-dimension dialog.
    InsertTable,
    /// Insert a horizontal rule paragraph.
    InsertRule,
    /// Insert a Markdown link template.
    InsertLink,
    /// Insert a fenced code block.
    InsertCodeBlock,
    /// Open the box-character palette.
    BoxChars,
    /// Insert a directory-tree template.
    TreeTemplate,
    /// Convert selected indented lines to a box-drawing tree.
    SelectionToTree,
    /// The next line-end type (LF, CRLF, CR) for the next save.
    LineEndings,
}

/// A separator or executable dropdown entry.
pub enum MenuItem {
    /// Non-selectable horizontal separator.
    Sep,
    /// Selectable command entry.
    Item {
        /// Display label.
        label: &'static str,
        /// Accelerator character.
        hotkey: char,
        /// Display-only shortcut hint.
        shortcut: &'static str,
        /// Command dispatched on activation.
        cmd: Command,
    },
}

/// Static definition of one top-level menu.
pub struct MenuDef {
    /// Menu-bar title.
    pub title: &'static str,
    /// Alt-key accelerator.
    pub hotkey: char,
    /// Dropdown entries.
    pub items: &'static [MenuItem],
}

/// Complete application menu hierarchy.
pub const MENUS: &[MenuDef] = &[
    MenuDef {
        title: "File",
        hotkey: 'f',
        items: &[
            MenuItem::Item {
                label: "New",
                hotkey: 'n',
                shortcut: "",
                cmd: Command::New,
            },
            MenuItem::Item {
                label: "Open...",
                hotkey: 'o',
                shortcut: "",
                cmd: Command::Open,
            },
            MenuItem::Item {
                label: "Save",
                hotkey: 's',
                shortcut: "Ctrl+S",
                cmd: Command::Save,
            },
            MenuItem::Item {
                label: "Save As...",
                hotkey: 'a',
                shortcut: "",
                cmd: Command::SaveAs,
            },
            MenuItem::Sep,
            MenuItem::Item {
                label: "Line Endings",
                hotkey: 'l',
                shortcut: "",
                cmd: Command::LineEndings,
            },
            MenuItem::Sep,
            MenuItem::Item {
                label: "Exit",
                hotkey: 'x',
                shortcut: "Ctrl+Q",
                cmd: Command::Exit,
            },
        ],
    },
    MenuDef {
        title: "Edit",
        hotkey: 'e',
        items: &[
            MenuItem::Item {
                label: "Undo",
                hotkey: 'u',
                shortcut: "Ctrl+Z",
                cmd: Command::Undo,
            },
            MenuItem::Item {
                label: "Redo",
                hotkey: 'r',
                shortcut: "Ctrl+Y",
                cmd: Command::Redo,
            },
            MenuItem::Sep,
            MenuItem::Item {
                label: "Cut",
                hotkey: 't',
                shortcut: "Ctrl+X",
                cmd: Command::Cut,
            },
            MenuItem::Item {
                label: "Copy",
                hotkey: 'c',
                shortcut: "Ctrl+C",
                cmd: Command::Copy,
            },
            MenuItem::Item {
                label: "Copy Code Block",
                hotkey: 'b',
                shortcut: "Ctrl+E",
                cmd: Command::CopyBlock,
            },
            MenuItem::Item {
                label: "Paste",
                hotkey: 'p',
                shortcut: "Ctrl+V",
                cmd: Command::Paste,
            },
            MenuItem::Item {
                label: "Paste as Plain Text",
                hotkey: 'a',
                shortcut: "",
                cmd: Command::PastePlain,
            },
            // Windows and macOS keep the copy themselves
            #[cfg(target_os = "linux")]
            MenuItem::Item {
                label: "Keep Copy After Exit",
                hotkey: 'k',
                shortcut: "",
                cmd: Command::KeepClipboardToggle,
            },
            MenuItem::Sep,
            MenuItem::Item {
                label: "Select All",
                hotkey: 'l',
                shortcut: "Ctrl+A",
                cmd: Command::SelectAll,
            },
            MenuItem::Sep,
            MenuItem::Item {
                label: "Find...",
                hotkey: 'f',
                shortcut: "Ctrl+F",
                cmd: Command::Find,
            },
            MenuItem::Item {
                label: "Replace...",
                hotkey: 'e',
                shortcut: "Ctrl+R",
                cmd: Command::Replace,
            },
            MenuItem::Item {
                label: "Repeat Last Find",
                hotkey: 'n',
                shortcut: "F3",
                cmd: Command::FindNext,
            },
        ],
    },
    MenuDef {
        title: "View",
        hotkey: 'v',
        items: &[
            MenuItem::Item {
                label: "Switch View",
                hotkey: 's',
                shortcut: "Ctrl+W",
                cmd: Command::ToggleView,
            },
            MenuItem::Sep,
            MenuItem::Item {
                label: "Theme",
                hotkey: 't',
                shortcut: "",
                cmd: Command::ThemeToggle,
            },
        ],
    },
    MenuDef {
        title: "Insert",
        hotkey: 'i',
        items: &[
            MenuItem::Item {
                label: "Table...",
                hotkey: 't',
                shortcut: "",
                cmd: Command::InsertTable,
            },
            MenuItem::Item {
                label: "Horizontal Rule",
                hotkey: 'r',
                shortcut: "",
                cmd: Command::InsertRule,
            },
            MenuItem::Item {
                label: "Link",
                hotkey: 'l',
                shortcut: "",
                cmd: Command::InsertLink,
            },
            MenuItem::Item {
                label: "Code Block",
                hotkey: 'c',
                shortcut: "",
                cmd: Command::InsertCodeBlock,
            },
            MenuItem::Sep,
            MenuItem::Item {
                label: "Box Characters...",
                hotkey: 'b',
                shortcut: "",
                cmd: Command::BoxChars,
            },
            MenuItem::Item {
                label: "Directory Tree Example",
                hotkey: 'd',
                shortcut: "",
                cmd: Command::TreeTemplate,
            },
            MenuItem::Item {
                label: "Selection to Tree",
                hotkey: 's',
                shortcut: "",
                cmd: Command::SelectionToTree,
            },
        ],
    },
    MenuDef {
        title: "Format",
        hotkey: 't',
        items: &[
            MenuItem::Item {
                label: "Bold",
                hotkey: 'b',
                shortcut: "Ctrl+B",
                cmd: Command::Bold,
            },
            MenuItem::Item {
                label: "Italic",
                hotkey: 'i',
                shortcut: "Ctrl+I",
                cmd: Command::Italic,
            },
            MenuItem::Item {
                label: "Bold + Italic",
                hotkey: 'd',
                shortcut: "",
                cmd: Command::BoldItalic,
            },
            MenuItem::Item {
                label: "Strikethrough",
                hotkey: 's',
                shortcut: "",
                cmd: Command::Strike,
            },
            MenuItem::Item {
                label: "Code",
                hotkey: 'c',
                shortcut: "",
                cmd: Command::InlineCode,
            },
            MenuItem::Sep,
            MenuItem::Item {
                label: "Heading 1",
                hotkey: '1',
                shortcut: "",
                cmd: Command::Heading(1),
            },
            MenuItem::Item {
                label: "Heading 2",
                hotkey: '2',
                shortcut: "",
                cmd: Command::Heading(2),
            },
            MenuItem::Item {
                label: "Heading 3",
                hotkey: '3',
                shortcut: "",
                cmd: Command::Heading(3),
            },
            MenuItem::Item {
                label: "Normal Text",
                hotkey: 'n',
                shortcut: "",
                cmd: Command::Heading(0),
            },
        ],
    },
    MenuDef {
        title: "Help",
        hotkey: 'h',
        items: &[MenuItem::Item {
            label: "About",
            hotkey: 'a',
            shortcut: "",
            cmd: Command::About,
        }],
    },
];

/// Column where each menu title starts on the bar.
pub fn title_col(index: usize) -> u16 {
    let mut x = 2u16;
    for def in MENUS.iter().take(index) {
        x += def.title.len() as u16 + 2;
    }
    x
}

/// Finds a top-level menu by its Alt accelerator.
pub fn menu_by_hotkey(c: char) -> Option<usize> {
    MENUS
        .iter()
        .position(|m| m.hotkey == c.to_ascii_lowercase())
}

/// Which menu title (if any) sits under column `x` on the menu bar.
pub fn title_at(x: u16) -> Option<usize> {
    MENUS.iter().enumerate().find_map(|(i, def)| {
        let start = title_col(i).saturating_sub(1);
        let end = title_col(i) + def.title.len() as u16 + 1;
        (x >= start && x < end).then_some(i)
    })
}

/// Result of testing a terminal cell against an open dropdown.
pub enum DropdownHit {
    /// Cell belongs to the indexed menu item.
    Item(usize),
    /// Cell is within the dropdown frame but not an item.
    Inside,
    /// Cell is outside the dropdown.
    Outside,
}

/// Live values interpolated into menu labels.
pub struct MenuCtx<'a> {
    /// Current theme name interpolated into the View menu.
    pub theme_name: &'a str,
    /// Current line-ending mode interpolated into the File menu.
    pub line_ending: &'a str,
    /// The `keep_clipboard` setting, shown in the Edit menu (Linux).
    pub keep_clipboard: bool,
}

/// Hit-test a click against the open dropdown of `state`.
pub fn dropdown_hit(state: &MenuState, ctx: &MenuCtx, x: u16, y: u16) -> DropdownHit {
    let items = state.items();
    let inner = dropdown_inner_width(state, ctx);
    let x0 = title_col(state.open).saturating_sub(1);
    let x1 = x0 + inner as u16 + 2;
    let y0 = 1u16;
    let y1 = y0 + items.len() as u16 + 2;
    if x < x0 || x >= x1 || y < y0 || y >= y1 {
        return DropdownHit::Outside;
    }
    let row = y.checked_sub(y0 + 1).map(|r| r as usize);
    match row {
        Some(i) if i < items.len() && matches!(items[i], MenuItem::Item { .. }) => {
            DropdownHit::Item(i)
        }
        _ => DropdownHit::Inside,
    }
}

/// Rendered label of an item; some entries interpolate live state.
fn item_label(it: &MenuItem, ctx: &MenuCtx) -> Option<(String, char, &'static str)> {
    match it {
        MenuItem::Sep => None,
        MenuItem::Item {
            label,
            hotkey,
            shortcut,
            cmd,
        } => {
            let text = match cmd {
                Command::ThemeToggle => format!("Theme: {}", ctx.theme_name),
                Command::KeepClipboardToggle => format!(
                    "Keep Copy After Exit: {}",
                    if ctx.keep_clipboard { "On" } else { "Off" }
                ),
                Command::LineEndings => format!("Line Endings: {}", ctx.line_ending),
                _ => (*label).to_string(),
            };
            Some((text, *hotkey, shortcut))
        }
    }
}

/// Interior width of the dropdown box (shared by draw and hit-test).
fn dropdown_inner_width(state: &MenuState, ctx: &MenuCtx) -> usize {
    let mut width = 0usize;
    for it in state.items() {
        if let Some((text, _, shortcut)) = item_label(it, ctx) {
            let len = text.chars().count()
                + if shortcut.is_empty() {
                    0
                } else {
                    shortcut.len() + 2
                };
            width = width.max(len);
        }
    }
    width + 2
}

/// Open-menu navigation state (the menu bar with one dropdown showing).
pub struct MenuState {
    /// Index of the open top-level menu.
    pub open: usize,
    /// Index of the selected dropdown entry.
    pub sel: usize,
}

impl MenuState {
    /// Opens a menu and selects its first executable entry.
    pub fn new(open: usize) -> Self {
        let mut s = MenuState { open, sel: 0 };
        s.sel = s.next_selectable(0, 1);
        s
    }

    fn items(&self) -> &'static [MenuItem] {
        MENUS[self.open].items
    }

    fn next_selectable(&self, from: usize, dir: isize) -> usize {
        let n = self.items().len();
        let mut i = from;
        for _ in 0..n {
            if matches!(self.items()[i], MenuItem::Item { .. }) {
                return i;
            }
            i = (i as isize + dir).rem_euclid(n as isize) as usize;
        }
        0
    }

    /// Moves selection by `dir`, wrapping and skipping separators.
    pub fn move_sel(&mut self, dir: isize) {
        let n = self.items().len() as isize;
        let next = (self.sel as isize + dir).rem_euclid(n) as usize;
        self.sel = self.next_selectable(next, dir);
    }

    /// Switches top-level menus by `dir`, wrapping at both ends.
    pub fn switch_menu(&mut self, dir: isize) {
        let n = MENUS.len() as isize;
        *self = MenuState::new(((self.open as isize + dir).rem_euclid(n)) as usize);
    }

    /// Returns the command under the current selection.
    pub fn selected_cmd(&self) -> Option<Command> {
        match self.items()[self.sel] {
            MenuItem::Item { cmd, .. } => Some(cmd),
            MenuItem::Sep => None,
        }
    }

    /// Resolves a dropdown accelerator to its command.
    pub fn cmd_by_hotkey(&self, c: char) -> Option<Command> {
        let c = c.to_ascii_lowercase();
        self.items().iter().find_map(|it| match it {
            MenuItem::Item { hotkey, cmd, .. } if *hotkey == c => Some(*cmd),
            _ => None,
        })
    }
}

/// Paint the open dropdown; the menu bar itself is drawn by chrome.
pub fn draw_dropdown(screen: &mut Screen, theme: &Theme, state: &MenuState, ctx: &MenuCtx) {
    let items = state.items();
    let label_of = |it: &MenuItem| item_label(it, ctx);
    let inner = dropdown_inner_width(state, ctx);
    let x0 = title_col(state.open).saturating_sub(1);
    let y0 = 1u16;

    // frame
    let top = format!("┌{}┐", "─".repeat(inner));
    let bottom = format!("└{}┘", "─".repeat(inner));
    screen.print(x0, y0, &top, theme.dialog_border);
    for (i, it) in items.iter().enumerate() {
        let y = y0 + 1 + i as u16;
        match label_of(it) {
            None => {
                screen.print(
                    x0,
                    y,
                    &format!("├{}┤", "─".repeat(inner)),
                    theme.dialog_border,
                );
            }
            Some((text, hotkey, shortcut)) => {
                let selected = i == state.sel;
                let (body, hot) = if selected {
                    (theme.menu_sel, theme.menu_sel_hotkey)
                } else {
                    (theme.dialog, theme.menubar_hotkey)
                };
                screen.print(x0, y, "│", theme.dialog_border);
                screen.fill(x0 + 1, y, x0 + 1 + inner as u16, " ", body);
                // label with highlighted hotkey letter
                let mut x = x0 + 2;
                let mut hot_done = false;
                for ch in text.chars() {
                    let style = if !hot_done && ch.to_ascii_lowercase() == hotkey {
                        hot_done = true;
                        hot
                    } else {
                        body
                    };
                    x = screen.print(x, y, &ch.to_string(), style);
                }
                if !shortcut.is_empty() {
                    let sx = x0 + 1 + inner as u16 - 1 - shortcut.len() as u16;
                    screen.print(sx, y, shortcut, body);
                }
                screen.print(x0 + 1 + inner as u16, y, "│", theme.dialog_border);
            }
        }
        screen.shade(x0 + 2 + inner as u16, y, theme.shadow);
        screen.shade(x0 + 3 + inner as u16, y, theme.shadow);
    }
    let by = y0 + 1 + items.len() as u16;
    screen.print(x0, by, &bottom, theme.dialog_border);
    screen.shade(x0 + 2 + inner as u16, by, theme.shadow);
    screen.shade(x0 + 3 + inner as u16, by, theme.shadow);
    for x in x0 + 2..x0 + 4 + inner as u16 {
        screen.shade(x, by + 1, theme.shadow);
    }
}
