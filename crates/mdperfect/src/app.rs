//! Editor orchestration, commands, persistence, movement, and rendering.
//!
//! [`App`] is the mutation router for the application. Both source and
//! formatted views ultimately edit the same [`TextBuffer`], and all recorded
//! document changes pass through `apply_edit` so undo history stays coherent.

use std::io;
use std::ops::Range;
use std::path::PathBuf;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::buffer::TextBuffer;
use crate::clipboard::Clipboard;
use crate::config::{self, Config};
use crate::find;
use crate::history::History;
use crate::md::highlight::{self, Hl};
use crate::md::parse::BlockKind;
use crate::term::input::{Action, Motion};
use crate::term::screen::{Screen, Style};
use crate::theme::{self, DOS_BLUE, TERMINAL_NATIVE, Theme};
use crate::ui::chrome::{self, StatusInfo};
use crate::ui::dialogs::{
    self, After, BoxCharsDialog, ConfirmDialog, ConfirmKind, Dialog, FileDialog, FileMode,
    FindDialog, FindFocus, TableDialog,
};
use crate::ui::menu::{self, Command, DropdownHit, MenuCtx, MenuState};
use crate::view::ViewMode;
use crate::view::formatted::{Formatted, FormattedDraw};

const TAB_STOP: usize = 4;

/// Current input-routing destination.
pub enum Focus {
    /// Main document editor.
    Editor,
    /// Open menu bar/dropdown.
    Menu(MenuState),
    /// Active modal dialog.
    Dialog(Dialog),
}

/// Complete mutable application state.
pub struct App {
    /// Canonical LF-normalized Markdown source.
    pub buffer: TextBuffer,
    /// Undo/redo history over source mutations.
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
    /// Whether the document differs from its last successful load/save.
    pub modified: bool,
    /// Current document path, or `None` for an untitled document.
    pub path: Option<PathBuf>,
    crlf: bool,
    /// Active color palette.
    pub theme: &'static Theme,
    /// Current input-routing destination.
    pub focus: Focus,
    /// Set after a confirmed quit request.
    pub want_quit: bool,
    status_msg: Option<String>,
    /// Markup-view highlight ranges, cached per buffer version.
    highlights: Vec<(Range<usize>, Hl)>,
    hl_version: u64,
    /// Active raw or formatted document view.
    pub view: ViewMode,
    formatted: Formatted,
    clipboard: Clipboard,
    /// Most recent search query and case-sensitivity setting.
    pub last_search: Option<(String, bool)>,
    last_replace: String,
    /// False right after wheel scrolling so the viewport doesn't snap
    /// back to the caret on the next draw.
    follow_cursor: bool,
}

impl App {
    /// Creates an editor and optionally opens a UTF-8 text file.
    ///
    /// CRLF and lone-CR endings are normalized to LF in memory. A read error
    /// other than a missing path is returned without entering terminal mode.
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
            clipboard: Clipboard::new(),
            last_search: None,
            last_replace: String::new(),
            follow_cursor: true,
        })
    }

    fn doc_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_string())
    }

    /// Returns the non-empty selection as an ordered source-byte range.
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

    /// Routes one semantic input action through the active focus state.
    pub fn handle(&mut self, action: Action) {
        self.status_msg = None;
        self.follow_cursor =
            !matches!(action, Action::Wheel(_) | Action::None | Action::Resize(..));
        let focus = std::mem::replace(&mut self.focus, Focus::Editor);
        match focus {
            Focus::Editor => self.handle_editor(action),
            Focus::Menu(ms) => self.handle_menu(ms, action),
            Focus::Dialog(d) => self.handle_dialog(d, action),
        }
    }

    fn handle_editor(&mut self, action: Action) {
        // formatted-view editing has its own rules (concealed syntax,
        // list continuation, read-only regions)
        if self.view == ViewMode::Formatted {
            match action {
                Action::Insert(c) => {
                    let mut s = [0u8; 4];
                    self.formatted_insert(c.encode_utf8(&mut s).to_string());
                    return;
                }
                Action::Enter => {
                    self.formatted_enter();
                    return;
                }
                Action::Tab => {
                    self.formatted_tab();
                    return;
                }
                Action::Backspace => {
                    self.formatted_backspace();
                    return;
                }
                Action::Delete => {
                    self.formatted_delete();
                    return;
                }
                _ => {}
            }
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
            Action::Cut => self.do_cut(),
            Action::Copy => self.do_copy(),
            Action::Paste => self.do_paste(),
            Action::Find => self.execute(Command::Find),
            Action::ReplaceDlg => self.execute(Command::Replace),
            Action::FindNext => self.execute(Command::FindNext),
            Action::Bold => self.execute(Command::Bold),
            Action::Italic => self.execute(Command::Italic),
            Action::ToggleView => self.execute(Command::ToggleView),
            Action::Click { x, y, select } => self.editor_click(x, y, select),
            Action::Drag { x, y } => self.editor_drag(x, y),
            Action::Wheel(d) => self.wheel(d),
        }
    }

    // ------------------------------------------------------------ mouse

    /// Buffer offset under a screen cell in the text area.
    fn offset_at_screen(&mut self, x: u16, y: u16) -> usize {
        let row = y.saturating_sub(1) as usize;
        match self.view {
            ViewMode::Markup => {
                let line = (self.scroll_row + row).min(self.buffer.line_count() - 1);
                self.buffer.line_start(line)
                    + offset_at_visual_col(self.buffer.line(line), self.scroll_col + x as usize)
            }
            ViewMode::Formatted => {
                self.formatted.ensure(&self.buffer, self.view_cols);
                self.formatted
                    .offset_at(self.buffer.text(), self.formatted.scroll + row, x)
            }
        }
    }

    fn editor_click(&mut self, x: u16, y: u16, select: bool) {
        if y == 0 {
            if let Some(i) = menu::title_at(x) {
                self.focus = Focus::Menu(MenuState::new(i));
            }
            return;
        }
        if y as usize > self.view_rows {
            return; // status bar
        }
        self.history.break_group();
        let old = self.cursor;
        let offset = self.offset_at_screen(x, y);
        if select {
            if self.anchor.is_none() {
                self.anchor = Some(old);
            }
        } else {
            // seed the anchor so a following drag extends from here
            self.anchor = Some(offset);
        }
        self.cursor = offset;
        self.goal_col = None;
    }

    fn editor_drag(&mut self, x: u16, y: u16) {
        if y == 0 || y as usize > self.view_rows {
            return;
        }
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = self.offset_at_screen(x, y);
        self.goal_col = None;
    }

    fn wheel(&mut self, delta: i16) {
        match self.view {
            ViewMode::Markup => {
                let max = self.buffer.line_count().saturating_sub(1);
                self.scroll_row =
                    (self.scroll_row as isize + delta as isize).clamp(0, max as isize) as usize;
            }
            ViewMode::Formatted => {
                self.formatted.ensure(&self.buffer, self.view_cols);
                let max = self.formatted.line_count().saturating_sub(1);
                self.formatted.scroll = (self.formatted.scroll as isize + delta as isize)
                    .clamp(0, max as isize) as usize;
            }
        }
    }

    // ------------------------------------------------------------ clipboard

    /// The selection as the user sees it: raw source in markup view,
    /// clean display text in formatted view.
    fn selection_text(&mut self, sel: &Range<usize>) -> String {
        match self.view {
            ViewMode::Markup => self.buffer.text()[sel.clone()].to_string(),
            ViewMode::Formatted => self.formatted_clean_text(sel),
        }
    }

    fn formatted_clean_text(&mut self, sel: &Range<usize>) -> String {
        use crate::md::parse::SpanText;
        self.formatted.ensure(&self.buffer, self.view_cols);
        let src = self.buffer.text();
        let mut out = String::new();
        let mut first = true;
        for b in &self.formatted.blocks {
            let hits = b.range.start < sel.end && sel.start < b.range.end;
            if !hits {
                continue;
            }
            if !first {
                out.push('\n');
            }
            first = false;
            if let Some(l) = &b.list
                && l.first
                && sel.start <= b.range.start
            {
                out.push_str(&l.display_marker());
            }
            if let BlockKind::Table { head, rows, .. } = &b.kind {
                // only the selected portion of each cell; unselected cells
                // and rows drop out entirely — copy what you see selected
                let cell_in_sel = |cell: &[crate::md::parse::Span]| -> String {
                    let mut text = String::new();
                    for span in cell {
                        match &span.text {
                            SpanText::Verbatim => {
                                let s0 = span.range.start.max(sel.start);
                                let e0 = span.range.end.min(sel.end);
                                if s0 < e0 {
                                    text.push_str(&src[s0..e0]);
                                }
                            }
                            SpanText::Synthetic(t) => {
                                if sel.contains(&span.range.start) {
                                    text.push_str(t);
                                }
                            }
                            SpanText::LineBreak => {}
                        }
                    }
                    text
                };
                let mut lines: Vec<String> = Vec::new();
                for row in std::iter::once(head).chain(rows.iter()) {
                    let cells: Vec<String> = row
                        .iter()
                        .map(|c| cell_in_sel(c))
                        .filter(|c| !c.is_empty())
                        .collect();
                    if !cells.is_empty() {
                        lines.push(cells.join("\t"));
                    }
                }
                out.push_str(&lines.join("\n"));
                continue;
            }
            for span in &b.spans {
                match &span.text {
                    SpanText::Verbatim => {
                        let start = span.range.start.max(sel.start);
                        let end = span.range.end.min(sel.end);
                        if start < end {
                            out.push_str(&src[start..end]);
                        }
                    }
                    SpanText::Synthetic(s) => {
                        if sel.contains(&span.range.start) {
                            out.push_str(s);
                        }
                    }
                    SpanText::LineBreak => {
                        if sel.contains(&span.range.start) {
                            out.push('\n');
                        }
                    }
                }
            }
        }
        out
    }

    fn do_copy(&mut self) {
        let Some(sel) = self.sel_range() else {
            self.set_status("Nothing selected");
            return;
        };
        let text = self.selection_text(&sel);
        match self.clipboard.set(&text) {
            Ok(()) => self.set_status("Copied to clipboard"),
            Err(e) => self.set_status(format!("Copy failed: {e}")),
        }
    }

    fn do_cut(&mut self) {
        let Some(sel) = self.sel_range() else {
            self.set_status("Nothing selected");
            return;
        };
        if self.view == ViewMode::Formatted {
            self.formatted.ensure(&self.buffer, self.view_cols);
            if !self.fmt_sel_editable(&sel) {
                self.fmt_hint();
                return;
            }
        }
        let text = self.selection_text(&sel);
        match self.clipboard.set(&text) {
            Ok(()) => {
                self.history.break_group();
                self.apply_edit(sel, "");
                self.set_status("Cut to clipboard");
            }
            Err(e) => self.set_status(format!("Cut failed: {e}")),
        }
    }

    fn do_paste(&mut self) {
        match self.clipboard.get() {
            Some(t) => {
                let t = t.replace("\r\n", "\n").replace('\r', "\n");
                match self.view {
                    ViewMode::Markup => self.insert_text(&t),
                    ViewMode::Formatted => self.formatted_insert(t),
                }
            }
            None => self.set_status("Clipboard is empty or unavailable"),
        }
    }

    // ------------------------------------------------------------ find/replace

    /// A Find/Replace dialog seeded with the current selection (when it is
    /// a short single line) or the remembered query/replacement/case.
    fn find_dialog_prefilled(&mut self, with_replace: bool) -> FindDialog {
        let sel_text = self
            .sel_range()
            .map(|s| self.buffer.text()[s].to_string())
            .filter(|t| !t.is_empty() && !t.contains('\n') && t.chars().count() <= 100);
        let remembered_case = self.last_search.as_ref().map(|(_, c)| *c).unwrap_or(false);
        let (query, case) = match sel_text {
            Some(t) => (t, remembered_case),
            None => self.last_search.clone().unwrap_or_default(),
        };
        let mut dlg = FindDialog::new(with_replace, &query);
        dlg.match_case = case;
        dlg.replace = dialogs::TextInput::new(self.last_replace.clone());
        dlg
    }

    /// Select the next match after the caret/selection; true when found.
    fn do_find(&mut self, query: &str, match_case: bool) -> bool {
        let from = match self.sel_range() {
            Some(s) => self.buffer.next_grapheme(s.start),
            None => self.cursor,
        };
        match find::find_next(self.buffer.text(), query, from, match_case) {
            Some(r) => {
                self.anchor = Some(r.start);
                self.cursor = r.end;
                self.history.break_group();
                true
            }
            None => {
                self.set_status(format!("\"{query}\" not found"));
                false
            }
        }
    }

    fn selection_matches(&self, query: &str, match_case: bool) -> bool {
        let Some(sel) = self.sel_range() else {
            return false;
        };
        let text = &self.buffer.text()[sel];
        if match_case {
            text == query
        } else {
            text.chars().count() == query.chars().count()
                && text
                    .chars()
                    .zip(query.chars())
                    .all(|(a, b)| a == b || a.to_lowercase().eq(b.to_lowercase()))
        }
    }

    fn find_activate(&mut self, mut f: FindDialog, button: usize) {
        let query = f.query.value.clone();
        let replacement = f.replace.value.clone();
        let match_case = f.match_case;
        if query.is_empty() {
            f.focus = FindFocus::Query;
            self.focus = Focus::Dialog(Dialog::Find(f));
            return;
        }
        self.last_search = Some((query.clone(), match_case));
        if f.with_replace {
            self.last_replace = replacement.clone();
        }
        match button {
            0 => {
                let found = self.do_find(&query, match_case);
                if f.with_replace || !found {
                    self.focus = Focus::Dialog(Dialog::Find(f));
                }
            }
            1 => {
                if self.selection_matches(&query, match_case) {
                    let sel = self.sel_range().unwrap();
                    self.history.break_group();
                    self.apply_edit(sel, &replacement);
                }
                self.do_find(&query, match_case);
                self.focus = Focus::Dialog(Dialog::Find(f));
            }
            2 => {
                let mut count = 0usize;
                let mut pos = 0usize;
                while let Some(r) = find::find_next(self.buffer.text(), &query, pos, match_case) {
                    if r.start < pos {
                        break; // wrapped around
                    }
                    self.history.break_group();
                    self.apply_edit(r.clone(), &replacement);
                    pos = r.start + replacement.len();
                    count += 1;
                }
                self.set_status(format!("Replaced {count} occurrence(s)"));
                self.focus = Focus::Dialog(Dialog::Find(f));
            }
            _ => {}
        }
    }

    fn handle_menu(&mut self, mut ms: MenuState, action: Action) {
        match action {
            Action::Escape | Action::Menu(None) => {} // close, focus back to editor
            Action::Move {
                motion: Motion::Left,
                ..
            } => {
                ms.switch_menu(-1);
                self.focus = Focus::Menu(ms);
            }
            Action::Move {
                motion: Motion::Right,
                ..
            } => {
                ms.switch_menu(1);
                self.focus = Focus::Menu(ms);
            }
            Action::Move {
                motion: Motion::Up, ..
            } => {
                ms.move_sel(-1);
                self.focus = Focus::Menu(ms);
            }
            Action::Move {
                motion: Motion::Down,
                ..
            } => {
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
            Action::Click { x, y, .. } => {
                if y == 0 {
                    match menu::title_at(x) {
                        Some(i) if i != ms.open => self.focus = Focus::Menu(MenuState::new(i)),
                        _ => {} // same title or empty bar: close
                    }
                    return;
                }
                let ctx = MenuCtx {
                    theme_name: self.theme.name,
                    line_ending: self.line_ending_label(),
                };
                match menu::dropdown_hit(&ms, &ctx, x, y) {
                    DropdownHit::Item(i) => {
                        ms.sel = i;
                        if let Some(cmd) = ms.selected_cmd() {
                            self.execute(cmd);
                        }
                    }
                    DropdownHit::Inside => self.focus = Focus::Menu(ms),
                    DropdownHit::Outside => {} // click away closes
                }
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
            Dialog::Find(f) => self.handle_find_dialog(f, action),
            Dialog::Table(t) => self.handle_table_dialog(t, action),
            Dialog::BoxChars(b) => self.handle_box_dialog(b, action),
        }
    }

    fn handle_table_dialog(&mut self, mut t: TableDialog, action: Action) {
        match action {
            Action::Escape => {}
            Action::Tab
            | Action::Move {
                motion: Motion::Up | Motion::Down,
                ..
            } => {
                t.focus ^= 1;
                self.focus = Focus::Dialog(Dialog::Table(t));
            }
            Action::Enter => match t.dims() {
                Some((cols, rows)) => self.insert_paragraph(&table_snippet(cols, rows), 0),
                None => {
                    self.set_status("Columns 1-12, rows 1-99");
                    self.focus = Focus::Dialog(Dialog::Table(t));
                }
            },
            other => {
                let field = if t.focus == 0 {
                    &mut t.cols
                } else {
                    &mut t.rows
                };
                field.handle(other);
                self.focus = Focus::Dialog(Dialog::Table(t));
            }
        }
    }

    fn handle_box_dialog(&mut self, mut b: BoxCharsDialog, action: Action) {
        match action {
            Action::Escape => {}
            Action::Move { motion, .. } => {
                match motion {
                    Motion::Left => b.nav(0, -1),
                    Motion::Right => b.nav(0, 1),
                    Motion::Up => b.nav(-1, 0),
                    Motion::Down => b.nav(1, 0),
                    _ => {}
                }
                self.focus = Focus::Dialog(Dialog::BoxChars(b));
            }
            Action::Enter => {
                // insert and stay open so runs of line art are easy to draw
                if !self.fmt_edit_blocked() {
                    let ch = b.selected();
                    let at = self.cursor;
                    self.apply_edit(at..at, ch);
                }
                self.focus = Focus::Dialog(Dialog::BoxChars(b));
            }
            _ => self.focus = Focus::Dialog(Dialog::BoxChars(b)),
        }
    }

    fn handle_find_dialog(&mut self, mut f: FindDialog, action: Action) {
        match action {
            Action::Escape => {}
            Action::Tab => {
                f.cycle_focus(false);
                self.focus = Focus::Dialog(Dialog::Find(f));
            }
            Action::Move {
                motion: Motion::Up, ..
            } => {
                f.cycle_focus(true);
                self.focus = Focus::Dialog(Dialog::Find(f));
            }
            Action::Move {
                motion: Motion::Down,
                ..
            } => {
                f.cycle_focus(false);
                self.focus = Focus::Dialog(Dialog::Find(f));
            }
            Action::Move {
                motion: Motion::Left,
                ..
            } if f.focus == FindFocus::Buttons => {
                let n = f.buttons().len();
                f.button = (f.button + n - 1) % n;
                self.focus = Focus::Dialog(Dialog::Find(f));
            }
            Action::Move {
                motion: Motion::Right,
                ..
            } if f.focus == FindFocus::Buttons => {
                f.button = (f.button + 1) % f.buttons().len();
                self.focus = Focus::Dialog(Dialog::Find(f));
            }
            Action::Insert(' ') if f.focus == FindFocus::Case => {
                f.match_case = !f.match_case;
                self.focus = Focus::Dialog(Dialog::Find(f));
            }
            Action::Enter => {
                let button = if f.focus == FindFocus::Buttons {
                    f.button
                } else {
                    0
                };
                self.find_activate(f, button);
            }
            // F3 repeats the search without leaving the dialog
            Action::FindNext => self.find_activate(f, 0),
            other => {
                match f.focus {
                    FindFocus::Query => {
                        f.query.handle(other);
                    }
                    FindFocus::Replace => {
                        f.replace.handle(other);
                    }
                    _ => {}
                }
                self.focus = Focus::Dialog(Dialog::Find(f));
            }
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
            Action::Move {
                motion: Motion::Left | Motion::Up,
                ..
            } => {
                c.sel = (c.sel + n - 1) % n;
                self.focus = Focus::Dialog(Dialog::Confirm(c));
            }
            Action::Move {
                motion: Motion::Right | Motion::Down,
                ..
            }
            | Action::Tab => {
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
            Action::Move {
                motion: Motion::Down,
                ..
            } => {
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

    /// Executes a menu command against the current editor state.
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
            Command::Cut => self.do_cut(),
            Command::Copy => self.do_copy(),
            Command::Paste => self.do_paste(),
            Command::Find => {
                let dlg = self.find_dialog_prefilled(false);
                self.focus = Focus::Dialog(Dialog::Find(dlg));
            }
            Command::Replace => {
                let dlg = self.find_dialog_prefilled(true);
                self.focus = Focus::Dialog(Dialog::Find(dlg));
            }
            Command::FindNext => match self.last_search.clone() {
                Some((query, case)) => {
                    self.do_find(&query, case);
                }
                None => {
                    let dlg = self.find_dialog_prefilled(false);
                    self.focus = Focus::Dialog(Dialog::Find(dlg));
                }
            },
            Command::ToggleView => {
                if is_yaml_path(self.path.as_deref()) {
                    self.set_status("YAML files edit as markup only (no formatted view)");
                    return;
                }
                self.view = match self.view {
                    ViewMode::Markup => ViewMode::Formatted,
                    ViewMode::Formatted => ViewMode::Markup,
                };
                self.history.break_group();
                self.goal_col = None;
            }
            Command::ThemeToggle => {
                self.theme = if self.theme.name == DOS_BLUE.name {
                    &TERMINAL_NATIVE
                } else {
                    &DOS_BLUE
                };
                config::save(&Config {
                    theme: Some(self.theme.name.to_string()),
                });
                self.set_status(format!("Theme: {}", self.theme.name));
            }
            Command::About => self.focus = Focus::Dialog(Dialog::About),
            Command::Bold => self.toggle_inline("**"),
            Command::Italic => self.toggle_inline("*"),
            Command::BoldItalic => self.toggle_inline("***"),
            Command::Strike => self.toggle_inline("~~"),
            Command::InlineCode => self.toggle_inline("`"),
            Command::Heading(level) => self.set_heading(level),
            Command::InsertTable => {
                if !self.fmt_edit_blocked() {
                    self.focus = Focus::Dialog(Dialog::Table(TableDialog::new()));
                }
            }
            Command::InsertRule => self.insert_paragraph("---", 0),
            Command::InsertLink => self.insert_link(),
            Command::InsertCodeBlock => self.insert_paragraph("```\n\n```", 4),
            Command::BoxChars => {
                self.focus = Focus::Dialog(Dialog::BoxChars(BoxCharsDialog::new()))
            }
            Command::TreeTemplate => self.insert_paragraph(TREE_TEMPLATE, 0),
            Command::SelectionToTree => self.selection_to_tree(),
            Command::LineEndings => {
                self.crlf = !self.crlf;
                self.modified = true;
                let label = if self.crlf {
                    "CRLF (Windows)"
                } else {
                    "LF (Unix/macOS)"
                };
                self.set_status(format!("Line endings: {label} — applied on save"));
            }
        }
    }

    // ------------------------------------------------------------ formatting

    fn line_ending_label(&self) -> &'static str {
        if self.crlf { "CRLF" } else { "LF" }
    }

    /// True when a formatted-view read-only region blocks editing here;
    /// also canonicalizes the caret in the formatted view.
    fn fmt_edit_blocked(&mut self) -> bool {
        if self.view != ViewMode::Formatted {
            return false;
        }
        self.formatted.ensure(&self.buffer, self.view_cols);
        match self.sel_range() {
            Some(sel) => {
                if !self.fmt_sel_editable(&sel) {
                    self.fmt_hint();
                    return true;
                }
            }
            None => {
                let at = self.formatted.snap(&self.buffer, self.cursor);
                let (read_only, _) = self.fmt_block_kind(at);
                if read_only {
                    self.fmt_hint();
                    return true;
                }
                self.cursor = at;
            }
        }
        false
    }

    /// Style-aware toggle: a selection that is exactly (or inside) a styled
    /// run turns plain — splitting the run when needed; a selection larger
    /// than the run absorbs it, restyling the whole selection. With no
    /// selection, insert the delimiter pair and leave the caret inside.
    fn toggle_inline(&mut self, delim: &str) {
        use crate::md::parse::flags as f;
        if self.fmt_edit_blocked() {
            return;
        }
        let flag = match delim {
            "*" => f::ITALIC,
            "**" => f::BOLD,
            "***" => f::BOLD | f::ITALIC,
            "~~" => f::STRIKE,
            "`" => f::CODE,
            _ => 0,
        };
        let dl = delim.len();
        let Some(sel) = self.sel_range() else {
            let at = self.cursor;
            self.history.break_group();
            self.apply_edit(at..at, &format!("{delim}{delim}"));
            self.cursor = at + dl;
            return;
        };

        let text = self.buffer.text().to_string();
        // styling whitespace edges breaks emphasis parsing — shrink first
        let raw = &text[sel.clone()];
        let s = sel.start + (raw.len() - raw.trim_start().len());
        let e = s + raw.trim().len();
        if s >= e {
            return;
        }

        let spans = flat_inline_spans(&crate::md::parse::parse(&text));
        let first = spans.iter().position(|(r, _)| r.end > s && r.start < e);
        let last = spans.iter().rposition(|(r, _)| r.end > s && r.start < e);
        let covered = match (first, last) {
            (Some(a), Some(b)) => spans[a..=b].iter().all(|(_, fl)| fl & flag == flag),
            _ => false,
        };

        if covered {
            // extend to the whole styled run (byte gaps are concealed
            // delimiters; a newline gap means a different block/line)
            let (mut a, mut b) = (first.unwrap(), last.unwrap());
            while a > 0
                && spans[a - 1].1 & flag == flag
                && !text[spans[a - 1].0.end..spans[a].0.start].contains('\n')
            {
                a -= 1;
            }
            while b + 1 < spans.len()
                && spans[b + 1].1 & flag == flag
                && !text[spans[b].0.end..spans[b + 1].0.start].contains('\n')
            {
                b += 1;
            }
            let c_start = spans[a].0.start;
            let c_end = spans[b].0.end;
            let delims_present = c_start >= dl
                && &text[c_start - dl..c_start] == delim
                && text.len() >= c_end + dl
                && &text[c_end..c_end + dl] == delim;
            if delims_present {
                let s2 = s.max(c_start);
                let e2 = e.min(c_end);
                let (left, mid, right) = (&text[c_start..s2], &text[s2..e2], &text[e2..c_end]);
                let mut new = String::new();
                let lt = left.trim_end();
                if !lt.is_empty() {
                    new.push_str(delim);
                    new.push_str(lt);
                    new.push_str(delim);
                }
                new.push_str(&left[lt.len()..]); // whitespace stays outside
                let mid_pos = new.len();
                new.push_str(mid);
                let rt = right.trim_start();
                new.push_str(&right[..right.len() - rt.len()]);
                if !rt.is_empty() {
                    new.push_str(delim);
                    new.push_str(rt);
                    new.push_str(delim);
                }
                let region_start = c_start - dl;
                self.history.break_group();
                self.apply_edit(region_start..c_end + dl, &new);
                self.anchor = Some(region_start + mid_pos);
                self.cursor = region_start + mid_pos + mid.len();
                return;
            }
            // unrecognized delimiter style (e.g. "__"): fall through to apply
        }

        // apply/expand: absorb runs the selection edges cut through
        let mut u_start = s;
        let mut u_end = e;
        if let Some(a) = first
            && spans[a].1 & flag == flag
        {
            let mut i = a;
            while i > 0
                && spans[i - 1].1 & flag == flag
                && !text[spans[i - 1].0.end..spans[i].0.start].contains('\n')
            {
                i -= 1;
            }
            let c = spans[i].0.start;
            if c < u_start && c >= dl && &text[c - dl..c] == delim {
                u_start = c - dl;
            }
        }
        if let Some(b) = last
            && spans[b].1 & flag == flag
        {
            let mut i = b;
            while i + 1 < spans.len()
                && spans[i + 1].1 & flag == flag
                && !text[spans[i].0.end..spans[i + 1].0.start].contains('\n')
            {
                i += 1;
            }
            let c = spans[i].0.end;
            if c > u_end && text.len() >= c + dl && &text[c..c + dl] == delim {
                u_end = c + dl;
            }
        }
        let cleaned = strip_delim(&text[u_start..u_end], delim);
        let cleaned = cleaned.trim().to_string();
        self.history.break_group();
        self.apply_edit(u_start..u_end, &format!("{delim}{cleaned}{delim}"));
        self.anchor = Some(u_start + dl);
        self.cursor = u_start + dl + cleaned.len();
    }

    /// Set the current line's heading level (0 removes the heading).
    fn set_heading(&mut self, level: u8) {
        if self.fmt_edit_blocked() {
            return;
        }
        let line = self.buffer.line_of(self.cursor);
        let range = self.buffer.line_range(line);
        let text = self.buffer.line(line).to_string();
        let hashes = text.bytes().take_while(|b| *b == b'#').count().min(6);
        let mut prefix_len = hashes;
        if hashes > 0 && text.as_bytes().get(hashes) == Some(&b' ') {
            prefix_len += 1;
        }
        let new_prefix = if level == 0 {
            String::new()
        } else {
            format!("{} ", "#".repeat(level as usize))
        };
        if text[..prefix_len] == new_prefix {
            return;
        }
        self.history.break_group();
        let start = range.start;
        self.apply_edit(start..start + prefix_len, &new_prefix);
    }

    /// Insert `snippet` as its own paragraph after the current line,
    /// then move the caret `cursor_back` bytes to land inside it.
    fn insert_paragraph(&mut self, snippet: &str, cursor_back: usize) {
        if self.fmt_edit_blocked() {
            return;
        }
        let line = self.buffer.line_of(self.cursor);
        let at = self.buffer.line_range(line).end;
        self.history.break_group();
        self.apply_edit(at..at, &format!("\n\n{snippet}"));
        self.cursor = self.cursor.saturating_sub(cursor_back);
    }

    fn insert_link(&mut self) {
        if self.fmt_edit_blocked() {
            return;
        }
        self.history.break_group();
        match self.sel_range() {
            Some(sel) => {
                let text = self.buffer.text()[sel.clone()].to_string();
                let rep = format!("[{text}](url)");
                self.apply_edit(sel.clone(), &rep);
                // select the "url" placeholder
                let ustart = sel.start + text.len() + 3;
                self.anchor = Some(ustart);
                self.cursor = ustart + 3;
            }
            None => {
                let at = self.cursor;
                self.apply_edit(at..at, "[text](url)");
                // select the "text" placeholder
                self.anchor = Some(at + 1);
                self.cursor = at + 5;
            }
        }
    }

    /// Convert selected indented lines into a box-drawing tree inside a
    /// fenced code block.
    fn selection_to_tree(&mut self) {
        let Some(sel) = self.sel_range() else {
            self.set_status("Select indented lines first (2 spaces per level)");
            return;
        };
        if self.fmt_edit_blocked() {
            return;
        }
        let first = self.buffer.line_of(sel.start);
        let last = self
            .buffer
            .line_of(sel.end.saturating_sub(1).max(sel.start));
        let start = self.buffer.line_start(first);
        let end = self.buffer.line_range(last).end;
        let block = self.buffer.text()[start..end].to_string();
        let lines: Vec<(usize, String)> = block
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| (l.len() - l.trim_start().len(), l.trim().to_string()))
            .collect();
        if lines.is_empty() {
            self.set_status("Selection has no content lines");
            return;
        }
        let unit = lines
            .iter()
            .map(|(i, _)| *i)
            .filter(|i| *i > 0)
            .min()
            .unwrap_or(2)
            .max(1);
        let depths: Vec<usize> = lines.iter().map(|(i, _)| i / unit).collect();
        let mut out = Vec::new();
        for (i, (_, text)) in lines.iter().enumerate() {
            let d = depths[i];
            let mut prefix = String::new();
            for level in 1..d {
                // draw a bar while the ancestor at `level` has later siblings
                let more = depths[i + 1..]
                    .iter()
                    .take_while(|dd| **dd >= level)
                    .any(|dd| *dd == level);
                prefix.push_str(if more { "│   " } else { "    " });
            }
            if d > 0 {
                let more = depths[i + 1..]
                    .iter()
                    .take_while(|dd| **dd >= d)
                    .any(|dd| *dd == d);
                prefix.push_str(if more { "├── " } else { "└── " });
            }
            out.push(format!("{prefix}{text}"));
        }
        let result = format!("```text\n{}\n```", out.join("\n"));
        self.history.break_group();
        self.apply_edit(start..end, &result);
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
        self.focus = Focus::Dialog(Dialog::File(FileDialog::new(
            FileMode::Open,
            self.start_dir(),
            "",
            After::None,
        )));
    }

    fn show_save_as(&mut self, after: After) {
        let name = self.doc_name();
        let suggested = if self.path.is_some() {
            name.as_str()
        } else {
            ""
        };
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
                self.buffer =
                    TextBuffer::from_string(raw.replace("\r\n", "\n").replace('\r', "\n"));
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

    /// Saves to the current path or opens Save As for an untitled document.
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
        // Version 0.1.0 writes directly to the destination. A failed write
        // can therefore leave a truncated file; README.md documents this
        // limitation until atomic temporary-file replacement is implemented.
        match std::fs::write(&path, out) {
            Ok(()) => {
                self.path = Some(path);
                self.modified = false;
                self.hl_version = u64::MAX; // adopting a path can change YAML/MD mode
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

    // ------------------------------------------------------------ formatted editing

    fn fmt_hint(&mut self) {
        self.set_status("Read-only here in Formatted view — Ctrl+W to edit the markup");
    }

    /// Kind info for the block containing `off`: (read_only, is_code).
    fn fmt_block_kind(&self, off: usize) -> (bool, bool) {
        match self
            .formatted
            .blocks
            .iter()
            .rev()
            .find(|b| b.range.start <= off && off <= b.range.end)
            .map(|b| &b.kind)
        {
            Some(BlockKind::Table { .. }) | Some(BlockKind::Html) => (true, false),
            Some(BlockKind::CodeBlock) => (false, true),
            _ => (false, false),
        }
    }

    fn fmt_sel_editable(&self, sel: &Range<usize>) -> bool {
        !self.formatted.blocks.iter().any(|b| {
            b.range.start < sel.end
                && sel.start < b.range.end
                && matches!(b.kind, BlockKind::Table { .. } | BlockKind::Html)
        })
    }

    /// Replace the selection if it is editable; returns true when handled.
    fn fmt_replace_selection(&mut self, text: &str) -> bool {
        let Some(sel) = self.sel_range() else {
            return false;
        };
        if self.fmt_sel_editable(&sel) {
            self.history.break_group();
            self.apply_edit(sel, text);
        } else {
            self.fmt_hint();
        }
        true
    }

    fn formatted_insert(&mut self, text: String) {
        self.formatted.ensure(&self.buffer, self.view_cols);
        if self.fmt_replace_selection(&text) {
            return;
        }
        // canonicalize so typing at a styled-run seam follows the boundary
        // rule: inherit the style of the character to the left
        let at = self.formatted.snap(&self.buffer, self.cursor);
        let (read_only, _) = self.fmt_block_kind(at);
        if read_only {
            self.fmt_hint();
            return;
        }
        self.apply_edit(at..at, &text);
    }

    fn formatted_tab(&mut self) {
        self.formatted.ensure(&self.buffer, self.view_cols);
        let at = self.formatted.snap(&self.buffer, self.cursor);
        let (read_only, is_code) = self.fmt_block_kind(at);
        if read_only {
            self.fmt_hint();
        } else if is_code {
            self.formatted_insert("    ".into());
        } else {
            self.set_status("Tab indents only inside code blocks (Formatted view)");
        }
    }

    fn formatted_enter(&mut self) {
        self.formatted.ensure(&self.buffer, self.view_cols);
        let at = match self.sel_range() {
            Some(s) => s.start,
            None => self.formatted.snap(&self.buffer, self.cursor),
        };
        let block = self
            .formatted
            .blocks
            .iter()
            .rev()
            .find(|b| b.range.start <= at && at <= b.range.end);
        let insertion = match block.map(|b| (&b.kind, b.quote_depth, b.list.clone())) {
            Some((BlockKind::Table { .. } | BlockKind::Html, ..)) => {
                self.fmt_hint();
                return;
            }
            Some((BlockKind::CodeBlock, ..)) => "\n".to_string(),
            Some((_, _, Some(list))) => {
                let empty_item = block.is_some_and(|b| {
                    b.spans
                        .iter()
                        .all(|s| s.display(self.buffer.text()).trim().is_empty())
                });
                if empty_item {
                    // Enter on an empty item deletes the marker and exits the list
                    let line = self.buffer.line_of(self.cursor);
                    let ls = self.buffer.line_start(line);
                    if ls < self.cursor {
                        self.history.break_group();
                        self.apply_edit(ls..self.cursor, "");
                    }
                    return;
                }
                // continue the list with the same literal marker (+ empty box)
                let item_line = self
                    .buffer
                    .line_of(block.map(|b| b.range.start).unwrap_or(at));
                let line_text = self.buffer.line(item_line);
                let indent: String = line_text
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
                let mut s = format!("\n{indent}{}", list.marker);
                if list.task.is_some() {
                    s.push_str("[ ] ");
                }
                s
            }
            Some((_, depth, None)) if depth > 0 => format!("\n{}", "> ".repeat(depth)),
            _ => "\n\n".to_string(),
        };
        if self.fmt_replace_selection(&insertion) {
            return;
        }
        self.history.break_group();
        self.apply_edit(at..at, &insertion);
    }

    fn formatted_backspace(&mut self) {
        self.formatted.ensure(&self.buffer, self.view_cols);
        if self.fmt_replace_selection("") {
            return;
        }
        let src_cursor = self.formatted.snap(&self.buffer, self.cursor);
        let (row, col) = self.formatted.visual_of(self.buffer.text(), src_cursor);
        if let Some(g) = self
            .formatted
            .layout
            .grapheme_ending_at(self.buffer.text(), row, col)
        {
            let (read_only, _) = self.fmt_block_kind(g.start);
            if read_only {
                self.fmt_hint();
            } else {
                self.history.break_group();
                self.apply_edit(g, "");
            }
            return;
        }
        // caret at the start of a visual line: block start or wrap seam
        let block = self
            .formatted
            .blocks
            .iter()
            .rev()
            .find(|b| b.range.start <= src_cursor && src_cursor <= b.range.end);
        let info = block.map(|b| {
            (
                b.range.start,
                b.quote_depth,
                b.list.as_ref().is_some_and(|l| l.first),
                matches!(b.kind, BlockKind::Table { .. } | BlockKind::Html),
            )
        });
        if let Some((bstart, quote_depth, list_first, read_only)) = info {
            if read_only {
                self.fmt_hint();
                return;
            }
            let at_block_start = src_cursor <= self.formatted.snap(&self.buffer, bstart);
            if at_block_start {
                let line = self.buffer.line_of(src_cursor);
                let ls = self.buffer.line_start(line);
                if list_first && ls < src_cursor {
                    // remove the marker: the item's text becomes a paragraph
                    self.history.break_group();
                    self.apply_edit(ls..src_cursor, "");
                    return;
                }
                if quote_depth > 0 {
                    // strip the innermost "> " of this line
                    let prefix = &self.buffer.text()[ls..src_cursor];
                    if let Some(p) = prefix.rfind('>') {
                        let mut end = ls + p + 1;
                        if self.buffer.text()[end..].starts_with(' ') {
                            end += 1;
                        }
                        self.history.break_group();
                        self.apply_edit(ls + p..end, "");
                        return;
                    }
                }
            }
        }
        // join with the previous visible position (removes the separator
        // or wrap bytes; orphaned delimiters degrade to visible text)
        let prev = self.formatted.prev_caret(&self.buffer, src_cursor);
        if prev < src_cursor {
            self.history.break_group();
            self.apply_edit(prev..src_cursor, "");
        }
    }

    fn formatted_delete(&mut self) {
        self.formatted.ensure(&self.buffer, self.view_cols);
        if self.fmt_replace_selection("") {
            return;
        }
        let src_cursor = self.formatted.snap(&self.buffer, self.cursor);
        let (row, col) = self.formatted.visual_of(self.buffer.text(), src_cursor);
        if let Some(g) = self
            .formatted
            .layout
            .grapheme_at(self.buffer.text(), row, col)
        {
            let (read_only, _) = self.fmt_block_kind(g.start);
            if read_only {
                self.fmt_hint();
            } else {
                self.history.break_group();
                let start = g.start;
                self.apply_edit(g, "");
                self.cursor = start;
            }
            return;
        }
        // end of a visual line: pull the next visible position up
        let next = self.formatted.next_caret(&self.buffer, src_cursor);
        if next > src_cursor {
            let (read_only, _) = self.fmt_block_kind(next);
            if read_only {
                self.fmt_hint();
                return;
            }
            self.history.break_group();
            self.apply_edit(src_cursor..next, "");
            self.cursor = src_cursor;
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
                    self.formatted.scroll =
                        self.formatted.scroll.saturating_sub(delta.unsigned_abs());
                } else if matches!(motion, Motion::PageDown) {
                    self.formatted.scroll += delta as usize;
                }
                let max_row = self.formatted.line_count().saturating_sub(1) as isize;
                let target = (row as isize + delta).clamp(0, max_row) as usize;
                if target != row {
                    let step = delta.signum();
                    let mut probe = target as isize;
                    while (0..=max_row).contains(&probe) {
                        let candidate = self.formatted.offset_at(
                            self.buffer.text(),
                            probe as usize,
                            goal as u16,
                        );
                        let (candidate_row, _) =
                            self.formatted.visual_of(self.buffer.text(), candidate);
                        let reached = if step < 0 {
                            candidate_row < row && candidate_row <= target
                        } else {
                            candidate_row > row && candidate_row >= target
                        };
                        if reached {
                            self.cursor = candidate;
                            break;
                        }
                        probe += step;
                    }
                }
                self.goal_col = Some(goal);
            }
        }
    }

    fn move_vertical(&mut self, delta: isize) {
        let line = self.buffer.line_of(self.cursor);
        let vcol = self.goal_col.unwrap_or_else(|| {
            visual_col(
                self.buffer.line(line),
                self.cursor - self.buffer.line_start(line),
            )
        });
        let target =
            (line as isize + delta).clamp(0, self.buffer.line_count() as isize - 1) as usize;
        self.cursor =
            self.buffer.line_start(target) + offset_at_visual_col(self.buffer.line(target), vcol);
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
        let vcol = visual_col(
            self.buffer.line(line),
            self.cursor - self.buffer.line_start(line),
        );
        if vcol < self.scroll_col {
            self.scroll_col = vcol;
        } else if vcol >= self.scroll_col + view_cols {
            self.scroll_col = vcol + 1 - view_cols;
        }
    }

    // ------------------------------------------------------------ drawing

    /// Renders the complete application frame into the screen back buffer.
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
                if self.follow_cursor {
                    self.ensure_visible(w as usize, view_rows);
                }
                if self.hl_version != self.buffer.version() {
                    self.highlights = if is_yaml_path(self.path.as_deref()) {
                        crate::md::yaml::yaml_highlights(self.buffer.text(), 0..self.buffer.len())
                    } else {
                        highlight::highlights(self.buffer.text())
                    };
                    self.hl_version = self.buffer.version();
                }
                self.draw_text_area(screen, 1, w, view_rows);
                let line = self.buffer.line_of(self.cursor);
                let col = visual_col(
                    self.buffer.line(line),
                    self.cursor - self.buffer.line_start(line),
                );
                let row = line as isize - self.scroll_row as isize;
                let x = col as isize - self.scroll_col as isize;
                ((0..view_rows as isize).contains(&row) && (0..w as isize).contains(&x))
                    .then(|| (x as u16, row as u16 + 1))
            }
            ViewMode::Formatted => {
                self.formatted.ensure(&self.buffer, w);
                if self.follow_cursor {
                    self.formatted
                        .ensure_visible(self.buffer.text(), self.cursor, view_rows);
                }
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
                ((0..view_rows as isize).contains(&vrow) && col < w).then(|| (col, vrow as u16 + 1))
            }
        };

        let line = self.buffer.line_of(self.cursor);
        let col = visual_col(
            self.buffer.line(line),
            self.cursor - self.buffer.line_start(line),
        );
        // Dialog layouts use fixed-format controls. Keep them closed visually
        // below their safe canvas size while still accepting Esc or a resize.
        let overlay_too_small = !matches!(self.focus, Focus::Editor) && (w < 50 || h < 16);
        let menu_hint = "Arrows=Navigate  Enter=Select  Esc=Close";
        let message = match (&self.focus, overlay_too_small) {
            (_, true) => Some("Resize terminal to at least 50x16  Esc=Close"),
            (Focus::Menu(_), false) => Some(menu_hint),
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
                view_label: if is_yaml_path(self.path.as_deref()) {
                    "YAML"
                } else {
                    match self.view {
                        ViewMode::Markup => "MARKUP",
                        ViewMode::Formatted => "FORMATTED",
                    }
                },
                eol_label: self.line_ending_label(),
            },
        );

        // hardware cursor: editor caret, dialog field caret, or hidden
        match &mut self.focus {
            Focus::Editor => screen.set_cursor(caret),
            Focus::Menu(ms) if !overlay_too_small => {
                let theme = self.theme;
                let ctx = MenuCtx {
                    theme_name: theme.name,
                    line_ending: if self.crlf { "CRLF" } else { "LF" },
                };
                menu::draw_dropdown(screen, theme, ms, &ctx);
                screen.set_cursor(None);
            }
            Focus::Dialog(d) if !overlay_too_small => {
                let cursor = dialogs::draw(screen, self.theme, d);
                screen.set_cursor(cursor);
            }
            Focus::Menu(_) | Focus::Dialog(_) => screen.set_cursor(None),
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
                *s = Style {
                    fg: over.fg,
                    bg: over.bg,
                    attrs: s.attrs | over.attrs,
                };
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
                let style = if selected {
                    self.theme.selection
                } else {
                    styles[rel]
                };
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

/// All verbatim inline spans of the document, in source order.
/// (Table cells are excluded — tables are formatted in markup view.)
fn flat_inline_spans(blocks: &[crate::md::parse::Block]) -> Vec<(Range<usize>, u8)> {
    use crate::md::parse::SpanText;
    let mut v = Vec::new();
    for b in blocks {
        for s in &b.spans {
            if s.text == SpanText::Verbatim {
                v.push((s.range.clone(), s.flags));
            }
        }
    }
    v
}

/// Remove `delim` occurrences so a larger wrap doesn't nest the same style.
/// Lone `*` removal is position-aware to leave `**` (bold) intact.
fn strip_delim(text: &str, delim: &str) -> String {
    if delim == "*" {
        let b = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        for (i, c) in text.char_indices() {
            if c == '*' {
                let prev_star = i > 0 && b[i - 1] == b'*';
                let next_star = b.get(i + 1) == Some(&b'*');
                if !prev_star && !next_star {
                    continue;
                }
            }
            out.push(c);
        }
        out
    } else {
        text.replace(delim, "")
    }
}

const TREE_TEMPLATE: &str = "```text
project/
├── src/
│   ├── main.rs
│   └── util.rs
├── docs/
│   └── notes.md
└── README.md
```";

fn table_snippet(cols: usize, rows: usize) -> String {
    let header: Vec<String> = (1..=cols).map(|i| format!(" Col {i} ")).collect();
    let mut s = format!("|{}|\n", header.join("|"));
    s.push_str(&format!("|{}|\n", vec![" --- "; cols].join("|")));
    for _ in 0..rows {
        s.push_str(&format!("|{}|\n", vec!["     "; cols].join("|")));
    }
    s.trim_end().to_string()
}

/// True when the file should be edited as YAML (no formatted view).
fn is_yaml_path(path: Option<&std::path::Path>) -> bool {
    path.and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml"))
}

fn hl_style(theme: &Theme, hl: Hl) -> Style {
    match hl {
        Hl::Heading => theme.md.heading2,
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
        Hl::YamlKey => theme.md.yaml_key,
        Hl::YamlComment => theme.md.yaml_comment,
    }
}

/// Visual column (cells) of byte `rel` within `line`, expanding tabs.
pub fn visual_col(line: &str, rel: usize) -> usize {
    let mut vcol = 0;
    for (i, g) in line.grapheme_indices(true) {
        if i >= rel {
            break;
        }
        vcol += if g == "\t" {
            TAB_STOP - (vcol % TAB_STOP)
        } else {
            g.width().max(1)
        };
    }
    vcol
}

/// Byte offset within `line` of the grapheme at (or spanning) visual column `target`.
pub fn offset_at_visual_col(line: &str, target: usize) -> usize {
    let mut vcol = 0;
    for (i, g) in line.grapheme_indices(true) {
        let gw = if g == "\t" {
            TAB_STOP - (vcol % TAB_STOP)
        } else {
            g.width().max(1)
        };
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
        a.handle(Action::Move {
            motion: Motion::Right,
            select: true,
        });
        a.handle(Action::Move {
            motion: Motion::Right,
            select: true,
        });
        assert_eq!(a.sel_range(), Some(0..2));
        a.handle(Action::Move {
            motion: Motion::Left,
            select: false,
        });
        assert_eq!(a.sel_range(), None);
        assert_eq!(a.cursor, 0);
    }

    #[test]
    fn vertical_move_keeps_goal_column() {
        let mut a = app_with("abcdef\nab\nabcdef");
        a.cursor = 4; // col 4 on line 0
        a.handle(Action::Move {
            motion: Motion::Down,
            select: false,
        });
        assert_eq!(a.cursor, 9); // clamped to end of "ab"
        a.handle(Action::Move {
            motion: Motion::Down,
            select: false,
        });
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
        a.handle(Action::Move {
            motion: Motion::Right,
            select: false,
        });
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

    // -------------------------------------------------- formatted editing

    fn fmt_app(text: &str) -> App {
        let mut a = app_with(text);
        a.view = ViewMode::Formatted;
        a
    }

    #[test]
    fn typing_at_end_of_bold_word_stays_bold() {
        let src = "a **bold** c\n";
        let mut a = fmt_app(src);
        a.cursor = src.find("bold").unwrap() + 4; // after 'd', inside "**"
        a.handle(Action::Insert('X'));
        assert_eq!(a.buffer.text(), "a **boldX** c\n");
    }

    #[test]
    fn typing_at_start_of_bold_word_is_not_bold() {
        let src = "a **bold** c\n";
        let mut a = fmt_app(src);
        a.cursor = src.find("**").unwrap(); // canonical left edge
        a.handle(Action::Insert('Y'));
        assert_eq!(a.buffer.text(), "a Y**bold** c\n");
    }

    #[test]
    fn enter_mid_list_continues_with_marker() {
        let src = "- one\n- two\n";
        let mut a = fmt_app(src);
        a.cursor = 5; // end of "one"
        a.handle(Action::Enter);
        assert_eq!(a.buffer.text(), "- one\n- \n- two\n");
        assert_eq!(a.cursor, 8); // after the new "- "
        // Enter again on the now-empty item exits the list
        a.handle(Action::Enter);
        assert_eq!(a.buffer.text(), "- one\n\n- two\n");
    }

    #[test]
    fn enter_in_paragraph_starts_new_paragraph() {
        let src = "hello world\n";
        let mut a = fmt_app(src);
        a.cursor = 5;
        a.handle(Action::Enter);
        assert_eq!(a.buffer.text(), "hello\n\n world\n");
    }

    #[test]
    fn enter_in_quote_continues_quote() {
        let src = "> quoted text\n";
        let mut a = fmt_app(src);
        a.cursor = src.len() - 1;
        a.handle(Action::Enter);
        assert_eq!(a.buffer.text(), "> quoted text\n> \n");
    }

    #[test]
    fn backspace_deletes_visible_grapheme_skipping_delimiters() {
        let src = "a **bold** c\n";
        let mut a = fmt_app(src);
        a.cursor = src.find("bold").unwrap() + 4; // after 'd'
        a.handle(Action::Backspace);
        assert_eq!(a.buffer.text(), "a **bol** c\n");
    }

    #[test]
    fn backspace_at_paragraph_start_joins_blocks() {
        let src = "para one\n\npara two\n";
        let mut a = fmt_app(src);
        a.cursor = 10; // 'p' of "para two"
        a.handle(Action::Backspace);
        assert_eq!(a.buffer.text(), "para onepara two\n");
        assert_eq!(a.cursor, 8);
    }

    #[test]
    fn backspace_at_item_start_removes_marker() {
        let src = "- one\n- two\n";
        let mut a = fmt_app(src);
        a.cursor = 8; // 't' of "two"
        a.handle(Action::Backspace);
        assert_eq!(a.buffer.text(), "- one\ntwo\n");
    }

    #[test]
    fn table_is_read_only_in_formatted_view() {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut a = fmt_app(src);
        a.cursor = 2; // inside header cell "a"
        a.handle(Action::Insert('x'));
        assert_eq!(a.buffer.text(), src, "table should not change");
        a.handle(Action::Backspace);
        assert_eq!(a.buffer.text(), src);
    }

    #[test]
    fn formatted_up_skips_unaddressable_blank_line() {
        let src = "above\n\nbelow\n";
        let mut a = fmt_app(src);
        a.cursor = src.find("below").unwrap();

        a.handle(Action::Move {
            motion: Motion::Up,
            select: false,
        });

        assert_eq!(a.cursor, src.find("above").unwrap());
    }

    #[test]
    fn formatted_down_skips_table_header_separator() {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut a = fmt_app(src);
        a.cursor = src.find('a').unwrap();

        a.handle(Action::Move {
            motion: Motion::Down,
            select: false,
        });

        assert_eq!(a.cursor, src.find('1').unwrap());
    }

    #[test]
    fn undo_works_across_view_toggles() {
        let src = "plain text\n";
        let mut a = fmt_app(src);
        a.cursor = 5;
        a.handle(Action::Insert('X'));
        assert_eq!(a.buffer.text(), "plainX text\n");
        a.handle(Action::ToggleView); // now markup
        a.handle(Action::Undo);
        assert_eq!(a.buffer.text(), "plain text\n");
        assert_eq!(a.cursor, 5);
    }

    #[test]
    fn typing_in_empty_formatted_document() {
        let mut a = fmt_app("");
        a.handle(Action::Insert('h'));
        a.handle(Action::Insert('i'));
        assert_eq!(a.buffer.text(), "hi");
    }

    // -------------------------------------------------- M6: copy/find/mouse

    #[test]
    fn formatted_copy_strips_syntax_markup_copy_keeps_it() {
        let src = "some **bold** text\n";
        let mut a = fmt_app(src);
        let sel = 0..src.len() - 1;
        assert_eq!(a.formatted_clean_text(&sel), "some bold text");
        a.view = ViewMode::Markup;
        assert_eq!(a.selection_text(&sel), "some **bold** text");
    }

    #[test]
    fn formatted_copy_includes_bullet_as_seen() {
        let src = "- item one\n- item two\n";
        let mut a = fmt_app(src);
        let sel = 0..src.len() - 1;
        assert_eq!(a.formatted_clean_text(&sel), "• item one\n• item two");
    }

    #[test]
    fn find_dialog_selects_match_and_f3_repeats() {
        let mut a = app_with("alpha beta alpha\n");
        a.execute(Command::Find);
        assert!(matches!(a.focus, Focus::Dialog(Dialog::Find(_))));
        for c in "alpha".chars() {
            a.handle(Action::Insert(c));
        }
        a.handle(Action::Enter);
        assert_eq!(a.sel_range(), Some(0..5));
        assert!(
            matches!(a.focus, Focus::Editor),
            "find dialog closes on success"
        );
        a.handle(Action::FindNext);
        assert_eq!(a.sel_range(), Some(11..16));
        a.handle(Action::FindNext); // wraps
        assert_eq!(a.sel_range(), Some(0..5));
    }

    #[test]
    fn find_text_persists_and_prefills_dialog() {
        let mut a = app_with("alpha beta alpha\n");
        a.execute(Command::Find);
        for c in "beta".chars() {
            a.handle(Action::Insert(c));
        }
        a.handle(Action::Enter); // finds, closes
        assert_eq!(a.sel_range(), Some(6..10));
        a.handle(Action::Escape); // clear selection so it can't prefill
        a.execute(Command::Find);
        match &a.focus {
            Focus::Dialog(Dialog::Find(f)) => assert_eq!(f.query.value, "beta"),
            _ => panic!("expected find dialog"),
        }
        a.handle(Action::Escape);
        // selection takes precedence over the remembered query
        a.anchor = Some(0);
        a.cursor = 5;
        a.execute(Command::Find);
        match &a.focus {
            Focus::Dialog(Dialog::Find(f)) => assert_eq!(f.query.value, "alpha"),
            _ => panic!("expected find dialog"),
        }
    }

    #[test]
    fn replace_text_persists() {
        let mut a = app_with("x foo y\n");
        let mut f = FindDialog::new(true, "foo");
        f.replace = dialogs::TextInput::new("bar");
        a.find_activate(f, 2); // Replace All remembers both fields
        a.handle(Action::Escape);
        a.execute(Command::Replace);
        match &a.focus {
            Focus::Dialog(Dialog::Find(f)) => {
                assert_eq!(f.query.value, "foo");
                assert_eq!(f.replace.value, "bar");
                assert!(f.with_replace);
            }
            _ => panic!("expected replace dialog"),
        }
    }

    #[test]
    fn replace_all_replaces_and_reports() {
        let mut a = app_with("x foo y foo z\n");
        let mut f = FindDialog::new(true, "foo");
        f.replace = dialogs::TextInput::new("bar");
        a.find_activate(f, 2); // Replace All
        assert_eq!(a.buffer.text(), "x bar y bar z\n");
        a.handle(Action::Escape); // close dialog
        a.handle(Action::Undo);
        assert_eq!(a.buffer.text(), "x bar y foo z\n");
    }

    #[test]
    fn click_positions_cursor_and_drag_selects() {
        let mut a = app_with("hello\nworld\n");
        a.view_rows = 10;
        a.handle(Action::Click {
            x: 2,
            y: 1,
            select: false,
        });
        assert_eq!(a.cursor, 2);
        assert_eq!(a.sel_range(), None); // zero-width seed
        a.handle(Action::Drag { x: 3, y: 2 });
        assert_eq!(a.cursor, 9); // 'l' of world
        assert_eq!(a.sel_range(), Some(2..9));
    }

    #[test]
    fn click_on_menubar_opens_menu() {
        let mut a = app_with("");
        a.view_rows = 10;
        a.handle(Action::Click {
            x: 2,
            y: 0,
            select: false,
        }); // "File"
        assert!(matches!(a.focus, Focus::Menu(_)));
    }

    // -------------------------------------------------- V1.1: format/insert

    #[test]
    fn bold_wraps_selection_and_keeps_it_selected() {
        let mut a = app_with("hello world");
        a.anchor = Some(0);
        a.cursor = 5;
        a.execute(Command::Bold);
        assert_eq!(a.buffer.text(), "**hello** world");
        assert_eq!(a.sel_range(), Some(2..7)); // selection follows the word
        a.handle(Action::Undo);
        assert_eq!(a.buffer.text(), "hello world");
    }

    #[test]
    fn bold_unwraps_when_selection_includes_delimiters() {
        let mut a = app_with("**hello** world");
        a.anchor = Some(0);
        a.cursor = 9; // "**hello**"
        a.execute(Command::Bold);
        assert_eq!(a.buffer.text(), "hello world");
        assert_eq!(a.sel_range(), Some(0..5));
    }

    #[test]
    fn bold_toggle_twice_round_trips_in_both_views() {
        // markup view: Ctrl+B keeps the selection, so a second press undoes
        let mut a = app_with("hello world");
        a.anchor = Some(0);
        a.cursor = 5;
        a.handle(Action::Bold);
        assert_eq!(a.buffer.text(), "**hello** world");
        a.handle(Action::Bold); // selection auto-follows the word
        assert_eq!(a.buffer.text(), "hello world");
        a.handle(Action::Bold);
        assert_eq!(a.buffer.text(), "**hello** world");

        // formatted view, including a selection whose left edge resolves
        // before the delimiters (boundary rule)
        let mut a = fmt_app("**hello** world");
        a.anchor = Some(0); // canonical "left of the run" offset
        a.cursor = 7;
        a.handle(Action::Bold);
        assert_eq!(a.buffer.text(), "hello world");
        a.handle(Action::Bold);
        assert_eq!(a.buffer.text(), "**hello** world");
    }

    #[test]
    fn bold_on_inner_text_of_bold_run_unbolds() {
        let mut a = app_with("**hello** world");
        a.anchor = Some(2);
        a.cursor = 7; // exactly the inner "hello"
        a.execute(Command::Bold);
        assert_eq!(a.buffer.text(), "hello world");
        assert_eq!(a.sel_range(), Some(0..5));
    }

    #[test]
    fn bold_on_smaller_part_splits_the_run() {
        let mut a = app_with("**abcdef** x");
        a.anchor = Some(4);
        a.cursor = 6; // "cd" inside the bold run
        a.execute(Command::Bold);
        assert_eq!(a.buffer.text(), "**ab**cd**ef** x");
        assert_eq!(a.sel_range(), Some(6..8)); // "cd" still selected
    }

    #[test]
    fn bold_split_keeps_whitespace_outside_delimiters() {
        let mut a = app_with("**ab cd**");
        a.anchor = Some(4); // includes the space before "cd"
        a.cursor = 7;
        a.execute(Command::Bold);
        assert_eq!(a.buffer.text(), "**ab** cd");
    }

    #[test]
    fn bold_on_bigger_selection_absorbs_the_run() {
        let mut a = app_with("aa **bold** cc");
        a.anchor = Some(0);
        a.cursor = 7; // "aa **bo" — cuts into the run
        a.execute(Command::Bold);
        assert_eq!(a.buffer.text(), "**aa bold** cc");
        let sel = a.sel_range().unwrap();
        assert_eq!(&a.buffer.text()[sel], "aa bold");
    }

    #[test]
    fn bold_over_whole_line_with_inner_bold_merges() {
        let mut a = app_with("a **b** c");
        a.anchor = Some(0);
        a.cursor = 9;
        a.execute(Command::Bold);
        assert_eq!(a.buffer.text(), "**a b c**");
    }

    #[test]
    fn italic_toggle_inside_bold_italic_keeps_bold() {
        let mut a = app_with("***x***");
        a.anchor = Some(0);
        a.cursor = 7;
        a.execute(Command::Italic);
        assert_eq!(a.buffer.text(), "**x**");
    }

    #[test]
    fn italic_wrap_does_not_strip_bold_stars() {
        let mut a = app_with("a **b** c");
        a.anchor = Some(0);
        a.cursor = 9;
        a.execute(Command::Italic);
        assert_eq!(a.buffer.text(), "*a **b** c*");
    }

    #[test]
    fn bold_without_selection_inserts_pair_caret_inside() {
        let mut a = app_with("ab");
        a.cursor = 1;
        a.handle(Action::Bold); // Ctrl+B
        assert_eq!(a.buffer.text(), "a****b");
        assert_eq!(a.cursor, 3); // between the pairs
        a.handle(Action::Insert('x'));
        assert_eq!(a.buffer.text(), "a**x**b");
    }

    #[test]
    fn heading_set_change_and_remove() {
        let mut a = app_with("title line\nbody\n");
        a.cursor = 3;
        a.execute(Command::Heading(2));
        assert_eq!(a.buffer.text(), "## title line\nbody\n");
        a.execute(Command::Heading(1));
        assert_eq!(a.buffer.text(), "# title line\nbody\n");
        a.execute(Command::Heading(0));
        assert_eq!(a.buffer.text(), "title line\nbody\n");
    }

    #[test]
    fn insert_table_via_dialog() {
        let mut a = app_with("before");
        a.cursor = 6;
        a.execute(Command::InsertTable);
        assert!(matches!(a.focus, Focus::Dialog(Dialog::Table(_))));
        a.handle(Action::Enter); // defaults: 2x2
        let t = a.buffer.text();
        assert!(
            t.starts_with("before\n\n| Col 1 | Col 2 |\n| --- | --- |\n"),
            "got {t:?}"
        );
        assert_eq!(t.matches('\n').count(), 5); // header, sep, 2 rows
    }

    #[test]
    fn selection_to_tree_generates_box_drawing() {
        let src = "src/\n  main.rs\n  ui/\n    menu.rs\n  lib.rs\n";
        let mut a = app_with(src);
        a.anchor = Some(0);
        a.cursor = src.len();
        a.execute(Command::SelectionToTree);
        let expected = "```text\nsrc/\n├── main.rs\n├── ui/\n│   └── menu.rs\n└── lib.rs\n```\n";
        assert_eq!(a.buffer.text(), expected);
    }

    #[test]
    fn line_endings_toggle_applies_on_save() {
        let mut a = app_with("a\nb\n");
        let initial = a.line_ending_label();
        a.execute(Command::LineEndings);
        assert_ne!(a.line_ending_label(), initial);
        assert!(a.modified);
        let dir = std::env::temp_dir().join("mdperfect_eol_test.md");
        a.path = Some(dir.clone());
        a.save();
        let saved = std::fs::read(&dir).unwrap();
        let has_crlf = saved.windows(2).any(|w| w == b"\r\n");
        assert_eq!(has_crlf, a.line_ending_label() == "CRLF");
        let _ = std::fs::remove_file(dir);
    }

    #[test]
    fn box_chars_dialog_inserts_at_cursor() {
        let mut a = app_with("ab");
        a.cursor = 1;
        a.execute(Command::BoxChars);
        a.handle(Action::Move {
            motion: Motion::Right,
            select: false,
        }); // select '│'
        a.handle(Action::Enter);
        assert_eq!(a.buffer.text(), "a│b");
        assert!(
            matches!(a.focus, Focus::Dialog(Dialog::BoxChars(_))),
            "stays open"
        );
        a.handle(Action::Escape);
        assert!(matches!(a.focus, Focus::Editor));
    }

    #[test]
    fn insert_commands_respect_readonly_table_in_formatted_view() {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut a = fmt_app(src);
        a.cursor = 2; // inside header cell "a"
        a.execute(Command::InsertRule);
        assert_eq!(a.buffer.text(), src, "rule must not split a table");
        a.execute(Command::InsertCodeBlock);
        assert_eq!(a.buffer.text(), src);
        a.execute(Command::TreeTemplate);
        assert_eq!(a.buffer.text(), src);
        a.execute(Command::InsertTable);
        assert!(
            matches!(a.focus, Focus::Editor),
            "table dialog refuses to open"
        );
        assert_eq!(a.buffer.text(), src);
        // box chars: dialog opens (harmless) but Enter must not edit
        a.execute(Command::BoxChars);
        a.handle(Action::Enter);
        assert_eq!(a.buffer.text(), src);
        // selection-to-tree over table content
        a.handle(Action::Escape);
        a.anchor = Some(2);
        a.cursor = 6;
        a.execute(Command::SelectionToTree);
        assert_eq!(a.buffer.text(), src);
    }

    #[test]
    fn partial_table_selection_copies_only_selected_cells() {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut a = fmt_app(src);
        let one = src.rfind('1').unwrap();
        let two = src.rfind('2').unwrap();
        // one cell
        assert_eq!(a.formatted_clean_text(&(one..one + 1)), "1");
        // one body row (both cells)
        assert_eq!(a.formatted_clean_text(&(one..two + 1)), "1\t2");
        // everything
        assert_eq!(a.formatted_clean_text(&(0..src.len())), "a\tb\n1\t2");
    }

    #[test]
    fn format_respects_readonly_table_in_formatted_view() {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut a = fmt_app(src);
        a.anchor = Some(2);
        a.cursor = 5;
        a.execute(Command::Bold);
        assert_eq!(a.buffer.text(), src, "table cells stay untouched");
    }

    #[test]
    fn wheel_scrolls_without_moving_cursor() {
        let text = (0..50).map(|i| format!("line {i}\n")).collect::<String>();
        let mut a = app_with(&text);
        a.view_rows = 10;
        a.handle(Action::Wheel(3));
        assert_eq!(a.scroll_row, 3);
        assert_eq!(a.cursor, 0);
        assert!(!a.follow_cursor);
    }

    #[test]
    fn tiny_terminal_does_not_draw_oversized_overlays() {
        let mut a = app_with("text");
        let mut screen = Screen::new(20, 6);

        a.focus = Focus::Dialog(Dialog::About);
        a.draw(&mut screen);
        assert!(screen.row_text(5).contains("Resize terminal"));

        a.focus = Focus::Menu(MenuState::new(0));
        a.draw(&mut screen);
        assert!(screen.row_text(5).contains("Resize terminal"));
    }
}
