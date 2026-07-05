use std::io;
use std::ops::Range;
use std::path::PathBuf;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::buffer::TextBuffer;
use crate::history::History;
use crate::term::input::{Action, Motion};
use crate::term::screen::Screen;
use crate::theme::{Theme, DOS_BLUE};
use crate::ui::chrome::{self, StatusInfo};

const TAB_STOP: usize = 4;

pub struct App {
    pub buffer: TextBuffer,
    pub history: History,
    /// Byte offset — the single source of truth for the caret in every view.
    pub cursor: usize,
    /// Selection anchor (byte offset); selection is anchor..cursor in either order.
    pub anchor: Option<usize>,
    /// Desired visual column for successive Up/Down moves.
    goal_col: Option<usize>,
    scroll_row: usize,
    scroll_col: usize,
    /// Text-area height from the last draw; used by PageUp/PageDown.
    view_rows: usize,
    pub modified: bool,
    pub path: Option<PathBuf>,
    crlf: bool,
    pub theme: &'static Theme,
    pub want_quit: bool,
    quit_confirm: bool,
    status_msg: Option<String>,
}

impl App {
    pub fn new(path: Option<PathBuf>) -> io::Result<Self> {
        let (text, crlf, status_msg) = match &path {
            Some(p) => match std::fs::read_to_string(p) {
                Ok(raw) => {
                    let crlf = raw.contains("\r\n");
                    (raw.replace("\r\n", "\n").replace('\r', "\n"), crlf, None)
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    (String::new(), cfg!(windows), Some("New file".to_string()))
                }
                Err(e) => return Err(e),
            },
            None => (String::new(), cfg!(windows), None),
        };
        Ok(App {
            buffer: TextBuffer::from_string(text),
            history: History::new(),
            cursor: 0,
            anchor: None,
            goal_col: None,
            scroll_row: 0,
            scroll_col: 0,
            view_rows: 1,
            modified: false,
            path,
            crlf,
            theme: &DOS_BLUE,
            want_quit: false,
            quit_confirm: false,
            status_msg,
        })
    }

    pub fn sel_range(&self) -> Option<Range<usize>> {
        let a = self.anchor?;
        if a == self.cursor {
            return None;
        }
        Some(a.min(self.cursor)..a.max(self.cursor))
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status_msg = Some(msg.into());
    }

    /// Single mutation path for user edits: replaces `range` with `text`,
    /// records history, and moves the cursor to the end of the insertion.
    fn apply_edit(&mut self, range: Range<usize>, text: &str) {
        let cursor_before = self.cursor;
        let new_cursor = range.start + text.len();
        let edit = self.buffer.replace(range, text);
        self.history.record(edit, cursor_before, new_cursor);
        self.cursor = new_cursor;
        self.anchor = None;
        self.goal_col = None;
        self.modified = true;
    }

    fn insert_text(&mut self, text: &str) {
        let range = self.sel_range().unwrap_or(self.cursor..self.cursor);
        if self.sel_range().is_some() {
            self.history.break_group(); // replacing a selection is its own undo step
        }
        self.apply_edit(range, text);
    }

    pub fn handle(&mut self, action: Action) {
        self.status_msg = None;
        if !matches!(action, Action::Quit) {
            self.quit_confirm = false;
        }
        match action {
            Action::None | Action::Resize(..) => {}
            Action::Insert(c) => {
                let mut s = [0u8; 4];
                self.insert_text(c.encode_utf8(&mut s));
            }
            Action::Enter => self.insert_text("\n"),
            Action::Tab => self.insert_text("\t"),
            Action::Backspace => {
                if let Some(sel) = self.sel_range() {
                    self.history.break_group();
                    self.apply_edit(sel.clone(), "");
                    self.cursor = sel.start;
                } else if self.cursor > 0 {
                    let start = self.buffer.prev_grapheme(self.cursor);
                    self.apply_edit(start..self.cursor, "");
                }
            }
            Action::Delete => {
                if let Some(sel) = self.sel_range() {
                    self.history.break_group();
                    self.apply_edit(sel.clone(), "");
                    self.cursor = sel.start;
                } else if self.cursor < self.buffer.len() {
                    let end = self.buffer.next_grapheme(self.cursor);
                    self.apply_edit(self.cursor..end, "");
                }
            }
            Action::Move { motion, select } => self.do_move(motion, select),
            Action::Undo => {
                if let Some(cursor) = self.history.undo(&mut self.buffer) {
                    self.cursor = cursor;
                    self.anchor = None;
                    self.goal_col = None;
                    self.modified = true;
                } else {
                    self.set_status("Nothing to undo");
                }
            }
            Action::Redo => {
                if let Some(cursor) = self.history.redo(&mut self.buffer) {
                    self.cursor = cursor;
                    self.anchor = None;
                    self.goal_col = None;
                    self.modified = true;
                } else {
                    self.set_status("Nothing to redo");
                }
            }
            Action::SelectAll => {
                self.anchor = Some(0);
                self.cursor = self.buffer.len();
                self.history.break_group();
            }
            Action::Escape => {
                self.anchor = None;
            }
            Action::Save => self.save(),
            Action::Quit => {
                if self.modified && !self.quit_confirm {
                    self.quit_confirm = true;
                    self.set_status("Unsaved changes! Ctrl+Q again to discard, Ctrl+S to save");
                } else {
                    self.want_quit = true;
                }
            }
            // wired up in later milestones
            Action::Cut | Action::Copy | Action::Paste => self.set_status("Clipboard: coming soon"),
            Action::Menu(_) => self.set_status("Menus: coming soon"),
            Action::ToggleView => self.set_status("Formatted view: coming soon"),
        }
    }

    fn do_move(&mut self, motion: Motion, select: bool) {
        self.history.break_group();
        let old_cursor = self.cursor;
        if select {
            if self.anchor.is_none() {
                self.anchor = Some(old_cursor);
            }
        } else {
            // plain Left/Right on an active selection collapses to its edge
            if let Some(sel) = self.sel_range() {
                match motion {
                    Motion::Left => {
                        self.cursor = sel.start;
                        self.anchor = None;
                        self.goal_col = None;
                        return;
                    }
                    Motion::Right => {
                        self.cursor = sel.end;
                        self.anchor = None;
                        self.goal_col = None;
                        return;
                    }
                    _ => {}
                }
            }
            self.anchor = None;
        }
        match motion {
            Motion::Left => {
                self.cursor = self.buffer.prev_grapheme(self.cursor);
                self.goal_col = None;
            }
            Motion::Right => {
                self.cursor = self.buffer.next_grapheme(self.cursor);
                self.goal_col = None;
            }
            Motion::WordLeft => {
                self.cursor = self.buffer.prev_word(self.cursor);
                self.goal_col = None;
            }
            Motion::WordRight => {
                self.cursor = self.buffer.next_word(self.cursor);
                self.goal_col = None;
            }
            Motion::Home => {
                let line = self.buffer.line_of(self.cursor);
                self.cursor = self.buffer.line_start(line);
                self.goal_col = None;
            }
            Motion::End => {
                let line = self.buffer.line_of(self.cursor);
                self.cursor = self.buffer.line_range(line).end;
                self.goal_col = None;
            }
            Motion::DocHome => {
                self.cursor = 0;
                self.goal_col = None;
            }
            Motion::DocEnd => {
                self.cursor = self.buffer.len();
                self.goal_col = None;
            }
            Motion::Up => self.move_vertical(-1),
            Motion::Down => self.move_vertical(1),
            Motion::PageUp => {
                let page = self.view_rows.max(1) as isize;
                self.scroll_row = self.scroll_row.saturating_sub(page as usize);
                self.move_vertical(-page);
            }
            Motion::PageDown => {
                let page = self.view_rows.max(1) as isize;
                self.scroll_row += page as usize;
                self.move_vertical(page);
            }
        }
    }

    fn move_vertical(&mut self, delta: isize) {
        let line = self.buffer.line_of(self.cursor);
        let vcol = self
            .goal_col
            .unwrap_or_else(|| visual_col(self.buffer.line(line), self.cursor - self.buffer.line_start(line)));
        let target = (line as isize + delta).clamp(0, self.buffer.line_count() as isize - 1) as usize;
        self.cursor = self.buffer.line_start(target)
            + offset_at_visual_col(self.buffer.line(target), vcol);
        self.goal_col = Some(vcol);
    }

    pub fn save(&mut self) {
        let Some(path) = self.path.clone() else {
            self.set_status("No file name — start as: mdperfect <file>");
            return;
        };
        let mut out = self.buffer.text().to_string();
        if self.crlf {
            out = out.replace('\n', "\r\n");
        }
        match std::fs::write(&path, out) {
            Ok(()) => {
                self.modified = false;
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                self.set_status(format!("Saved {}", name.unwrap_or_default()));
            }
            Err(e) => self.set_status(format!("Save failed: {e}")),
        }
    }

    fn ensure_visible(&mut self, view_cols: usize, view_rows: usize) {
        let line = self.buffer.line_of(self.cursor);
        let max_top = self.buffer.line_count().saturating_sub(view_rows);
        self.scroll_row = self.scroll_row.min(max_top);
        if line < self.scroll_row {
            self.scroll_row = line;
        } else if line >= self.scroll_row + view_rows {
            self.scroll_row = line + 1 - view_rows;
        }
        let vcol = visual_col(self.buffer.line(line), self.cursor - self.buffer.line_start(line));
        if vcol < self.scroll_col {
            self.scroll_col = vcol;
        } else if vcol >= self.scroll_col + view_cols {
            self.scroll_col = vcol + 1 - view_cols;
        }
    }

    pub fn draw(&mut self, screen: &mut Screen) {
        let (w, h) = screen.size();
        if w == 0 || h < 3 {
            return;
        }
        let view_rows = (h - 2) as usize;
        self.view_rows = view_rows;
        self.ensure_visible(w as usize, view_rows);

        chrome::draw_menubar(screen, self.theme, None);
        self.draw_text_area(screen, 1, w, view_rows);

        let line = self.buffer.line_of(self.cursor);
        let col = visual_col(self.buffer.line(line), self.cursor - self.buffer.line_start(line));
        chrome::draw_status(
            screen,
            self.theme,
            &StatusInfo {
                message: self.status_msg.as_deref(),
                line: line + 1,
                col: col + 1,
                modified: self.modified,
                view_label: "MARKUP",
            },
        );

        // hardware cursor placement
        let row = line as isize - self.scroll_row as isize;
        let x = col as isize - self.scroll_col as isize;
        if (0..view_rows as isize).contains(&row) && (0..w as isize).contains(&x) {
            screen.set_cursor(Some((x as u16, row as u16 + 1)));
        } else {
            screen.set_cursor(None);
        }
    }

    fn draw_text_area(&self, screen: &mut Screen, y0: u16, w: u16, rows: usize) {
        let sel = self.sel_range();
        for r in 0..rows {
            let y = y0 + r as u16;
            screen.fill(0, y, w, " ", self.theme.text);
            let li = self.scroll_row + r;
            if li >= self.buffer.line_count() {
                continue;
            }
            let range = self.buffer.line_range(li);
            let line = self.buffer.line(li);
            let mut vcol = 0usize;
            for (rel, g) in line.grapheme_indices(true) {
                let off = range.start + rel;
                let gw = if g == "\t" {
                    TAB_STOP - (vcol % TAB_STOP)
                } else {
                    g.width().max(1)
                };
                let start = vcol;
                vcol += gw;
                if vcol <= self.scroll_col {
                    continue;
                }
                if start >= self.scroll_col + w as usize {
                    break;
                }
                let selected = sel.as_ref().is_some_and(|s| s.contains(&off));
                let style = if selected { self.theme.selection } else { self.theme.text };
                if g == "\t" || start < self.scroll_col {
                    // tabs and left-clipped wide graphemes render as spaces
                    for v in start.max(self.scroll_col)..vcol.min(self.scroll_col + w as usize) {
                        screen.put((v - self.scroll_col) as u16, y, " ", style);
                    }
                } else {
                    screen.put((start - self.scroll_col) as u16, y, g, style);
                }
            }
            // show that a selection includes this line's newline
            if let Some(s) = &sel {
                if s.contains(&range.end) && range.end < self.buffer.len() {
                    let x = vcol as isize - self.scroll_col as isize;
                    if (0..w as isize).contains(&x) {
                        screen.put(x as u16, y, " ", self.theme.selection);
                    }
                }
            }
        }
    }
}

/// Visual column (cells) of byte `rel` within `line`, expanding tabs.
pub fn visual_col(line: &str, rel: usize) -> usize {
    let mut vcol = 0;
    for (i, g) in line.grapheme_indices(true) {
        if i >= rel {
            break;
        }
        vcol += if g == "\t" { TAB_STOP - (vcol % TAB_STOP) } else { g.width().max(1) };
    }
    vcol
}

/// Byte offset within `line` of the grapheme at (or spanning) visual column `target`.
pub fn offset_at_visual_col(line: &str, target: usize) -> usize {
    let mut vcol = 0;
    for (i, g) in line.grapheme_indices(true) {
        let gw = if g == "\t" { TAB_STOP - (vcol % TAB_STOP) } else { g.width().max(1) };
        if vcol + gw > target {
            return i;
        }
        vcol += gw;
    }
    line.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with(text: &str) -> App {
        let mut a = App::new(None).unwrap();
        a.buffer = TextBuffer::from_string(text.into());
        a
    }

    #[test]
    fn visual_col_expands_tabs() {
        assert_eq!(visual_col("\tx", 1), 4);
        assert_eq!(visual_col("ab\tx", 3), 4);
        assert_eq!(visual_col("日x", 3), 2); // wide char
        assert_eq!(offset_at_visual_col("\tx", 4), 1);
        assert_eq!(offset_at_visual_col("\tx", 2), 0); // inside the tab
        assert_eq!(offset_at_visual_col("ab", 99), 2);
    }

    #[test]
    fn typing_replaces_selection_in_one_undo_step() {
        let mut a = app_with("hello world");
        a.anchor = Some(0);
        a.cursor = 5;
        a.handle(Action::Insert('X'));
        assert_eq!(a.buffer.text(), "X world");
        assert_eq!(a.cursor, 1);
        a.handle(Action::Undo);
        assert_eq!(a.buffer.text(), "hello world");
    }

    #[test]
    fn shift_arrows_extend_then_collapse() {
        let mut a = app_with("abc");
        a.handle(Action::Move { motion: Motion::Right, select: true });
        a.handle(Action::Move { motion: Motion::Right, select: true });
        assert_eq!(a.sel_range(), Some(0..2));
        a.handle(Action::Move { motion: Motion::Left, select: false });
        assert_eq!(a.sel_range(), None);
        assert_eq!(a.cursor, 0);
    }

    #[test]
    fn vertical_move_keeps_goal_column() {
        let mut a = app_with("abcdef\nab\nabcdef");
        a.cursor = 4; // col 4 on line 0
        a.handle(Action::Move { motion: Motion::Down, select: false });
        assert_eq!(a.cursor, 9); // clamped to end of "ab"
        a.handle(Action::Move { motion: Motion::Down, select: false });
        assert_eq!(a.cursor, 14); // back at col 4 on line 2
    }

    #[test]
    fn quit_requires_confirm_when_modified() {
        let mut a = app_with("");
        a.handle(Action::Insert('x'));
        a.handle(Action::Quit);
        assert!(!a.want_quit);
        a.handle(Action::Quit);
        assert!(a.want_quit);
    }
}
