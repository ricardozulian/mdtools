//! Modal dialog models and renderer.
//!
//! Dialog values are retained as state and returned to [`crate::app::App`],
//! which remains responsible for document mutations and filesystem actions.

use std::path::{Path, PathBuf};

use crate::term::input::{Action, Motion};
use crate::term::screen::Screen;
use crate::theme::Theme;

/// What to do once a confirm/save flow completes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum After {
    /// No follow-up action.
    None,
    /// Create a blank document.
    New,
    /// Open the file picker.
    ShowOpen,
    /// Exit the application.
    Exit,
}

// ---------------------------------------------------------------- widgets

/// Single-line text field with horizontal scrolling.
pub struct TextInput {
    /// UTF-8 field contents.
    pub value: String,
    /// Caret byte offset within `value`.
    pub cursor: usize,
    scroll: usize,
}

impl TextInput {
    /// Creates a field with its caret at the end of `value`.
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        let cursor = value.len();
        TextInput {
            value,
            cursor,
            scroll: 0,
        }
    }

    /// Returns true if the action was consumed by the field.
    pub fn handle(&mut self, action: Action) -> bool {
        match action {
            Action::Insert(c) => {
                self.value.insert(self.cursor, c);
                self.cursor += c.len_utf8();
                true
            }
            Action::Backspace => {
                if let Some(c) = self.value[..self.cursor].chars().next_back() {
                    self.cursor -= c.len_utf8();
                    self.value.remove(self.cursor);
                }
                true
            }
            Action::Delete => {
                if self.cursor < self.value.len() {
                    self.value.remove(self.cursor);
                }
                true
            }
            Action::Move { motion, .. } => match motion {
                Motion::Left => {
                    if let Some(c) = self.value[..self.cursor].chars().next_back() {
                        self.cursor -= c.len_utf8();
                    }
                    true
                }
                Motion::Right => {
                    if let Some(c) = self.value[self.cursor..].chars().next() {
                        self.cursor += c.len_utf8();
                    }
                    true
                }
                Motion::Home => {
                    self.cursor = 0;
                    true
                }
                Motion::End => {
                    self.cursor = self.value.len();
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Draws the field; returns the hardware-cursor position when focused.
    pub fn draw(
        &mut self,
        screen: &mut Screen,
        x: u16,
        y: u16,
        w: u16,
        theme: &Theme,
        focused: bool,
    ) -> Option<(u16, u16)> {
        let cur_col = self.value[..self.cursor].chars().count();
        let w = w as usize;
        if cur_col < self.scroll {
            self.scroll = cur_col;
        } else if cur_col >= self.scroll + w {
            self.scroll = cur_col + 1 - w;
        }
        let visible: String = self.value.chars().skip(self.scroll).take(w).collect();
        screen.fill(x, y, x + w as u16, " ", theme.input);
        screen.print(x, y, &visible, theme.input);
        focused.then(|| (x + (cur_col - self.scroll) as u16, y))
    }
}

// ---------------------------------------------------------------- dialogs

/// Unsaved-change or overwrite confirmation state.
pub struct ConfirmDialog {
    /// Frame title.
    pub title: String,
    /// Confirmation question.
    pub message: String,
    /// (label, hotkey)
    pub buttons: Vec<(String, char)>,
    /// Selected button index.
    pub sel: usize,
    /// Operation-specific confirmation payload.
    pub kind: ConfirmKind,
}

/// Confirmation operation and continuation data.
pub enum ConfirmKind {
    /// Unsaved changes in the way of `after`: Save / Discard / Cancel.
    Discard {
        /// Action to perform after saving or discarding.
        after: After,
    },
    /// Save As target exists: Yes / No. `prev` restores the file dialog on No.
    Overwrite {
        /// Existing destination path.
        path: PathBuf,
        /// Action to perform after a successful save.
        after: After,
        /// Previous dialog restored when overwrite is declined.
        prev: Box<FileDialog>,
    },
    /// Unsaved work from a crashed session: Restore / Discard / Later.
    Recover(Box<mdcore::recovery::Snapshot>),
}

impl ConfirmDialog {
    /// Builds the Restore/Discard/Later prompt for a crash snapshot.
    pub fn recover(snap: mdcore::recovery::Snapshot) -> Self {
        ConfirmDialog {
            title: "Recover Unsaved Work".into(),
            message: format!("Unsaved changes to {} from {}.", snap.name(), snap.age()),
            buttons: vec![
                ("Restore".into(), 'r'),
                ("Discard".into(), 'd'),
                ("Later".into(), 'l'),
            ],
            sel: 0,
            kind: ConfirmKind::Recover(Box::new(snap)),
        }
    }

    /// Builds the Save/Discard/Cancel prompt for a modified document.
    pub fn discard(doc_name: &str, after: After) -> Self {
        ConfirmDialog {
            title: "Unsaved Changes".into(),
            message: format!("{doc_name} has unsaved changes."),
            buttons: vec![
                ("Save".into(), 's'),
                ("Discard".into(), 'd'),
                ("Cancel".into(), 'c'),
            ],
            sel: 0,
            kind: ConfirmKind::Discard { after },
        }
    }

    /// Builds the Yes/No prompt for an existing save destination.
    pub fn overwrite(path: PathBuf, after: After, prev: Box<FileDialog>) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        ConfirmDialog {
            title: "Overwrite".into(),
            message: format!("{name} already exists. Overwrite?"),
            buttons: vec![("Yes".into(), 'y'), ("No".into(), 'n')],
            sel: 1,
            kind: ConfirmKind::Overwrite { path, after, prev },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
/// File dialog operation.
pub enum FileMode {
    /// Select a file to read.
    Open,
    /// Select a destination to write.
    SaveAs,
}

/// File picker state shared by Open and Save As.
pub struct FileDialog {
    /// Current operation.
    pub mode: FileMode,
    /// Directory being listed.
    pub dir: PathBuf,
    /// File-name/path field.
    pub input: TextInput,
    /// (name, is_dir), ".." first, then dirs, then files.
    pub entries: Vec<(String, bool)>,
    /// Selected directory-entry index.
    pub sel: usize,
    /// Top visible directory-entry index.
    pub scroll: usize,
    /// Whether keyboard focus is in the listing rather than the input.
    pub focus_list: bool,
    /// Follow-up action after a successful save.
    pub after: After,
    /// Last directory or validation error shown to the user.
    pub error: Option<String>,
}

impl FileDialog {
    /// Creates a picker rooted at `dir` and loads its entries.
    pub fn new(mode: FileMode, dir: PathBuf, filename: &str, after: After) -> Self {
        let mut d = FileDialog {
            mode,
            dir,
            input: TextInput::new(filename),
            entries: Vec::new(),
            sel: 0,
            scroll: 0,
            focus_list: false,
            after,
            error: None,
        };
        d.refresh();
        d
    }

    /// Reloads and sorts the current directory listing.
    pub fn refresh(&mut self) {
        self.entries.clear();
        self.sel = 0;
        self.scroll = 0;
        if self.dir.parent().is_some() {
            self.entries.push(("..".into(), true));
        }
        match std::fs::read_dir(&self.dir) {
            Ok(rd) => {
                let mut dirs = Vec::new();
                let mut files = Vec::new();
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    if is_dir {
                        dirs.push(name);
                    } else {
                        files.push(name);
                    }
                }
                dirs.sort_by_key(|s| s.to_lowercase());
                files.sort_by_key(|s| s.to_lowercase());
                self.entries.extend(dirs.into_iter().map(|d| (d, true)));
                self.entries.extend(files.into_iter().map(|f| (f, false)));
            }
            Err(e) => self.error = Some(format!("Cannot read directory: {e}")),
        }
    }

    /// Changes directory and refreshes the listing.
    pub fn cd(&mut self, target: &Path) {
        if let Ok(canon) = std::fs::canonicalize(target) {
            self.dir = canon;
        } else {
            self.dir = target.to_path_buf();
        }
        self.error = None;
        self.refresh();
    }

    /// The path the dialog currently points at (input resolved against dir).
    pub fn resolve(&self) -> PathBuf {
        let p = PathBuf::from(self.input.value.trim());
        if p.is_absolute() { p } else { self.dir.join(p) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
/// Keyboard focus within Find/Replace.
pub enum FindFocus {
    /// Search query field.
    Query,
    /// Replacement field.
    Replace,
    /// Match-case checkbox.
    Case,
    /// Action buttons.
    Buttons,
}

/// Find and optional replacement dialog state.
pub struct FindDialog {
    /// Search query.
    pub query: TextInput,
    /// Replacement text.
    pub replace: TextInput,
    /// Whether replacement controls are enabled.
    pub with_replace: bool,
    /// Whether matching is case-sensitive.
    pub match_case: bool,
    /// Focused control group.
    pub focus: FindFocus,
    /// Selected action button.
    pub button: usize,
}

impl FindDialog {
    /// Creates Find or Find/Replace with an initial query.
    pub fn new(with_replace: bool, initial: &str) -> Self {
        FindDialog {
            query: TextInput::new(initial),
            replace: TextInput::new(""),
            with_replace,
            match_case: false,
            focus: FindFocus::Query,
            button: 0,
        }
    }

    /// Returns the action buttons available in the current mode.
    pub fn buttons(&self) -> &'static [(&'static str, char)] {
        if self.with_replace {
            &[("Find Next", 'f'), ("Replace", 'r'), ("Replace All", 'a')]
        } else {
            &[("Find Next", 'f')]
        }
    }

    /// Moves focus forward or backward through enabled controls.
    pub fn cycle_focus(&mut self, back: bool) {
        use FindFocus::*;
        let order: &[FindFocus] = if self.with_replace {
            &[Query, Replace, Case, Buttons]
        } else {
            &[Query, Case, Buttons]
        };
        let i = order.iter().position(|f| *f == self.focus).unwrap_or(0);
        let n = order.len();
        self.focus = order[if back { (i + n - 1) % n } else { (i + 1) % n }];
    }
}

/// Table insertion dimensions dialog.
pub struct TableDialog {
    /// Number-of-columns field.
    pub cols: TextInput,
    /// Number-of-body-rows field.
    pub rows: TextInput,
    /// 0 = columns field, 1 = rows field
    pub focus: u8,
}

impl TableDialog {
    /// Creates a dialog with a two-column, two-row default.
    pub fn new() -> Self {
        TableDialog {
            cols: TextInput::new("2"),
            rows: TextInput::new("2"),
            focus: 0,
        }
    }

    /// Parses validated dimensions, limited to 12 columns and 99 rows.
    pub fn dims(&self) -> Option<(usize, usize)> {
        let cols: usize = self.cols.value.trim().parse().ok()?;
        let rows: usize = self.rows.value.trim().parse().ok()?;
        ((1..=12).contains(&cols) && (1..=99).contains(&rows)).then_some((cols, rows))
    }
}

/// The box-drawing character palette (Insert -> Box Characters).
pub const BOX_PALETTE: &[&[&str]] = &[
    &["─", "│", "┌", "┬", "┐", "├", "┼", "┤", "└", "┴", "┘"],
    &["═", "║", "╔", "╦", "╗", "╠", "╬", "╣", "╚", "╩", "╝"],
    &["╭", "╮", "╰", "╯", "▲", "▼", "◄", "►", "•", "·", "█"],
];

/// Box-drawing palette cursor state.
pub struct BoxCharsDialog {
    /// Selected palette row.
    pub row: usize,
    /// Selected palette column.
    pub col: usize,
}

impl BoxCharsDialog {
    /// Selects the first palette character.
    pub fn new() -> Self {
        BoxCharsDialog { row: 0, col: 0 }
    }

    /// Returns the currently selected character.
    pub fn selected(&self) -> &'static str {
        BOX_PALETTE[self.row][self.col]
    }

    /// Moves by row/column deltas with wraparound.
    pub fn nav(&mut self, dr: isize, dc: isize) {
        let rows = BOX_PALETTE.len() as isize;
        self.row = (self.row as isize + dr).rem_euclid(rows) as usize;
        let cols = BOX_PALETTE[self.row].len() as isize;
        self.col = (self.col as isize + dc).rem_euclid(cols) as usize;
    }
}

/// Active modal overlay.
pub enum Dialog {
    /// Application/version information.
    About,
    /// Save/discard or overwrite confirmation.
    Confirm(ConfirmDialog),
    /// Open or Save As picker.
    File(FileDialog),
    /// Find or Find/Replace dialog.
    Find(FindDialog),
    /// Table dimensions.
    Table(TableDialog),
    /// Box-drawing palette.
    BoxChars(BoxCharsDialog),
}

// ---------------------------------------------------------------- drawing

/// Fill a bordered, shadowed frame with a centered title; returns interior origin.
pub fn draw_frame(
    screen: &mut Screen,
    theme: &Theme,
    x0: u16,
    y0: u16,
    w: u16,
    h: u16,
    title: &str,
) {
    let inner = (w - 2) as usize;
    screen.print(
        x0,
        y0,
        &format!("┌{}┐", "─".repeat(inner)),
        theme.dialog_border,
    );
    if !title.is_empty() {
        let t = format!(" {title} ");
        let tx = x0 + 1 + ((inner.saturating_sub(t.chars().count())) / 2) as u16;
        screen.print(tx, y0, &t, theme.dialog_border);
    }
    for y in y0 + 1..y0 + h - 1 {
        screen.print(x0, y, "│", theme.dialog_border);
        screen.fill(x0 + 1, y, x0 + w - 1, " ", theme.dialog);
        screen.print(x0 + w - 1, y, "│", theme.dialog_border);
    }
    screen.print(
        x0,
        y0 + h - 1,
        &format!("└{}┘", "─".repeat(inner)),
        theme.dialog_border,
    );
    // drop shadow: right two columns and bottom row
    for y in y0 + 1..y0 + h + 1 {
        screen.shade(x0 + w, y, theme.shadow);
        screen.shade(x0 + w + 1, y, theme.shadow);
    }
    for x in x0 + 2..x0 + w + 2 {
        screen.shade(x, y0 + h, theme.shadow);
    }
}

fn draw_buttons(
    screen: &mut Screen,
    theme: &Theme,
    y: u16,
    cx: u16,
    buttons: &[(String, char)],
    sel: usize,
) {
    let total: usize = buttons
        .iter()
        .map(|(l, _)| l.chars().count() + 6)
        .sum::<usize>()
        - 2;
    let mut x = cx.saturating_sub((total / 2) as u16);
    for (i, (label, _)) in buttons.iter().enumerate() {
        let style = if i == sel {
            theme.dialog_button_focus
        } else {
            theme.dialog_button
        };
        let text = format!("[ {label} ]");
        x = screen.print(x, y, &text, style);
        x += 2;
    }
}

/// Draw the active dialog; returns a hardware-cursor position if a field is focused.
pub fn draw(screen: &mut Screen, theme: &Theme, dialog: &mut Dialog) -> Option<(u16, u16)> {
    let (sw, sh) = screen.size();
    match dialog {
        Dialog::About => {
            let lines = [
                concat!("mdperfect ", env!("CARGO_PKG_VERSION")),
                "",
                "A DOS-style dual-view Markdown editor",
                "for the terminal.",
                "",
                "Markup and formatted views, one document.",
                "",
                "Early release: keep important-file backups.",
                "No autosave, recovery journal, or backups.",
                "",
                "Created by Ricardo Amaral",
                "MIT License",
            ];
            let w = 48u16.min(sw.saturating_sub(4));
            let h = lines.len() as u16 + 4;
            let x0 = (sw - w) / 2;
            let y0 = (sh.saturating_sub(h)) / 2;
            draw_frame(screen, theme, x0, y0, w, h, "About");
            for (i, line) in lines.iter().enumerate() {
                let tx =
                    x0 + 1 + ((w as usize - 2).saturating_sub(line.chars().count()) / 2) as u16;
                screen.print(tx, y0 + 1 + i as u16, line, theme.dialog);
            }
            draw_buttons(
                screen,
                theme,
                y0 + h - 2,
                x0 + w / 2,
                &[("OK".into(), 'o')],
                0,
            );
            None
        }
        Dialog::Confirm(c) => {
            let w = (c.message.chars().count() as u16 + 6).clamp(30, sw.saturating_sub(4));
            let h = 7;
            let x0 = (sw - w) / 2;
            let y0 = (sh.saturating_sub(h)) / 2;
            draw_frame(screen, theme, x0, y0, w, h, &c.title);
            let mx =
                x0 + 1 + ((w as usize - 2).saturating_sub(c.message.chars().count()) / 2) as u16;
            screen.print(mx, y0 + 2, &c.message, theme.dialog);
            draw_buttons(screen, theme, y0 + 4, x0 + w / 2, &c.buttons, c.sel);
            None
        }
        Dialog::File(f) => {
            let w = 56u16.min(sw.saturating_sub(4));
            let list_rows = 10u16.min(sh.saturating_sub(12)).max(3);
            let h = list_rows + 8;
            let x0 = (sw - w) / 2;
            let y0 = (sh.saturating_sub(h)) / 2;
            let title = match f.mode {
                FileMode::Open => "Open",
                FileMode::SaveAs => "Save As",
            };
            draw_frame(screen, theme, x0, y0, w, h, title);

            // current directory (left-truncated)
            let dir_str = f.dir.display().to_string();
            let max = (w - 4) as usize;
            let shown: String = if dir_str.chars().count() > max {
                let tail: String = dir_str
                    .chars()
                    .skip(dir_str.chars().count() - (max - 3))
                    .collect();
                format!("...{tail}")
            } else {
                dir_str
            };
            screen.print(x0 + 2, y0 + 1, &shown, theme.dialog);

            screen.print(x0 + 2, y0 + 2, "File name:", theme.dialog);
            let cursor = f
                .input
                .draw(screen, x0 + 2, y0 + 3, w - 4, theme, !f.focus_list);

            // list frame
            let ly0 = y0 + 4;
            let inner = (w - 6) as usize;
            screen.print(
                x0 + 2,
                ly0,
                &format!("┌{}┐", "─".repeat(inner)),
                theme.dialog_border,
            );
            // keep selection in view
            if f.sel < f.scroll {
                f.scroll = f.sel;
            } else if f.sel >= f.scroll + list_rows as usize {
                f.scroll = f.sel + 1 - list_rows as usize;
            }
            for r in 0..list_rows {
                let y = ly0 + 1 + r;
                screen.print(x0 + 2, y, "│", theme.dialog_border);
                screen.fill(x0 + 3, y, x0 + 3 + inner as u16, " ", theme.dialog);
                if let Some((name, is_dir)) = f.entries.get(f.scroll + r as usize) {
                    let selected = f.scroll + r as usize == f.sel;
                    let style = if selected && f.focus_list {
                        theme.menu_sel
                    } else if selected {
                        theme.dialog_button
                    } else {
                        theme.dialog
                    };
                    let text = if *is_dir {
                        format!("{name}{}", std::path::MAIN_SEPARATOR)
                    } else {
                        name.clone()
                    };
                    let clipped: String = text.chars().take(inner - 1).collect();
                    screen.fill(x0 + 3, y, x0 + 3 + inner as u16, " ", style);
                    screen.print(x0 + 3, y, &clipped, style);
                }
                screen.print(x0 + 3 + inner as u16, y, "│", theme.dialog_border);
            }
            screen.print(
                x0 + 2,
                ly0 + 1 + list_rows,
                &format!("└{}┘", "─".repeat(inner)),
                theme.dialog_border,
            );

            let hint = match &f.error {
                Some(e) => e.clone(),
                None => "Tab=Switch  Enter=OK  Esc=Cancel".to_string(),
            };
            let hx = x0 + 1 + ((w as usize - 2).saturating_sub(hint.chars().count()) / 2) as u16;
            screen.print(hx, y0 + h - 2, &hint, theme.dialog);
            cursor
        }
        Dialog::Find(f) => {
            let w = 50u16.min(sw.saturating_sub(4));
            let h = if f.with_replace { 11 } else { 9 };
            let x0 = (sw - w) / 2;
            let y0 = (sh.saturating_sub(h)) / 2;
            let title = if f.with_replace { "Replace" } else { "Find" };
            draw_frame(screen, theme, x0, y0, w, h, title);

            screen.print(x0 + 2, y0 + 1, "Find what:", theme.dialog);
            let qcur = f.query.draw(
                screen,
                x0 + 2,
                y0 + 2,
                w - 4,
                theme,
                f.focus == FindFocus::Query,
            );
            let mut y = y0 + 3;
            let mut rcur = None;
            if f.with_replace {
                screen.print(x0 + 2, y, "Replace with:", theme.dialog);
                rcur = f.replace.draw(
                    screen,
                    x0 + 2,
                    y + 1,
                    w - 4,
                    theme,
                    f.focus == FindFocus::Replace,
                );
                y += 2;
            }
            let case_style = if f.focus == FindFocus::Case {
                theme.dialog_button_focus
            } else {
                theme.dialog
            };
            let mark = if f.match_case { "×" } else { " " };
            screen.print(x0 + 2, y + 1, &format!("[{mark}] Match case"), case_style);

            let sel = if f.focus == FindFocus::Buttons {
                f.button
            } else {
                usize::MAX
            };
            let buttons: Vec<(String, char)> = f
                .buttons()
                .iter()
                .map(|(l, c)| (l.to_string(), *c))
                .collect();
            draw_buttons(screen, theme, y0 + h - 2, x0 + w / 2, &buttons, sel);

            match f.focus {
                FindFocus::Query => qcur,
                FindFocus::Replace => rcur,
                _ => None,
            }
        }
        Dialog::Table(t) => {
            let w = 34u16.min(sw.saturating_sub(4));
            let h = 8;
            let x0 = (sw - w) / 2;
            let y0 = (sh.saturating_sub(h)) / 2;
            draw_frame(screen, theme, x0, y0, w, h, "Insert Table");
            screen.print(x0 + 2, y0 + 2, "Columns:", theme.dialog);
            let ccur = t.cols.draw(screen, x0 + 12, y0 + 2, 4, theme, t.focus == 0);
            screen.print(x0 + 2, y0 + 4, "Rows:", theme.dialog);
            let rcur = t.rows.draw(screen, x0 + 12, y0 + 4, 4, theme, t.focus == 1);
            let hint = "Tab=Switch  Enter=OK  Esc=Cancel";
            let hx = x0 + 1 + ((w as usize - 2).saturating_sub(hint.chars().count()) / 2) as u16;
            screen.print(hx, y0 + h - 2, hint, theme.dialog);
            if t.focus == 0 { ccur } else { rcur }
        }
        Dialog::BoxChars(b) => {
            let cols = BOX_PALETTE[0].len() as u16;
            let w = (cols * 2 + 5).min(sw.saturating_sub(4));
            let h = BOX_PALETTE.len() as u16 + 6;
            let x0 = (sw - w) / 2;
            let y0 = (sh.saturating_sub(h)) / 2;
            draw_frame(screen, theme, x0, y0, w, h, "Box Characters");
            for (r, row) in BOX_PALETTE.iter().enumerate() {
                for (c, ch) in row.iter().enumerate() {
                    let style = if r == b.row && c == b.col {
                        theme.menu_sel
                    } else {
                        theme.dialog
                    };
                    screen.print(x0 + 3 + c as u16 * 2, y0 + 2 + r as u16, ch, style);
                }
            }
            let hint = "Enter=Insert  Esc=Close";
            let hx = x0 + 1 + ((w as usize - 2).saturating_sub(hint.chars().count()) / 2) as u16;
            screen.print(hx, y0 + h - 2, hint, theme.dialog);
            None
        }
    }
}
