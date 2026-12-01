//! Terminal front end: input routing, menus, dialogs, mouse, scrolling and
//! rendering.
//!
//! Every document change goes through the shared [`Editor`] in `mdcore`,
//! which owns the editing rules. [`App`] maps terminal actions to editor
//! commands and passes the geometry of the active view (cells).

use std::io;
use std::ops::Range;
use std::path::PathBuf;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use std::time::Instant;

use mdcore::editor::{EditCmd, Editor, Inline, Notice, Outcome};
use mdcore::geometry::cells::{CellMarkup, TAB_STOP, offset_at_visual_col, visual_col};
use mdcore::recovery::{Recovery, Snapshot};

use crate::clipboard::Clipboard;
use crate::config::{self, Config};
use crate::md::highlight::{self, Hl};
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
    /// The document and its editing state (shared core).
    pub ed: Editor,
    scroll_row: usize,
    scroll_col: usize,
    /// Text-area size from the last draw; used by paging and re-layout.
    view_rows: usize,
    view_cols: u16,
    /// Active color palette.
    pub theme: &'static Theme,
    /// Current input-routing destination.
    pub focus: Focus,
    /// Set after a confirmed quit request.
    pub want_quit: bool,
    status_msg: Option<String>,
    /// Markup-view highlight ranges of the source window `hl_range`,
    /// cached per buffer version (only text near the screen is highlighted).
    highlights: Vec<(Range<usize>, Hl)>,
    hl_version: u64,
    hl_range: Range<usize>,
    formatted: Formatted,
    markup: CellMarkup,
    clipboard: Clipboard,
    recovery: Recovery,
    /// Crashed sessions still to offer (newest last).
    orphans: Vec<Snapshot>,
    started: Instant,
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
        let (ed, is_new) = Editor::open_or_new(path)?;
        let cfg = config::load();
        // tests never touch the user's recovery folder
        let dir = if cfg!(test) {
            None
        } else {
            match mdcore::portable::mode().dir("mdperfect") {
                Some(d) => Some(d.join("recovery")),
                None => dirs::data_dir().map(|d| d.join("mdperfect").join("recovery")),
            }
        };
        let recovery = Recovery::new(dir);
        let mut orphans = recovery.find_orphans();
        orphans.reverse(); // pop() takes the newest first
        let mut app = App {
            ed,
            scroll_row: 0,
            scroll_col: 0,
            view_rows: 1,
            view_cols: 80,
            theme: theme::by_name(cfg.theme.as_deref().unwrap_or("")),
            focus: Focus::Editor,
            want_quit: false,
            status_msg: is_new.then(|| "New file".to_string()),
            highlights: Vec::new(),
            hl_version: u64::MAX,
            hl_range: 0..0,
            formatted: Formatted::new(),
            markup: CellMarkup::default(),
            clipboard: Clipboard::new(),
            follow_cursor: true,
            recovery,
            orphans,
            started: Instant::now(),
        };
        app.clipboard.keep = cfg.keep_clipboard.unwrap_or(true);
        if let Some(msg) = mdcore::portable::mode().message() {
            app.set_status(msg);
        }
        app.offer_next_orphan();
        Ok(app)
    }

    // ------------------------------------------------------------ crash recovery

    /// Shows the recovery prompt for the next crashed session, if any.
    fn offer_next_orphan(&mut self) {
        if let Some(snap) = self.orphans.pop() {
            self.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::recover(snap)));
        }
    }

    /// Writes a recovery snapshot when one is due. Returns how long the
    /// main loop may sleep before the next one is due.
    pub fn tick_recovery(&mut self) -> Option<std::time::Duration> {
        let now = self.started.elapsed().as_secs_f64();
        self.recovery
            .tick(&self.ed, now)
            .map(std::time::Duration::from_secs_f64)
    }

    /// Snapshot unsaved work immediately (terminal closing, panic).
    pub fn emergency_snapshot(&mut self) -> bool {
        self.recovery.snapshot_now(&self.ed)
    }

    /// Returns the non-empty selection as an ordered source-byte range.
    #[cfg(test)]
    fn sel_range(&self) -> Option<Range<usize>> {
        self.ed.sel_range()
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status_msg = Some(msg.into());
    }

    /// Runs one editor command with the geometry of the active view and
    /// shows its notice.
    fn run(&mut self, cmd: EditCmd) -> Outcome {
        self.formatted.width = self.view_cols;
        self.formatted.page_rows = self.view_rows;
        self.markup.page_rows = self.view_rows;
        let out = match self.ed.view {
            ViewMode::Markup => self.ed.exec(cmd, &mut self.markup),
            ViewMode::Formatted => self.ed.exec(cmd, &mut self.formatted),
        };
        if let Some(n) = &out.notice {
            self.status_msg = Some(n.text());
        }
        out
    }

    /// True when the caret/selection is editable in the active view; shows
    /// the read-only hint otherwise.
    fn editable(&mut self) -> bool {
        self.formatted.width = self.view_cols;
        let res = match self.ed.view {
            ViewMode::Markup => self.ed.check_editable(&mut self.markup),
            ViewMode::Formatted => self.ed.check_editable(&mut self.formatted),
        };
        match res {
            Ok(()) => true,
            Err(n) => {
                self.set_status(n.text());
                false
            }
        }
    }

    // ------------------------------------------------------------ input routing

    /// Routes one semantic input action through the active focus state.
    pub fn handle(&mut self, action: Action) {
        // a mouse release or move (Action::None) comes right after the
        // click that showed a message: keep the message for those
        if !matches!(action, Action::None | Action::Resize(..)) {
            self.status_msg = None;
        }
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
        match action {
            Action::None | Action::Resize(..) => {}
            Action::Insert(c) => {
                self.run(EditCmd::Insert(c.to_string()));
            }
            Action::Enter => {
                self.run(EditCmd::Enter);
            }
            Action::Tab => {
                self.run(EditCmd::Tab);
            }
            Action::Backspace => {
                self.run(EditCmd::Backspace);
            }
            Action::Delete => {
                self.run(EditCmd::Delete);
            }
            Action::Move { motion, select } => {
                // paging scrolls the viewport along with the caret
                let page = self.view_rows.max(1);
                match (motion, self.ed.view) {
                    (Motion::PageUp, ViewMode::Markup) => {
                        self.scroll_row = self.scroll_row.saturating_sub(page)
                    }
                    (Motion::PageDown, ViewMode::Markup) => self.scroll_row += page,
                    (Motion::PageUp, ViewMode::Formatted) => {
                        self.formatted.scroll = self.formatted.scroll.saturating_sub(page)
                    }
                    (Motion::PageDown, ViewMode::Formatted) => self.formatted.scroll += page,
                    _ => {}
                }
                self.run(EditCmd::Move { motion, select });
            }
            Action::Undo => {
                self.run(EditCmd::Undo);
            }
            Action::Redo => {
                self.run(EditCmd::Redo);
            }
            Action::SelectAll => {
                self.run(EditCmd::SelectAll);
            }
            Action::Escape => self.ed.anchor = None,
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
            Action::PasteText(text) => self.terminal_paste(text),
            Action::CopyBlock => self.do_copy_block(),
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
        let buf = &self.ed.buffer;
        match self.ed.view {
            ViewMode::Markup => {
                let line = (self.scroll_row + row).min(buf.line_count() - 1);
                buf.line_start(line)
                    + offset_at_visual_col(buf.line(line), self.scroll_col + x as usize)
            }
            ViewMode::Formatted => {
                let doc = self.ed.doc();
                self.formatted
                    .ensure_doc(&self.ed.buffer, &doc, self.view_cols);
                self.formatted
                    .offset_at(self.ed.buffer.text(), self.formatted.scroll + row, x)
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
        let offset = self.offset_at_screen(x, y);
        self.ed.click(offset, select);
    }

    fn editor_drag(&mut self, x: u16, y: u16) {
        if y == 0 || y as usize > self.view_rows {
            return;
        }
        let offset = self.offset_at_screen(x, y);
        self.ed.drag_to(offset);
    }

    fn wheel(&mut self, delta: i16) {
        match self.ed.view {
            ViewMode::Markup => {
                let max = self.ed.buffer.line_count().saturating_sub(1);
                self.scroll_row =
                    (self.scroll_row as isize + delta as isize).clamp(0, max as isize) as usize;
            }
            ViewMode::Formatted => {
                let doc = self.ed.doc();
                self.formatted
                    .ensure_doc(&self.ed.buffer, &doc, self.view_cols);
                let max = self.formatted.line_count().saturating_sub(1);
                self.formatted.scroll = (self.formatted.scroll as isize + delta as isize)
                    .clamp(0, max as isize) as usize;
            }
        }
    }

    // ------------------------------------------------------------ clipboard

    /// The selection as the user sees it: raw source in markup view,
    /// clean display text in formatted view.
    #[cfg(test)]
    fn selection_text(&mut self, sel: &Range<usize>) -> String {
        self.ed.selection_text(sel)
    }

    #[cfg(test)]
    fn formatted_clean_text(&mut self, sel: &Range<usize>) -> String {
        self.ed.clean_text(sel)
    }

    fn do_copy(&mut self) {
        let out = self.run(EditCmd::Copy);
        if let Some(clip) = out.clipboard {
            match self.clipboard.set(&clip) {
                Ok(()) => self.set_status("Copied to clipboard"),
                Err(e) => self.set_status(format!("Copy failed: {e}")),
            }
        }
    }

    fn do_copy_block(&mut self) {
        let out = self.run(EditCmd::CopyCodeBlock);
        if let Some(clip) = out.clipboard {
            match self.clipboard.set(&clip) {
                Ok(()) => self.set_status("Code block copied"),
                Err(e) => self.set_status(format!("Copy failed: {e}")),
            }
        }
    }

    fn do_cut(&mut self) {
        let out = self.run(EditCmd::Cut);
        if let Some(clip) = out.clipboard {
            match self.clipboard.set(&clip) {
                Ok(()) => self.set_status("Cut to clipboard"),
                Err(e) => {
                    // the text never reached the clipboard: put it back
                    self.run(EditCmd::Undo);
                    self.set_status(format!("Cut failed: {e}"));
                }
            }
        }
    }

    /// Ctrl+V / Edit → Paste: the clipboard's HTML comes in as Markdown
    /// when it has structure (see [`EditCmd::PasteHtml`]).
    fn do_paste(&mut self) {
        match self.clipboard.get() {
            Some(text) => {
                let cmd = match self.clipboard.get_html() {
                    Some(html) => EditCmd::PasteHtml { text, html },
                    None => EditCmd::Paste(text),
                };
                self.run(cmd);
            }
            None => self.set_status("Clipboard is empty or unavailable"),
        }
    }

    fn do_paste_plain(&mut self) {
        match self.clipboard.get() {
            Some(t) => {
                self.run(EditCmd::PastePlain(t));
            }
            None => self.set_status("Clipboard is empty or unavailable"),
        }
    }

    /// A terminal paste carries text only. When it is the text on the
    /// local clipboard, that clipboard's HTML is used too.
    fn terminal_paste(&mut self, text: String) {
        let html = match self.clipboard.get() {
            Some(clip) if same_lines(&clip, &text) => self.clipboard.get_html(),
            _ => None,
        };
        let cmd = match html {
            Some(html) => EditCmd::PasteHtml { text, html },
            None => EditCmd::Paste(text),
        };
        self.run(cmd);
    }

    // ------------------------------------------------------------ find/replace

    /// A Find/Replace dialog seeded with the current selection (when it is
    /// a short single line) or the remembered query/replacement/case.
    fn find_dialog_prefilled(&mut self, with_replace: bool) -> FindDialog {
        let (query, case, replacement) = self.ed.find_seed();
        let mut dlg = FindDialog::new(with_replace, &query);
        dlg.match_case = case;
        dlg.replace = dialogs::TextInput::new(replacement);
        dlg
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
        if f.with_replace {
            self.ed.last_replace = replacement.clone();
        }
        match button {
            0 => {
                let out = self.run(EditCmd::Find { query, match_case });
                let found = !matches!(out.notice, Some(Notice::NotFound(_)));
                if f.with_replace || !found {
                    self.focus = Focus::Dialog(Dialog::Find(f));
                }
            }
            1 => {
                self.run(EditCmd::ReplaceOne {
                    query,
                    replacement,
                    match_case,
                });
                self.focus = Focus::Dialog(Dialog::Find(f));
            }
            2 => {
                self.run(EditCmd::ReplaceAll {
                    query,
                    replacement,
                    match_case,
                });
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
                    keep_clipboard: self.clipboard.keep,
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
                Some((cols, rows)) => {
                    self.run(EditCmd::InsertTable { cols, rows });
                }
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
                self.run(EditCmd::InsertGlyph(b.selected().to_string()));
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
                // Esc = Cancel for discard; back to Save As for overwrite;
                // Later for recovery (the snapshot stays for next time)
                match c.kind {
                    ConfirmKind::Overwrite { prev, .. } => {
                        self.focus = Focus::Dialog(Dialog::File(*prev))
                    }
                    ConfirmKind::Recover(_) => self.offer_next_orphan(),
                    ConfirmKind::Discard { .. } => {}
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
            ConfirmKind::Recover(snap) => {
                match button {
                    0 => {
                        let view = self.ed.view;
                        self.ed = Editor::from_recovered(&snap.text, snap.path.clone(), snap.eol);
                        if !self.ed.is_yaml() {
                            self.ed.view = view;
                        }
                        self.reset_view();
                        self.recovery.remove(&snap);
                        self.set_status(format!("Recovered {} — save to keep it", snap.name()));
                    }
                    1 => self.recovery.remove(&snap),
                    _ => {} // Later: keep the files for the next start
                }
                self.offer_next_orphan();
            }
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
                if target.exists() && Some(&target) != self.ed.path.as_ref() {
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
                if self.ed.modified {
                    self.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::discard(
                        &self.ed.doc_name(),
                        After::New,
                    )));
                } else {
                    self.new_file();
                }
            }
            Command::Open => {
                if self.ed.modified {
                    self.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::discard(
                        &self.ed.doc_name(),
                        After::ShowOpen,
                    )));
                } else {
                    self.show_open();
                }
            }
            Command::Save => {
                if self.ed.path.is_some() {
                    self.save();
                } else {
                    self.show_save_as(After::None);
                }
            }
            Command::SaveAs => self.show_save_as(After::None),
            Command::Exit => {
                if self.ed.modified {
                    self.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::discard(
                        &self.ed.doc_name(),
                        After::Exit,
                    )));
                } else {
                    self.want_quit = true;
                }
            }
            Command::Undo => {
                self.run(EditCmd::Undo);
            }
            Command::Redo => {
                self.run(EditCmd::Redo);
            }
            Command::SelectAll => {
                self.run(EditCmd::SelectAll);
            }
            Command::Cut => self.do_cut(),
            Command::Copy => self.do_copy(),
            Command::CopyBlock => self.do_copy_block(),
            Command::PastePlain => self.do_paste_plain(),
            Command::Paste => self.do_paste(),
            Command::Find => {
                let dlg = self.find_dialog_prefilled(false);
                self.focus = Focus::Dialog(Dialog::Find(dlg));
            }
            Command::Replace => {
                let dlg = self.find_dialog_prefilled(true);
                self.focus = Focus::Dialog(Dialog::Find(dlg));
            }
            Command::FindNext => {
                let out = self.run(EditCmd::FindNext);
                if out.notice == Some(Notice::NoSearch) {
                    self.status_msg = None;
                    let dlg = self.find_dialog_prefilled(false);
                    self.focus = Focus::Dialog(Dialog::Find(dlg));
                }
            }
            Command::ToggleView => {
                self.run(EditCmd::ToggleView);
            }
            Command::ThemeToggle => {
                self.theme = if self.theme.name == DOS_BLUE.name {
                    &TERMINAL_NATIVE
                } else {
                    theme::dos_blue()
                };
                config::save(&Config {
                    theme: Some(self.theme.name.to_string()),
                    ..config::load()
                });
                self.set_status(format!("Theme: {}", self.theme.name));
            }
            Command::KeepClipboardToggle => {
                let keep = !self.clipboard.keep;
                self.clipboard.keep = keep;
                // tests never touch the user's settings
                if !cfg!(test) {
                    config::save(&Config {
                        keep_clipboard: Some(keep),
                        ..config::load()
                    });
                }
                self.set_status(format!(
                    "Keep Copy After Exit: {}",
                    if keep { "On" } else { "Off" }
                ));
            }
            Command::About => self.focus = Focus::Dialog(Dialog::About),
            Command::Bold => self.inline(Inline::Bold),
            Command::Italic => self.inline(Inline::Italic),
            Command::BoldItalic => self.inline(Inline::BoldItalic),
            Command::Strike => self.inline(Inline::Strike),
            Command::InlineCode => self.inline(Inline::Code),
            Command::Heading(level) => {
                self.run(EditCmd::Heading(level));
            }
            Command::InsertTable => {
                if self.editable() {
                    self.focus = Focus::Dialog(Dialog::Table(TableDialog::new()));
                }
            }
            Command::InsertRule => {
                self.run(EditCmd::InsertRule);
            }
            Command::InsertLink => {
                self.run(EditCmd::InsertLink);
            }
            Command::InsertCodeBlock => {
                self.run(EditCmd::InsertCodeBlock);
            }
            Command::BoxChars => {
                self.focus = Focus::Dialog(Dialog::BoxChars(BoxCharsDialog::new()))
            }
            Command::TreeTemplate => {
                self.run(EditCmd::InsertTree);
            }
            Command::SelectionToTree => {
                self.run(EditCmd::SelectionToTree);
            }
            Command::LineEndings => {
                self.run(EditCmd::ToggleLineEndings);
            }
        }
    }

    fn inline(&mut self, style: Inline) {
        self.run(EditCmd::Inline(style));
    }

    // ------------------------------------------------------------ files

    fn do_after(&mut self, after: After) {
        match after {
            After::None => {}
            After::New => self.new_file(),
            After::ShowOpen => self.show_open(),
            After::Exit => {
                // saved or deliberately discarded: nothing to recover
                self.recovery.discard();
                self.want_quit = true;
            }
        }
    }

    fn start_dir(&self) -> PathBuf {
        self.ed
            .path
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
        let name = self.ed.doc_name();
        let suggested = if self.ed.path.is_some() {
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

    fn reset_view(&mut self) {
        self.scroll_row = 0;
        self.scroll_col = 0;
        self.formatted.scroll = 0;
        self.hl_version = u64::MAX;
    }

    fn new_file(&mut self) {
        self.ed.new_doc();
        self.reset_view();
        self.set_status("New file");
    }

    fn open_file(&mut self, path: PathBuf) {
        match self.ed.load(path) {
            Ok(()) => {
                self.reset_view();
                self.set_status(self.ed.open_message());
            }
            Err(e) => self.set_status(format!("Open failed: {e}")),
        }
    }

    /// Saves to the current path or opens Save As for an untitled document.
    pub fn save(&mut self) {
        if let Some(path) = self.ed.path.clone() {
            self.write_to(path, After::None);
        } else {
            self.show_save_as(After::None);
        }
    }

    /// Save the buffer to `path`; on success adopt the path and continue `after`.
    fn write_to(&mut self, path: PathBuf, after: After) {
        match self.ed.save_to(path) {
            Ok(()) => {
                self.hl_version = u64::MAX; // adopting a path can change YAML/MD mode
                self.set_status(format!("Saved {}", self.ed.doc_name()));
                self.do_after(after);
            }
            Err(e) => self.set_status(format!("Save failed: {e}")),
        }
    }

    /// "Save" chosen from an unsaved-changes prompt: save (asking for a
    /// name if needed), then continue with `after`.
    fn save_then(&mut self, after: After) {
        if let Some(path) = self.ed.path.clone() {
            self.write_to(path, after);
        } else {
            self.show_save_as(after);
        }
    }

    // ------------------------------------------------------------ scrolling

    fn ensure_visible(&mut self, view_cols: usize, view_rows: usize) {
        let buf = &self.ed.buffer;
        let line = buf.line_of(self.ed.cursor);
        let max_top = buf.line_count().saturating_sub(view_rows);
        self.scroll_row = self.scroll_row.min(max_top);
        if line < self.scroll_row {
            self.scroll_row = line;
        } else if line >= self.scroll_row + view_rows {
            self.scroll_row = line + 1 - view_rows;
        }
        let vcol = visual_col(buf.line(line), self.ed.cursor - buf.line_start(line));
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
        let caret = match self.ed.view {
            ViewMode::Markup => {
                if self.follow_cursor {
                    self.ensure_visible(w as usize, view_rows);
                }
                self.ensure_highlights(view_rows);
                self.draw_text_area(screen, 1, w, view_rows);
                // keep the hidden formatted layout current (one small
                // incremental step per edit), so Ctrl+W does not lay out
                // the whole document again
                if self.formatted.has_layout(w) {
                    let doc = self.ed.doc();
                    self.formatted.ensure_doc(&self.ed.buffer, &doc, w);
                }
                let buf = &self.ed.buffer;
                let line = buf.line_of(self.ed.cursor);
                let col = visual_col(buf.line(line), self.ed.cursor - buf.line_start(line));
                let row = line as isize - self.scroll_row as isize;
                let x = col as isize - self.scroll_col as isize;
                ((0..view_rows as isize).contains(&row) && (0..w as isize).contains(&x))
                    .then(|| (x as u16, row as u16 + 1))
            }
            ViewMode::Formatted => {
                let doc = self.ed.doc();
                self.formatted.ensure_doc(&self.ed.buffer, &doc, w);
                if self.follow_cursor {
                    self.formatted
                        .ensure_visible(self.ed.buffer.text(), self.ed.cursor, view_rows);
                }
                self.formatted.draw(
                    screen,
                    self.theme,
                    self.ed.buffer.text(),
                    self.ed.sel_range(),
                    1,
                    view_rows,
                );
                let (row, col) = self
                    .formatted
                    .visual_of(self.ed.buffer.text(), self.ed.cursor);
                let vrow = row as isize - self.formatted.scroll as isize;
                ((0..view_rows as isize).contains(&vrow) && col < w).then(|| (col, vrow as u16 + 1))
            }
        };

        let buf = &self.ed.buffer;
        let line = buf.line_of(self.ed.cursor);
        let col = visual_col(buf.line(line), self.ed.cursor - buf.line_start(line));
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
                modified: self.ed.modified,
                view_label: if self.ed.is_yaml() {
                    "YAML"
                } else {
                    match self.ed.view {
                        ViewMode::Markup => "MARKUP",
                        ViewMode::Formatted => "FORMATTED",
                    }
                },
                eol_label: self.ed.line_ending_label(),
            },
        );

        // hardware cursor: editor caret, dialog field caret, or hidden
        let keep_clipboard = self.clipboard.keep;
        match &mut self.focus {
            Focus::Editor => screen.set_cursor(caret),
            Focus::Menu(ms) if !overlay_too_small => {
                let theme = self.theme;
                let ctx = MenuCtx {
                    theme_name: theme.name,
                    keep_clipboard,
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

    /// Highlights the source around the visible markup lines. A keystroke
    /// re-highlights only this window (cut at safe block boundaries, so it
    /// matches a whole-document pass), not the whole document.
    fn ensure_highlights(&mut self, view_rows: usize) {
        /// Lines highlighted above and below the screen, so scrolling a
        /// little does not need a new pass.
        const MARGIN: usize = 200;
        let buf = &self.ed.buffer;
        let last = buf.line_count() - 1;
        let first_vis = self.scroll_row.min(last);
        let last_vis = (self.scroll_row + view_rows).min(last);
        let vis = buf.line_start(first_vis)..buf.line_range(last_vis).end;
        if self.hl_version == buf.version()
            && self.hl_range.start <= vis.start
            && vis.end <= self.hl_range.end
        {
            return;
        }
        let start = buf.line_start(first_vis.saturating_sub(MARGIN));
        let end = buf.line_range((last_vis + MARGIN).min(last)).end;
        let window = if self.ed.is_yaml() {
            start..end
        } else {
            let blocks = self.ed.blocks();
            highlight::safe_window(self.ed.buffer.text(), &blocks, start, end)
        };
        let text = self.ed.buffer.text();
        self.highlights = if self.ed.is_yaml() {
            crate::md::yaml::yaml_highlights(text, window.clone())
        } else {
            highlight::highlights_range(text, window.clone())
        };
        self.hl_range = window;
        self.hl_version = self.ed.buffer.version();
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
        let sel = self.ed.sel_range();
        let buf = &self.ed.buffer;
        for r in 0..rows {
            let y = y0 + r as u16;
            screen.fill(0, y, w, " ", self.theme.text);
            let li = self.scroll_row + r;
            if li >= buf.line_count() {
                continue;
            }
            let range = buf.line_range(li);
            let line = buf.line(li);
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
                && range.end < buf.len()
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

/// True when two texts differ only in their line ends: a terminal paste
/// can carry "\n", "\r\n" or "\r" (Terminal.app) for the clipboard's "\n".
fn same_lines(a: &str, b: &str) -> bool {
    let lines = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");
    lines(a) == lines(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with(text: &str) -> App {
        let mut a = App::new(None).unwrap();
        a.ed = Editor::from_text(text);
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
        a.ed.anchor = Some(0);
        a.ed.cursor = 5;
        a.handle(Action::Insert('X'));
        assert_eq!(a.ed.buffer.text(), "X world");
        assert_eq!(a.ed.cursor, 1);
        a.handle(Action::Undo);
        assert_eq!(a.ed.buffer.text(), "hello world");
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
        assert_eq!(a.ed.cursor, 0);
    }

    #[test]
    fn vertical_move_keeps_goal_column() {
        let mut a = app_with("abcdef\nab\nabcdef");
        a.ed.cursor = 4; // col 4 on line 0
        a.handle(Action::Move {
            motion: Motion::Down,
            select: false,
        });
        assert_eq!(a.ed.cursor, 9); // clamped to end of "ab"
        a.handle(Action::Move {
            motion: Motion::Down,
            select: false,
        });
        assert_eq!(a.ed.cursor, 14); // back at col 4 on line 2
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
        assert_eq!(a.ed.buffer.text(), "x");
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
        assert_eq!(a.ed.buffer.text(), "");
        assert!(a.ed.path.is_none());
    }

    // -------------------------------------------------- formatted editing

    fn fmt_app(text: &str) -> App {
        let mut a = app_with(text);
        a.ed.view = ViewMode::Formatted;
        a
    }

    #[test]
    fn typing_at_end_of_bold_word_stays_bold() {
        let src = "a **bold** c\n";
        let mut a = fmt_app(src);
        a.ed.cursor = src.find("bold").unwrap() + 4; // after 'd', inside "**"
        a.handle(Action::Insert('X'));
        assert_eq!(a.ed.buffer.text(), "a **boldX** c\n");
    }

    #[test]
    fn typing_at_start_of_bold_word_is_not_bold() {
        let src = "a **bold** c\n";
        let mut a = fmt_app(src);
        a.ed.cursor = src.find("**").unwrap(); // canonical left edge
        a.handle(Action::Insert('Y'));
        assert_eq!(a.ed.buffer.text(), "a Y**bold** c\n");
    }

    #[test]
    fn enter_mid_list_continues_with_marker() {
        let src = "- one\n- two\n";
        let mut a = fmt_app(src);
        a.ed.cursor = 5; // end of "one"
        a.handle(Action::Enter);
        assert_eq!(a.ed.buffer.text(), "- one\n- \n- two\n");
        assert_eq!(a.ed.cursor, 8); // after the new "- "
        // Enter again on the now-empty item exits the list: the caret is on
        // an empty line between two blank lines
        a.handle(Action::Enter);
        assert_eq!(a.ed.buffer.text(), "- one\n\n\n\n- two\n");
        a.handle(Action::Insert('x'));
        assert_eq!(a.ed.buffer.text(), "- one\n\nx\n\n- two\n");
    }

    #[test]
    fn enter_in_paragraph_starts_new_paragraph() {
        let src = "hello world\n";
        let mut a = fmt_app(src);
        a.ed.cursor = 5;
        a.handle(Action::Enter);
        assert_eq!(a.ed.buffer.text(), "hello\n\n world\n");
    }

    #[test]
    fn enter_in_quote_continues_quote() {
        let src = "> quoted text\n";
        let mut a = fmt_app(src);
        a.ed.cursor = src.len() - 1;
        a.handle(Action::Enter);
        assert_eq!(a.ed.buffer.text(), "> quoted text\n> \n");
    }

    #[test]
    fn backspace_deletes_visible_grapheme_skipping_delimiters() {
        let src = "a **bold** c\n";
        let mut a = fmt_app(src);
        a.ed.cursor = src.find("bold").unwrap() + 4; // after 'd'
        a.handle(Action::Backspace);
        assert_eq!(a.ed.buffer.text(), "a **bol** c\n");
    }

    #[test]
    fn backspace_at_paragraph_start_joins_blocks() {
        let src = "para one\n\npara two\n";
        let mut a = fmt_app(src);
        a.ed.cursor = 10; // 'p' of "para two"
        a.handle(Action::Backspace);
        assert_eq!(a.ed.buffer.text(), "para onepara two\n");
        assert_eq!(a.ed.cursor, 8);
    }

    #[test]
    fn backspace_at_item_start_removes_marker() {
        let src = "- one\n- two\n";
        let mut a = fmt_app(src);
        a.ed.cursor = 8; // 't' of "two"
        a.handle(Action::Backspace);
        assert_eq!(a.ed.buffer.text(), "- one\ntwo\n");
    }

    #[test]
    fn table_is_read_only_in_formatted_view() {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut a = fmt_app(src);
        a.ed.cursor = 2; // inside header cell "a"
        a.handle(Action::Insert('x'));
        assert_eq!(a.ed.buffer.text(), src, "table should not change");
        a.handle(Action::Backspace);
        assert_eq!(a.ed.buffer.text(), src);
    }

    #[test]
    fn formatted_up_skips_unaddressable_blank_line() {
        let src = "above\n\nbelow\n";
        let mut a = fmt_app(src);
        a.ed.cursor = src.find("below").unwrap();

        a.handle(Action::Move {
            motion: Motion::Up,
            select: false,
        });

        assert_eq!(a.ed.cursor, src.find("above").unwrap());
    }

    #[test]
    fn formatted_down_skips_table_header_separator() {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut a = fmt_app(src);
        a.ed.cursor = src.find('a').unwrap();

        a.handle(Action::Move {
            motion: Motion::Down,
            select: false,
        });

        assert_eq!(a.ed.cursor, src.find('1').unwrap());
    }

    #[test]
    fn undo_works_across_view_toggles() {
        let src = "plain text\n";
        let mut a = fmt_app(src);
        a.ed.cursor = 5;
        a.handle(Action::Insert('X'));
        assert_eq!(a.ed.buffer.text(), "plainX text\n");
        a.handle(Action::ToggleView); // now markup
        a.handle(Action::Undo);
        assert_eq!(a.ed.buffer.text(), "plain text\n");
        assert_eq!(a.ed.cursor, 5);
    }

    #[test]
    fn typing_in_empty_formatted_document() {
        let mut a = fmt_app("");
        a.handle(Action::Insert('h'));
        a.handle(Action::Insert('i'));
        assert_eq!(a.ed.buffer.text(), "hi");
    }

    // -------------------------------------------------- M6: copy/find/mouse

    #[test]
    fn formatted_copy_strips_syntax_markup_copy_keeps_it() {
        let src = "some **bold** text\n";
        let mut a = fmt_app(src);
        let sel = 0..src.len() - 1;
        assert_eq!(a.formatted_clean_text(&sel), "some bold text");
        a.ed.view = ViewMode::Markup;
        assert_eq!(a.selection_text(&sel), "some **bold** text");
    }

    #[test]
    fn terminal_paste_of_own_copy_keeps_the_markdown() {
        let src = "some **bold** text\n\n";
        let mut a = fmt_app(src);
        a.ed.anchor = Some(5);
        a.ed.cursor = 13;
        let clip = a.run(EditCmd::Copy).clipboard.unwrap();
        assert_eq!(clip.plain, "bold");
        a.ed.view = ViewMode::Markup;
        a.ed.anchor = None;
        a.ed.cursor = src.len();
        a.handle(Action::PasteText("bold".into()));
        assert_eq!(a.ed.buffer.text(), "some **bold** text\n\n**bold**");
    }

    #[test]
    fn a_terminal_paste_matches_the_clipboard_with_any_line_ends() {
        // Terminal.app sends "\r", Windows terminals "\r\n"
        assert!(same_lines("a\nb\n", "a\rb\r"));
        assert!(same_lines("a\nb", "a\r\nb"));
        assert!(same_lines("a\r\nb", "a\rb"));
        assert!(!same_lines("a\nb", "a b"));
        assert!(!same_lines("a\n\nb", "a\nb"));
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
        a.ed.anchor = Some(0);
        a.ed.cursor = 5;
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
        assert_eq!(a.ed.buffer.text(), "x bar y bar z\n");
        a.handle(Action::Escape); // close dialog
        a.handle(Action::Undo);
        assert_eq!(a.ed.buffer.text(), "x bar y foo z\n");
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
        assert_eq!(a.ed.cursor, 2);
        assert_eq!(a.sel_range(), None); // zero-width seed
        a.handle(Action::Drag { x: 3, y: 2 });
        assert_eq!(a.ed.cursor, 9); // 'l' of world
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
        a.ed.anchor = Some(0);
        a.ed.cursor = 5;
        a.execute(Command::Bold);
        assert_eq!(a.ed.buffer.text(), "**hello** world");
        assert_eq!(a.sel_range(), Some(2..7)); // selection follows the word
        a.handle(Action::Undo);
        assert_eq!(a.ed.buffer.text(), "hello world");
    }

    #[test]
    fn bold_unwraps_when_selection_includes_delimiters() {
        let mut a = app_with("**hello** world");
        a.ed.anchor = Some(0);
        a.ed.cursor = 9; // "**hello**"
        a.execute(Command::Bold);
        assert_eq!(a.ed.buffer.text(), "hello world");
        assert_eq!(a.sel_range(), Some(0..5));
    }

    #[test]
    fn bold_toggle_twice_round_trips_in_both_views() {
        // markup view: Ctrl+B keeps the selection, so a second press undoes
        let mut a = app_with("hello world");
        a.ed.anchor = Some(0);
        a.ed.cursor = 5;
        a.handle(Action::Bold);
        assert_eq!(a.ed.buffer.text(), "**hello** world");
        a.handle(Action::Bold); // selection auto-follows the word
        assert_eq!(a.ed.buffer.text(), "hello world");
        a.handle(Action::Bold);
        assert_eq!(a.ed.buffer.text(), "**hello** world");

        // formatted view, including a selection whose left edge resolves
        // before the delimiters (boundary rule)
        let mut a = fmt_app("**hello** world");
        a.ed.anchor = Some(0); // canonical "left of the run" offset
        a.ed.cursor = 7;
        a.handle(Action::Bold);
        assert_eq!(a.ed.buffer.text(), "hello world");
        a.handle(Action::Bold);
        assert_eq!(a.ed.buffer.text(), "**hello** world");
    }

    #[test]
    fn bold_on_inner_text_of_bold_run_unbolds() {
        let mut a = app_with("**hello** world");
        a.ed.anchor = Some(2);
        a.ed.cursor = 7; // exactly the inner "hello"
        a.execute(Command::Bold);
        assert_eq!(a.ed.buffer.text(), "hello world");
        assert_eq!(a.sel_range(), Some(0..5));
    }

    #[test]
    fn bold_on_smaller_part_splits_the_run() {
        let mut a = app_with("**abcdef** x");
        a.ed.anchor = Some(4);
        a.ed.cursor = 6; // "cd" inside the bold run
        a.execute(Command::Bold);
        assert_eq!(a.ed.buffer.text(), "**ab**cd**ef** x");
        assert_eq!(a.sel_range(), Some(6..8)); // "cd" still selected
    }

    #[test]
    fn bold_split_keeps_whitespace_outside_delimiters() {
        let mut a = app_with("**ab cd**");
        a.ed.anchor = Some(4); // includes the space before "cd"
        a.ed.cursor = 7;
        a.execute(Command::Bold);
        assert_eq!(a.ed.buffer.text(), "**ab** cd");
    }

    #[test]
    fn bold_on_bigger_selection_absorbs_the_run() {
        let mut a = app_with("aa **bold** cc");
        a.ed.anchor = Some(0);
        a.ed.cursor = 7; // "aa **bo" — cuts into the run
        a.execute(Command::Bold);
        assert_eq!(a.ed.buffer.text(), "**aa bold** cc");
        let sel = a.sel_range().unwrap();
        assert_eq!(&a.ed.buffer.text()[sel], "aa bold");
    }

    #[test]
    fn bold_over_whole_line_with_inner_bold_merges() {
        let mut a = app_with("a **b** c");
        a.ed.anchor = Some(0);
        a.ed.cursor = 9;
        a.execute(Command::Bold);
        assert_eq!(a.ed.buffer.text(), "**a b c**");
    }

    #[test]
    fn italic_toggle_inside_bold_italic_keeps_bold() {
        let mut a = app_with("***x***");
        a.ed.anchor = Some(0);
        a.ed.cursor = 7;
        a.execute(Command::Italic);
        assert_eq!(a.ed.buffer.text(), "**x**");
    }

    #[test]
    fn italic_wrap_does_not_strip_bold_stars() {
        let mut a = app_with("a **b** c");
        a.ed.anchor = Some(0);
        a.ed.cursor = 9;
        a.execute(Command::Italic);
        assert_eq!(a.ed.buffer.text(), "*a **b** c*");
    }

    #[test]
    fn bold_without_selection_inserts_pair_caret_inside() {
        let mut a = app_with("ab");
        a.ed.cursor = 1;
        a.handle(Action::Bold); // Ctrl+B
        assert_eq!(a.ed.buffer.text(), "a****b");
        assert_eq!(a.ed.cursor, 3); // between the pairs
        a.handle(Action::Insert('x'));
        assert_eq!(a.ed.buffer.text(), "a**x**b");
    }

    #[test]
    fn heading_set_change_and_remove() {
        let mut a = app_with("title line\nbody\n");
        a.ed.cursor = 3;
        a.execute(Command::Heading(2));
        assert_eq!(a.ed.buffer.text(), "## title line\nbody\n");
        a.execute(Command::Heading(1));
        assert_eq!(a.ed.buffer.text(), "# title line\nbody\n");
        a.execute(Command::Heading(0));
        assert_eq!(a.ed.buffer.text(), "title line\nbody\n");
    }

    #[test]
    fn insert_table_via_dialog() {
        let mut a = app_with("before");
        a.ed.cursor = 6;
        a.execute(Command::InsertTable);
        assert!(matches!(a.focus, Focus::Dialog(Dialog::Table(_))));
        a.handle(Action::Enter); // defaults: 2x2
        let t = a.ed.buffer.text();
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
        a.ed.anchor = Some(0);
        a.ed.cursor = src.len();
        a.execute(Command::SelectionToTree);
        let expected = "```text\nsrc/\n├── main.rs\n├── ui/\n│   └── menu.rs\n└── lib.rs\n```\n";
        assert_eq!(a.ed.buffer.text(), expected);
    }

    #[test]
    fn line_endings_rotate_and_apply_on_save() {
        use mdcore::editor::Eol;
        let mut a = app_with("a\nb\n");
        a.ed.eol = Eol::Lf;
        let dir = std::env::temp_dir().join("mdperfect_eol_test.md");
        a.ed.path = Some(dir.clone());
        for (label, bytes) in [("CRLF", "a\r\nb\r\n"), ("CR", "a\rb\r"), ("LF", "a\nb\n")] {
            a.execute(Command::LineEndings);
            assert_eq!(a.ed.line_ending_label(), label);
            assert!(a.ed.modified);
            assert!(a.status_msg.as_deref().is_some_and(|m| m.contains(label)));
            a.save();
            assert_eq!(std::fs::read_to_string(&dir).unwrap(), bytes);
        }
        let _ = std::fs::remove_file(dir);
    }

    #[test]
    fn message_stays_after_a_mouse_release() {
        let mut a = app_with("a\n");
        a.set_status("Line endings: CRLF");
        // the release of the click on the menu item, then a mouse move
        a.handle(Action::None);
        a.handle(Action::None);
        assert_eq!(a.status_msg.as_deref(), Some("Line endings: CRLF"));
        // the next key clears it
        a.handle(Action::Move {
            motion: Motion::Right,
            select: false,
        });
        assert_eq!(a.status_msg, None);
    }

    #[test]
    fn box_chars_dialog_inserts_at_cursor() {
        let mut a = app_with("ab");
        a.ed.cursor = 1;
        a.execute(Command::BoxChars);
        a.handle(Action::Move {
            motion: Motion::Right,
            select: false,
        }); // select '│'
        a.handle(Action::Enter);
        assert_eq!(a.ed.buffer.text(), "a│b");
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
        a.ed.cursor = 2; // inside header cell "a"
        a.execute(Command::InsertRule);
        assert_eq!(a.ed.buffer.text(), src, "rule must not split a table");
        a.execute(Command::InsertCodeBlock);
        assert_eq!(a.ed.buffer.text(), src);
        a.execute(Command::TreeTemplate);
        assert_eq!(a.ed.buffer.text(), src);
        a.execute(Command::InsertTable);
        assert!(
            matches!(a.focus, Focus::Editor),
            "table dialog refuses to open"
        );
        assert_eq!(a.ed.buffer.text(), src);
        // box chars: dialog opens (harmless) but Enter must not edit
        a.execute(Command::BoxChars);
        a.handle(Action::Enter);
        assert_eq!(a.ed.buffer.text(), src);
        // selection-to-tree over table content
        a.handle(Action::Escape);
        a.ed.anchor = Some(2);
        a.ed.cursor = 6;
        a.execute(Command::SelectionToTree);
        assert_eq!(a.ed.buffer.text(), src);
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
        a.ed.anchor = Some(2);
        a.ed.cursor = 5;
        a.execute(Command::Bold);
        assert_eq!(a.ed.buffer.text(), src, "table cells stay untouched");
    }

    #[test]
    fn keep_copy_after_exit_toggles() {
        let mut a = app_with("text");
        assert!(a.clipboard.keep, "on by default");
        a.execute(Command::KeepClipboardToggle);
        assert!(!a.clipboard.keep);
        assert_eq!(a.status_msg.as_deref(), Some("Keep Copy After Exit: Off"));
        a.execute(Command::KeepClipboardToggle);
        assert!(a.clipboard.keep);
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            id: "1-1".into(),
            path: Some(PathBuf::from("notes.md")),
            eol: mdcore::editor::Eol::Crlf,
            saved_at: 0,
            text: "recovered text\n".into(),
        }
    }

    #[test]
    fn recovery_prompt_restore_brings_the_work_back() {
        let mut a = app_with("current");
        a.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::recover(snapshot())));
        a.handle(Action::Insert('r'));
        assert_eq!(a.ed.buffer.text(), "recovered text\n");
        assert_eq!(a.ed.path.as_deref(), Some(std::path::Path::new("notes.md")));
        assert_eq!(a.ed.eol, mdcore::editor::Eol::Crlf);
        assert!(a.ed.modified, "restored work is unsaved until saved");
        assert!(matches!(a.focus, Focus::Editor));
    }

    #[test]
    fn recovery_prompt_discard_and_later_keep_the_document() {
        for key in ['d', 'l'] {
            let mut a = app_with("current");
            a.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::recover(snapshot())));
            a.handle(Action::Insert(key));
            assert_eq!(a.ed.buffer.text(), "current");
            assert!(matches!(a.focus, Focus::Editor));
        }
        // Esc means Later
        let mut a = app_with("current");
        a.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::recover(snapshot())));
        a.handle(Action::Escape);
        assert_eq!(a.ed.buffer.text(), "current");
    }

    #[test]
    fn several_crashed_sessions_are_offered_one_by_one() {
        let mut a = app_with("current");
        let mut second = snapshot();
        second.text = "second".into();
        a.orphans = vec![second];
        a.focus = Focus::Dialog(Dialog::Confirm(ConfirmDialog::recover(snapshot())));
        a.handle(Action::Insert('l'));
        assert!(
            matches!(a.focus, Focus::Dialog(Dialog::Confirm(_))),
            "the next snapshot is offered"
        );
        a.handle(Action::Insert('r'));
        assert_eq!(a.ed.buffer.text(), "second");
    }

    #[test]
    fn wheel_scrolls_without_moving_cursor() {
        let text = (0..50).map(|i| format!("line {i}\n")).collect::<String>();
        let mut a = app_with(&text);
        a.view_rows = 10;
        a.handle(Action::Wheel(3));
        assert_eq!(a.scroll_row, 3);
        assert_eq!(a.ed.cursor, 0);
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

    #[test]
    fn hidden_formatted_layout_follows_markup_edits() {
        let src = "# T\n\npara one\n\n- a\n- b\n\n```\nc\n```\n\npara two\n".repeat(5);
        let mut a = fmt_app(&src);
        let mut screen = Screen::new(60, 20);
        a.draw(&mut screen);
        a.ed.view = ViewMode::Markup;
        a.ed.cursor = src.find("para two").unwrap();
        for c in "new **words**\n\n- x".chars() {
            match c {
                '\n' => a.handle(Action::Enter),
                c => a.handle(Action::Insert(c)),
            }
            a.draw(&mut screen);
        }
        let blocks = a.ed.blocks();
        let full = crate::md::layout::layout(a.ed.buffer.text(), &blocks, 60);
        assert_eq!(a.formatted.layout.lines, full.lines);
    }

    // -------------------------------------------------- performance

    fn big_doc() -> String {
        let chunk = "## Section heading\n\nSome **bold** text, *italic* words, `code` and a [link](http://example.com) in a paragraph that is long enough to wrap a few times on a normal page width.\n\n- item one\n- [x] done item\n- item three with more words\n\n> a quoted line\n> and another\n\n```\nfn main() {\n    println!(\"hi\");\n}\n```\n\n| a | b | c |\n|---|---|---|\n| 1 | 2 | 3 |\n\n";
        chunk.repeat(1_000_000 / chunk.len() + 1)
    }

    /// Keystroke + redraw latency on a 1 MB document in both views. Run
    /// with `cargo test -p mdperfect --release -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn perf_keystroke_on_1mb() {
        use std::time::Instant;
        for view in [ViewMode::Formatted, ViewMode::Markup] {
            let mut a = app_with(&big_doc());
            // the formatted view was shown once (it then has a layout)
            a.ed.view = ViewMode::Formatted;
            let mut screen = Screen::new(120, 40);
            a.draw(&mut screen);
            a.ed.view = view;
            a.draw(&mut screen);
            a.ed.cursor = a.ed.buffer.text()[..a.ed.buffer.len() / 2]
                .rfind("paragraph")
                .unwrap();
            a.draw(&mut screen);
            let mut times = Vec::new();
            for i in 0..40 {
                let t = Instant::now();
                a.handle(Action::Insert(if i % 5 == 4 { ' ' } else { 'x' }));
                a.draw(&mut screen);
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            let t = Instant::now();
            a.handle(Action::Move {
                motion: Motion::Down,
                select: false,
            });
            a.draw(&mut screen);
            let t_move = t.elapsed().as_secs_f64() * 1000.0;
            // breakdown of one keystroke
            let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
            let at = a.ed.cursor;
            let t = Instant::now();
            a.ed.buffer.replace(at..at, "y");
            let t_replace = ms(t);
            let t = Instant::now();
            let doc = a.ed.doc();
            let t_model = ms(t);
            let t = Instant::now();
            if view == ViewMode::Formatted {
                let w = a.view_cols;
                a.formatted.ensure_doc(&a.ed.buffer, &doc, w);
            }
            let t_layout = ms(t);
            let t = Instant::now();
            a.draw(&mut screen);
            let t_draw = ms(t);
            eprintln!(
                "{view:?} breakdown: buffer {t_replace:.2} ms, parse model {t_model:.2} ms, layout {t_layout:.2} ms, draw {t_draw:.2} ms"
            );
            // Ctrl+W after typing in this view
            let t = Instant::now();
            a.handle(Action::ToggleView);
            a.draw(&mut screen);
            eprintln!("{view:?}: Ctrl+W + draw {:.2} ms", ms(t));
            times.sort_by(|x, y| x.partial_cmp(y).unwrap());
            eprintln!(
                "{view:?}: keystroke+draw p50 {:.2} ms, p90 {:.2} ms, max {:.2} ms; caret down {t_move:.2} ms ({} bytes)",
                times[times.len() / 2],
                times[times.len() * 9 / 10],
                times[times.len() - 1],
                a.ed.buffer.len()
            );
        }
    }
}
