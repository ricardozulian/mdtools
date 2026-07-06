use std::io;
use std::ops::Range;
use std::path::PathBuf;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::buffer::TextBuffer;
use crate::config::{self, Config};
use crate::history::History;
use crate::md::highlight::{self, Hl};
use crate::term::input::{Action, Motion};
use crate::term::screen::{Screen, Style};
use crate::theme::{self, Theme, DOS_BLUE, TERMINAL_NATIVE};
use crate::ui::chrome::{self, StatusInfo};
use crate::ui::dialogs::{self, After, ConfirmDialog, ConfirmKind, Dialog, FileDialog, FileMode};
use crate::ui::menu::{self, Command, MenuState};
use crate::view::formatted::Formatted;
use crate::view::ViewMode;

const TAB_STOP: usize = 4;

pub enum Focus {
    Editor,
    Menu(MenuState),
    Dialog(Dialog),
}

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
    /// Text-area size from the last draw; used by paging and re-layout.
    view_rows: usize,
    view_cols: u16,
    pub modified: bool,
    pub path: Option<PathBuf>,
    crlf: bool,
    pub theme: &'static Theme,
    pub focus: Focus,
    pub want_quit: bool,
    status_msg: Option<String>,
    /// Markup-view highlight ranges, cached per buffer version.
    highlights: Vec<(Range<usize>, Hl)>,
    hl_version: u64,
    pub view: ViewMode,
    formatted: Formatted,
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
        let cfg = config::load();
        Ok(App {
            buffer: TextBuffer::from_string(text),
            history: History::new(),
            cursor: 0,
            anchor: None,
            goal_col: None,
            scroll_row: 0,
            scroll_col: 0,
            view_rows: 1,
            view_cols: 80,
            modified: false,
            path,
            crlf,
            theme: theme::by_name(cfg.theme.as_deref().unwrap_or("")),
            focus: Focus::Editor,
            want_quit: false,
            status_msg,
            highlights: Vec::new(),
            hl_version: u64::MAX,
            view: ViewMode::Markup,
            formatted: Formatted::new(),
        })
    }

    fn doc_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_string())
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

    // ------------------------------------------------------------ editing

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

    fn undo(&mut self) {
        if let Some(cursor) = self.history.undo(&mut self.buffer) {
            self.cursor = cursor;
            self.anchor = None;
            self.goal_col = None;
            self.modified = true;
        } else {
            self.set_status("Nothing to undo");
        }
    }

    fn redo(&mut self) {
        if let Some(cursor) = self.history.redo(&mut self.buffer) {
            self.cursor = cursor;
            self.anchor = None;
            self.goal_col = None;
            self.modified = true;
        } else {
            self.set_status("Nothing to redo");
        }
    }

    fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.buffer.len();
        self.history.break_group();
    }

    // ------------------------------------------------------------ input routing

    pub fn handle(&mut self, action: Action) {
        self.status_msg = None;
        let focus = std::mem::replace(&mut self.focus, Focus::Editor);
        match focus {
            Focus::Editor => self.handle_editor(action),
            Focus::Menu(ms) => self.handle_menu(ms, action),
            Focus::Dialog(d) => self.handle_dialog(d, action),
        }
    }

    fn handle_editor(&mut self, action: Action) {
        // M4: the formatted view is read-only; editing arrives in M5
        if self.view == ViewMode::Formatted
            && matches!(
                action,
                Action::Insert(_)
                    | Action::Enter
                    | Action::Tab
                    | Action::Backspace
                    | Action::Delete
            )
        {
            self.set_status("Formatted view is read-only for now — Ctrl+W switches to Markup");
            return;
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
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::SelectAll => self.select_all(),
            Action::Escape => self.anchor = None,
            Action::Save => self.execute(Command::Save),
            Action::Quit => self.execute(Command::Exit),
            Action::Menu(None) => self.focus = Focus::Menu(MenuState::new(0)),
            Action::Menu(Some(c)) => {
                if let Some(i) = menu::menu_by_hotkey(c) {
                    self.focus = Focus::Menu(MenuState::new(i));
                }
            }
            Action::Cut | Action::Copy | Action::Paste => {
                self.set_status("Clipboard: coming soon")
            }
            Action::ToggleView => self.execute(Command::ToggleView),
        }
    }

    fn handle_menu(&mut self, mut ms: MenuState, action: Action) {
        match action {
            Action::Escape | Action::Menu(None) => {} // close, focus back to editor
            Action::Move { motion: Motion::Left, .. } => {
                ms.switch_menu(-1);
                self.focus = Focus::Menu(ms);
            }
            Action::Move { motion: Motion::Right, .. } => {
                ms.switch_menu(1);
                self.focus = Focus::Menu(ms);
            }
            Action::Move { motion: Motion::Up, .. } => {
                ms.move_sel(-1);
                self.focus = Focus::Menu(ms);
            }
            Action::Move { motion: Motion::Down, .. } => {
                ms.move_sel(1);
                self.focus = Focus::Menu(ms);
            }
            Action::Enter => {
                if let Some(cmd) = ms.selected_cmd() {
                    self.execute(cmd);
                }
            }
            Action::Insert(c) => {
                if let Some(cmd) = ms.cmd_by_hotkey(c) {
                    self.execute(cmd);
                } else if let Some(i) = menu::menu_by_hotkey(c) {
                    self.focus = Focus::Menu(MenuState::new(i));
                } else {
                    self.focus = Focus::Menu(ms);
                }
            }
            Action::Menu(Some(c)) => {
                if let Some(i) = menu::menu_by_hotkey(c)
                    && i != ms.open
                {
                    self.focus = Focus::Menu(MenuState::new(i));
                }
                // same menu: toggle closed
            }
            _ => self.focus = Focus::Menu(ms), // ignore, stay open
        }
    }

    fn handle_dialog(&mut self, dialog: Dialog, action: Action) {
        match dialog {
            Dialog::About => match action {
                Action::Enter | Action::Escape | Action::Insert(_) => {}
                _ => self.focus = Focus::Dialog(Dialog::About),
            },
            Dialog::Confirm(c) => self.handle_confirm(c, action),
            Dialog::File(f) => self.handle_file_dialog(f, action),
        }
    }

    fn handle_confirm(&mut self, mut c: ConfirmDialog, action: Action) {
        let n = c.buttons.len();
        match action {
            Action::Escape => {
                // Esc = Cancel for discard; back to Save As for overwrite
                if let ConfirmKind::Overwrite { prev, .. } = c.kind {
                    self.focus = Focus::Dialog(Dialog::File(*prev));
                }
            }
            Action::Move { motion: Motion::Left | Motion::Up, .. } => {
                c.sel = (c.sel + n - 1) % n;
                self.focus = Focus::Dialog(Dialog::Confirm(c));
            }
            Action::Move { motion: Motion::Right | Motion::Down, .. } | Action::Tab => {
                c.sel = (c.sel + 1) % n;
                self.focus = Focus::Dialog(Dialog::Confirm(c));
            }
            Action::Insert(ch) => {
                let ch = ch.to_ascii_lowercase();
                match c.buttons.iter().position(|(_, h)| *h == ch) {
                    Some(i) => self.confirm_activate(c, i),
                    None => self.focus = Focus::Dialog(Dialog::Confirm(c)),
                }
            }
            Action::Enter => {
                let sel = c.sel;
                self.confirm_activate(c, sel);
            }
            _ => self.focus = Focus::Dialog(Dialog::Confirm(c)),
        }
    }

    fn confirm_activate(&mut self, c: ConfirmDialog, button: usize) {
        match c.kind {
            ConfirmKind::Discard { after } => match button {
                0 => self.save_then(after),
                1 => self.do_after(after),
                _ => {} // Cancel: dialog closes
            },
            ConfirmKind::Overwrite { path, after, prev } => match button {
                0 => self.write_to(path, after),
                _ => self.focus = Focus::Dialog(Dialog::File(*prev)),
            },
        }
    }

    fn handle_file_dialog(&mut self, mut f: FileDialog, action: Action) {
        match action {
            Action::Escape => {}
            Action::Tab => {
                f.focus_list = !f.focus_list;
                self.focus = Focus::Dialog(Dialog::File(f));
            }
            Action::Enter => {
                if f.focus_list {
                    if let Some((name, is_dir)) = f.entries.get(f.sel).cloned() {
                        if is_dir {
                            let target = f.dir.join(&name);
                            f.cd(&target);
                            self.focus = Focus::Dialog(Dialog::File(f));
                        } else {
                            f.input = dialogs::TextInput::new(name);
                            self.file_dialog_accept(f);
                        }
                    } else {
                        self.focus = Focus::Dialog(Dialog::File(f));
                    }
                } else {
                    self.file_dialog_accept(f);
                }
            }
            Action::Move { motion, .. } if f.focus_list => {
                let n = f.entries.len();
                if n > 0 {
                    f.sel = match motion {
                        Motion::Up => (f.sel + n - 1) % n,
                        Motion::Down => (f.sel + 1) % n,
                        Motion::PageUp => f.sel.saturating_sub(8),
                        Motion::PageDown => (f.sel + 8).min(n - 1),
                        Motion::Home | Motion::DocHome => 0,
                        Motion::End | Motion::DocEnd => n - 1,
                        _ => f.sel,
                    };
                    if let Some((name, is_dir)) = f.entries.get(f.sel)
                        && !is_dir
                    {
                        f.input = dialogs::TextInput::new(name.clone());
                    }
                }
                self.focus = Focus::Dialog(Dialog::File(f));
            }
            Action::Move { motion: Motion::Down, .. } => {
                f.focus_list = true;
                self.focus = Focus::Dialog(Dialog::File(f));
            }
            other => {
                f.input.handle(other);
                self.focus = Focus::Dialog(Dialog::File(f));
            }
        }
    }

    fn file_dialog_accept(&mut self, mut f: FileDialog) {
        if f.input.value.trim().is_empty() {
            f.error = Some("Enter a file name".into());
            self.focus = Focus::Dialog(Dialog::File(f));
            return;
        }
        let target = f.resolve();
        if target.is_dir() {
            f.cd(&target.clone());
            f.input = dialogs::TextInput::new("");
            self.focus = Focus::Dialog(Dialog::File(f));
            return;
        }
        match f.mode {
            FileMode::Open => {
                if target.exists() {
                    self.open_file(target);
                } else {
                    f.error = Some("File not found".into());
                    self.focus = Focus::Dialog(Dialog::File(f));
                }
            }
            FileMode::SaveAs => {
                let after = f.after;
                if target.exists() && Some(&target) != self.path.as_ref() {
                    self.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::overwrite(
                        target,
                        after,
                        Box::new(f),
                    )));
                } else {
                    self.write_to(target, after);
                }
            }
        }
    }

    // ------------------------------------------------------------ commands

    pub fn execute(&mut self, cmd: Command) {
        match cmd {
            Command::New => {
                if self.modified {
                    self.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::discard(
                        &self.doc_name(),
                        After::New,
                    )));
                } else {
                    self.new_file();
                }
            }
            Command::Open => {
                if self.modified {
                    self.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::discard(
                        &self.doc_name(),
                        After::ShowOpen,
                    )));
                } else {
                    self.show_open();
                }
            }
            Command::Save => {
                if self.path.is_some() {
                    self.save();
                } else {
                    self.show_save_as(After::None);
                }
            }
            Command::SaveAs => self.show_save_as(After::None),
            Command::Exit => {
                if self.modified {
                    self.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::discard(
                        &self.doc_name(),
                        After::Exit,
                    )));
                } else {
                    self.want_quit = true;
                }
            }
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::SelectAll => self.select_all(),
            Command::Cut | Command::Copy | Command::Paste => {
                self.set_status("Clipboard: coming soon")
            }
            Command::ToggleView => {
                self.view = match self.view {
                    ViewMode::Markup => ViewMode::Formatted,
                    ViewMode::Formatted => ViewMode::Markup,
                };
                self.history.break_group();
                self.goal_col = None;
            }
            Command::ThemeToggle => {
                self.theme = if self.theme.name == DOS_BLUE.name { &TERMINAL_NATIVE } else { &DOS_BLUE };
                config::save(&Config { theme: Some(self.theme.name.to_string()) });
                self.set_status(format!("Theme: {}", self.theme.name));
            }
            Command::About => self.focus = Focus::Dialog(Dialog::About),
        }
    }

    fn do_after(&mut self, after: After) {
        match after {
            After::None => {}
            After::New => self.new_file(),
            After::ShowOpen => self.show_open(),
            After::Exit => self.want_quit = true,
        }
    }

    fn start_dir(&self) -> PathBuf {
        self.path
            .as_ref()
            .and_then(|p| p.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_path_buf())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn show_open(&mut self) {
        self.focus =
            Focus::Dialog(Dialog::File(FileDialog::new(FileMode::Open, self.start_dir(), "", After::None)));
    }

    fn show_save_as(&mut self, after: After) {
        let name = self.doc_name();
        let suggested = if self.path.is_some() { name.as_str() } else { "" };
        self.focus = Focus::Dialog(Dialog::File(FileDialog::new(
            FileMode::SaveAs,
            self.start_dir(),
            suggested,
            after,
        )));
    }

    fn new_file(&mut self) {
        self.buffer = TextBuffer::new();
        self.history = History::new();
        self.cursor = 0;
        self.anchor = None;
        self.goal_col = None;
        self.scroll_row = 0;
        self.scroll_col = 0;
        self.modified = false;
        self.path = None;
        self.crlf = cfg!(windows);
        self.hl_version = u64::MAX; // fresh buffer: invalidate highlight cache
        self.set_status("New file");
    }

    fn open_file(&mut self, path: PathBuf) {
        match std::fs::read_to_string(&path) {
            Ok(raw) => {
                self.crlf = raw.contains("\r\n");
                self.buffer = TextBuffer::from_string(raw.replace("\r\n", "\n").replace('\r', "\n"));
                self.history = History::new();
                self.cursor = 0;
                self.anchor = None;
                self.goal_col = None;
                self.scroll_row = 0;
                self.scroll_col = 0;
                self.modified = false;
                self.path = Some(path);
                self.hl_version = u64::MAX; // fresh buffer: invalidate highlight cache
                self.set_status(format!("Opened {}", self.doc_name()));
            }
            Err(e) => self.set_status(format!("Open failed: {e}")),
        }
    }

    pub fn save(&mut self) {
        if let Some(path) = self.path.clone() {
            self.write_to(path, After::None);
        } else {
            self.show_save_as(After::None);
        }
    }

    /// Save the buffer to `path`; on success adopt the path and continue `after`.
    fn write_to(&mut self, path: PathBuf, after: After) {
        let mut out = self.buffer.text().to_string();
        if self.crlf {
            out = out.replace('\n', "\r\n");
        }
        match std::fs::write(&path, out) {
            Ok(()) => {
                self.path = Some(path);
                self.modified = false;
                self.set_status(format!("Saved {}", self.doc_name()));
                self.do_after(after);
            }
            Err(e) => self.set_status(format!("Save failed: {e}")),
        }
    }

    /// "Save" chosen from an unsaved-changes prompt: save (asking for a
    /// name if needed), then continue with `after`.
    fn save_then(&mut self, after: After) {
        if let Some(path) = self.path.clone() {
            self.write_to(path, after);
        } else {
            self.show_save_as(after);
        }
    }

    // ------------------------------------------------------------ movement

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
        if self.view == ViewMode::Formatted {
            self.move_formatted(motion);
            return;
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

    /// Caret movement in the formatted view: row/column based on the
    /// layout, stepping only through reachable (visible) positions.
    fn move_formatted(&mut self, motion: Motion) {
        self.formatted.ensure(&self.buffer, self.view_cols);
        let src_len = self.buffer.len();
        match motion {
            Motion::Left => {
                self.cursor = self.formatted.prev_caret(&self.buffer, self.cursor);
                self.goal_col = None;
            }
            Motion::Right => {
                self.cursor = self.formatted.next_caret(&self.buffer, self.cursor);
                self.goal_col = None;
            }
            Motion::WordLeft => {
                let target = self.buffer.prev_word(self.cursor);
                let snapped = self.formatted.snap(&self.buffer, target);
                self.cursor = if snapped < self.cursor {
                    snapped
                } else {
                    self.formatted.prev_caret(&self.buffer, self.cursor)
                };
                self.goal_col = None;
            }
            Motion::WordRight => {
                let target = self.buffer.next_word(self.cursor);
                let snapped = self.formatted.snap(&self.buffer, target);
                self.cursor = if snapped > self.cursor {
                    snapped
                } else {
                    self.formatted.next_caret(&self.buffer, self.cursor)
                };
                self.goal_col = None;
            }
            Motion::Home => {
                let (row, _) = self.formatted.visual_of(self.buffer.text(), self.cursor);
                self.cursor = self.formatted.offset_at(self.buffer.text(), row, 0);
                self.goal_col = None;
            }
            Motion::End => {
                let (row, _) = self.formatted.visual_of(self.buffer.text(), self.cursor);
                self.cursor = self.formatted.offset_at(self.buffer.text(), row, u16::MAX);
                self.goal_col = None;
            }
            Motion::DocHome => {
                self.cursor = self.formatted.snap(&self.buffer, 0);
                self.goal_col = None;
            }
            Motion::DocEnd => {
                self.cursor = self.formatted.snap(&self.buffer, src_len);
                self.goal_col = None;
            }
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                let (row, col) = self.formatted.visual_of(self.buffer.text(), self.cursor);
                let goal = self.goal_col.unwrap_or(col as usize);
                let delta: isize = match motion {
                    Motion::Up => -1,
                    Motion::Down => 1,
                    Motion::PageUp => -(self.view_rows.max(1) as isize),
                    _ => self.view_rows.max(1) as isize,
                };
                if matches!(motion, Motion::PageUp) {
                    self.formatted.scroll = self.formatted.scroll.saturating_sub(delta.unsigned_abs());
                } else if matches!(motion, Motion::PageDown) {
                    self.formatted.scroll += delta as usize;
                }
                let max_row = self.formatted.line_count().saturating_sub(1) as isize;
                let target = (row as isize + delta).clamp(0, max_row) as usize;
                self.cursor = self.formatted.offset_at(self.buffer.text(), target, goal as u16);
                self.goal_col = Some(goal);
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

    // ------------------------------------------------------------ drawing

    pub fn draw(&mut self, screen: &mut Screen) {
        let (w, h) = screen.size();
        if w == 0 || h < 3 {
            return;
        }
        let view_rows = (h - 2) as usize;
        self.view_rows = view_rows;
        self.view_cols = w;

        let open_menu = match &self.focus {
            Focus::Menu(ms) => Some(ms.open),
            _ => None,
        };
        chrome::draw_menubar(screen, self.theme, open_menu);

        // editor caret screen position (None when scrolled out of view)
        let caret = match self.view {
            ViewMode::Markup => {
                self.ensure_visible(w as usize, view_rows);
                if self.hl_version != self.buffer.version() {
                    self.highlights = highlight::highlights(self.buffer.text());
                    self.hl_version = self.buffer.version();
                }
                self.draw_text_area(screen, 1, w, view_rows);
                let line = self.buffer.line_of(self.cursor);
                let col =
                    visual_col(self.buffer.line(line), self.cursor - self.buffer.line_start(line));
                let row = line as isize - self.scroll_row as isize;
                let x = col as isize - self.scroll_col as isize;
                ((0..view_rows as isize).contains(&row) && (0..w as isize).contains(&x))
                    .then(|| (x as u16, row as u16 + 1))
            }
            ViewMode::Formatted => {
                self.formatted.ensure(&self.buffer, w);
                self.formatted.ensure_visible(self.buffer.text(), self.cursor, view_rows);
                self.formatted.draw(
                    screen,
                    self.theme,
                    self.buffer.text(),
                    self.sel_range(),
                    1,
                    view_rows,
                );
                let (row, col) = self.formatted.visual_of(self.buffer.text(), self.cursor);
                let vrow = row as isize - self.formatted.scroll as isize;
                ((0..view_rows as isize).contains(&vrow) && col < w)
                    .then(|| (col, vrow as u16 + 1))
            }
        };

        let line = self.buffer.line_of(self.cursor);
        let col = visual_col(self.buffer.line(line), self.cursor - self.buffer.line_start(line));
        let menu_hint = "Arrows=Navigate  Enter=Select  Esc=Close";
        let message = match &self.focus {
            Focus::Menu(_) => Some(menu_hint),
            _ => self.status_msg.as_deref(),
        };
        chrome::draw_status(
            screen,
            self.theme,
            &StatusInfo {
                message,
                line: line + 1,
                col: col + 1,
                modified: self.modified,
                view_label: match self.view {
                    ViewMode::Markup => "MARKUP",
                    ViewMode::Formatted => "FORMATTED",
                },
            },
        );

        // hardware cursor: editor caret, dialog field caret, or hidden
        match &mut self.focus {
            Focus::Editor => screen.set_cursor(caret),
            Focus::Menu(ms) => {
                let theme = self.theme;
                menu::draw_dropdown(screen, theme, ms, theme.name);
                screen.set_cursor(None);
            }
            Focus::Dialog(d) => {
                let cursor = dialogs::draw(screen, self.theme, d);
                screen.set_cursor(cursor);
            }
        }
    }

    /// Per-byte styles for one markup-view line: base text style with
    /// highlight ranges applied in event order (inner spans refine outer).
    fn line_styles(&self, range: &Range<usize>) -> Vec<Style> {
        let mut styles = vec![self.theme.text; range.len()];
        for (r, hl) in &self.highlights {
            let start = r.start.max(range.start);
            let end = r.end.min(range.end);
            if start >= end {
                continue;
            }
            let over = hl_style(self.theme, *hl);
            for s in &mut styles[start - range.start..end - range.start] {
                // keep colors of the refining span, accumulate attributes
                *s = Style { fg: over.fg, bg: over.bg, attrs: s.attrs | over.attrs };
            }
        }
        styles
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
            let styles = self.line_styles(&range);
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
                let style = if selected { self.theme.selection } else { styles[rel] };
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
            if let Some(s) = &sel
                && s.contains(&range.end)
                && range.end < self.buffer.len()
            {
                let x = vcol as isize - self.scroll_col as isize;
                if (0..w as isize).contains(&x) {
                    screen.put(x as u16, y, " ", self.theme.selection);
                }
            }
        }
    }
}

fn hl_style(theme: &Theme, hl: Hl) -> Style {
    match hl {
        Hl::Heading => theme.md.heading,
        Hl::Bold => theme.md.bold,
        Hl::Italic => theme.md.italic,
        Hl::Strike => theme.md.strike,
        Hl::CodeSpan => theme.md.code,
        Hl::CodeBlock => theme.md.code_block,
        Hl::Link => theme.md.link,
        Hl::ListMarker => theme.md.marker,
        Hl::QuoteMarker => theme.md.quote,
        Hl::Table => theme.md.table,
        Hl::Rule => theme.md.rule,
        Hl::Html => theme.md.html,
        Hl::Meta => theme.md.meta,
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
    fn quit_with_unsaved_changes_shows_confirm_dialog() {
        let mut a = app_with("");
        a.handle(Action::Insert('x'));
        a.handle(Action::Quit);
        assert!(!a.want_quit);
        assert!(matches!(a.focus, Focus::Dialog(Dialog::Confirm(_))));
        // move to "Discard", activate
        a.handle(Action::Move { motion: Motion::Right, select: false });
        a.handle(Action::Enter);
        assert!(a.want_quit);
    }

    #[test]
    fn quit_confirm_cancel_returns_to_editor() {
        let mut a = app_with("");
        a.handle(Action::Insert('x'));
        a.handle(Action::Quit);
        a.handle(Action::Escape);
        assert!(!a.want_quit);
        assert!(matches!(a.focus, Focus::Editor));
        assert_eq!(a.buffer.text(), "x");
    }

    #[test]
    fn menu_opens_navigates_and_executes() {
        let mut a = app_with("abc");
        a.handle(Action::Menu(Some('e'))); // Edit menu
        assert!(matches!(a.focus, Focus::Menu(_)));
        a.handle(Action::Insert('l')); // Select All hotkey
        assert!(matches!(a.focus, Focus::Editor));
        assert_eq!(a.sel_range(), Some(0..3));
    }

    #[test]
    fn f10_menu_esc_closes() {
        let mut a = app_with("");
        a.handle(Action::Menu(None));
        assert!(matches!(a.focus, Focus::Menu(_)));
        a.handle(Action::Escape);
        assert!(matches!(a.focus, Focus::Editor));
    }

    #[test]
    fn new_command_on_clean_buffer_resets() {
        let mut a = app_with("abc");
        a.execute(Command::New);
        assert_eq!(a.buffer.text(), "");
        assert!(a.path.is_none());
    }
}
