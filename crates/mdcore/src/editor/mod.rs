//! The editing engine shared by every front end.
//!
//! [`Editor`] owns the document (buffer, history, caret, selection, file
//! state) and implements every editing rule: typing, the formatted-view
//! rules (concealed syntax, list continuation, read-only regions),
//! style-aware formatting toggles, inserts, clean-text copy and
//! find/replace. Anything that depends on how a view is laid out is asked of
//! a [`Geometry`]; the front end passes the geometry of its active view to
//! [`Editor::exec`].
//!
//! All recorded document changes pass through `apply_edit`, so undo history
//! stays coherent across both views.

use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::buffer::TextBuffer;
use crate::geometry::Geometry;
use crate::history::History;
use crate::md::model::{DocBlocks, DocModel};
use crate::md::parse::{Block, BlockKind};

mod clean;
mod format;
mod formatted;
mod search;

pub use clean::{Clip, html_of};
pub use format::{BOX_PALETTE, TREE_TEMPLATE, table_snippet};

/// Selects raw Markdown source or source-mapped formatted presentation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    /// Raw Markdown with syntax highlighting.
    Markup,
    /// Rendered Markdown with supported edits mapped back to source.
    Formatted,
}

/// Caret motions understood by the editor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Motion {
    /// Move one visible grapheme left.
    Left,
    /// Move one visible grapheme right.
    Right,
    /// Move one visual line up.
    Up,
    /// Move one visual line down.
    Down,
    /// Move to the previous word boundary.
    WordLeft,
    /// Move to the next word boundary.
    WordRight,
    /// Move to the beginning of the visual row.
    Home,
    /// Move to the end of the visual row.
    End,
    /// Move one viewport upward.
    PageUp,
    /// Move one viewport downward.
    PageDown,
    /// Move to the beginning of the document.
    DocHome,
    /// Move to the end of the document.
    DocEnd,
}

/// Inline styles toggled by the Format commands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Inline {
    /// `**bold**`
    Bold,
    /// `*italic*`
    Italic,
    /// `***bold italic***`
    BoldItalic,
    /// `~~strikethrough~~`
    Strike,
    /// `` `code` ``
    Code,
}

impl Inline {
    /// The Markdown delimiter written on both sides of the text.
    pub fn delim(self) -> &'static str {
        match self {
            Inline::Bold => "**",
            Inline::Italic => "*",
            Inline::BoldItalic => "***",
            Inline::Strike => "~~",
            Inline::Code => "`",
        }
    }
}

/// One editing command.
#[derive(Clone, Debug, PartialEq)]
pub enum EditCmd {
    /// Type text at the caret (replaces the selection).
    Insert(String),
    /// Enter key (paragraph / list / quote rules in the formatted view).
    Enter,
    /// Tab key.
    Tab,
    /// Delete the grapheme before the caret, or the selection.
    Backspace,
    /// Delete the grapheme after the caret, or the selection.
    Delete,
    /// Move the caret; `select` extends the selection.
    Move {
        /// The motion.
        motion: Motion,
        /// Extend the selection instead of collapsing it.
        select: bool,
    },
    /// Undo the last edit group.
    Undo,
    /// Redo the last undone edit group.
    Redo,
    /// Select the whole document.
    SelectAll,
    /// Drop the selection.
    ClearSelection,
    /// Return the selection (raw or clean, per view) in the outcome.
    Copy,
    /// Return the selection in the outcome and delete it.
    Cut,
    /// Return the code block at the caret in the outcome: the code without
    /// fences or final newline.
    CopyCodeBlock,
    /// Insert clipboard text (CRLF is normalized). When the text is this
    /// editor's last copy, its Markdown form goes in instead.
    Paste(String),
    /// Paste from a clipboard that also holds HTML (a web page, Word,
    /// Google Docs): HTML with structure comes in as Markdown; otherwise
    /// like [`EditCmd::Paste`].
    PasteHtml {
        /// The clipboard's plain text.
        text: String,
        /// The clipboard's HTML.
        html: String,
    },
    /// Insert clipboard text exactly as it is (Paste as Plain Text).
    PastePlain(String),
    /// Toggle an inline style on the selection.
    Inline(Inline),
    /// Set the caret line's heading level; 0 makes it normal text.
    Heading(u8),
    /// Insert a horizontal rule paragraph.
    InsertRule,
    /// Insert an empty fenced code block.
    InsertCodeBlock,
    /// Insert a table skeleton.
    InsertTable {
        /// Number of columns (1–12).
        cols: usize,
        /// Number of body rows (1–99).
        rows: usize,
    },
    /// Wrap the selection (or a placeholder) as a link.
    InsertLink,
    /// Insert the directory-tree example.
    InsertTree,
    /// Convert the selected indented lines into a box-drawing tree.
    SelectionToTree,
    /// Insert literal text at the caret without replacing the selection
    /// (box-drawing palette).
    InsertGlyph(String),
    /// Select the next match of a query (wraps around).
    Find {
        /// Text to search for.
        query: String,
        /// Case-sensitive search.
        match_case: bool,
    },
    /// Repeat the last search.
    FindNext,
    /// Replace the selection if it matches, then find the next match.
    ReplaceOne {
        /// Text to search for.
        query: String,
        /// Replacement text.
        replacement: String,
        /// Case-sensitive search.
        match_case: bool,
    },
    /// Replace every match.
    ReplaceAll {
        /// Text to search for.
        query: String,
        /// Replacement text.
        replacement: String,
        /// Case-sensitive search.
        match_case: bool,
    },
    /// Switch between the markup and formatted views.
    ToggleView,
    /// Go to the next line-end type: LF, CRLF, CR (applied on save).
    ToggleLineEndings,
}

/// A user-facing message produced by a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Undo stack is empty.
    NothingToUndo,
    /// Redo stack is empty.
    NothingToRedo,
    /// The command would change a read-only region of the formatted view.
    ReadOnlyHere,
    /// Tab in the formatted view outside a code block.
    TabOnlyInCode,
    /// Copy/Cut without a selection.
    NothingSelected,
    /// Selection-to-tree without a selection.
    SelectIndentedLines,
    /// Selection-to-tree over blank lines only.
    NoContentLines,
    /// The search text was not found.
    NotFound(String),
    /// Find Next before any search: the front end should ask for a query.
    NoSearch,
    /// Replace All finished.
    Replaced(usize),
    /// The formatted view is not available for YAML files.
    YamlMarkupOnly,
    /// Line endings changed to this type.
    LineEndings(Eol),
    /// Copy Code Block with the caret outside a code block.
    NotInCodeBlock,
}

impl Notice {
    /// The status-bar text for this notice.
    pub fn text(&self) -> String {
        match self {
            Notice::NothingToUndo => "Nothing to undo".into(),
            Notice::NothingToRedo => "Nothing to redo".into(),
            Notice::ReadOnlyHere => {
                "Read-only here in Formatted view — Ctrl+W to edit the markup".into()
            }
            Notice::TabOnlyInCode => "Tab indents only inside code blocks (Formatted view)".into(),
            Notice::NothingSelected => "Nothing selected".into(),
            Notice::SelectIndentedLines => {
                "Select indented lines first (2 spaces per level)".into()
            }
            Notice::NoContentLines => "Selection has no content lines".into(),
            Notice::NotFound(q) => format!("\"{q}\" not found"),
            Notice::NoSearch => "Nothing to repeat — use Find first".into(),
            Notice::Replaced(n) => format!("Replaced {n} occurrence(s)"),
            Notice::YamlMarkupOnly => "YAML files edit as markup only (no formatted view)".into(),
            Notice::NotInCodeBlock => "Put the caret in a code block first".into(),
            Notice::LineEndings(eol) => {
                format!("Line endings: {} — applied on save", eol.name())
            }
        }
    }
}

/// What a command produced besides the document change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Message for the status bar.
    pub notice: Option<Notice>,
    /// What the front end must put on the system clipboard (Copy, Cut,
    /// Copy Code Block): `plain` as text, plus `html` where the platform
    /// supports rich text.
    pub clipboard: Option<Clip>,
    /// True when the buffer text changed.
    pub edited: bool,
}

/// The document and its editing state.
pub struct Editor {
    /// Canonical LF-normalized Markdown source.
    pub buffer: TextBuffer,
    /// Undo/redo history over source mutations.
    pub history: History,
    /// Byte offset — the single source of truth for the caret in every view.
    pub cursor: usize,
    /// Selection anchor; the selection is `anchor..cursor` in either order.
    pub anchor: Option<usize>,
    /// Goal x for successive vertical moves, in the geometry's unit.
    pub goal_x: Option<f32>,
    /// Whether the document differs from its last load/save.
    pub modified: bool,
    /// Current document path, or `None` for an untitled document.
    pub path: Option<PathBuf>,
    /// The line ends of the next save.
    pub eol: Eol,
    /// The line ends of the file on disk, at the last open or save.
    pub file_eol: FileEol,
    /// Active view.
    pub view: ViewMode,
    /// Most recent search query and case-sensitivity setting.
    pub last_search: Option<(String, bool)>,
    /// Most recent replacement text.
    pub last_replace: String,
    model: DocModel,
    /// Blocks of the buffer version the current command started from.
    cur: Arc<Vec<Block>>,
    notice: Option<Notice>,
    /// The last copy of this editor: a paste of its plain text inserts its
    /// Markdown, so formatting survives a copy and paste inside the app.
    last_copy: Option<Clip>,
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

impl Editor {
    /// Creates an empty untitled document.
    pub fn new() -> Self {
        Self::from_text("")
    }

    /// Creates an untitled document with `text` (CRLF is normalized).
    pub fn from_text(text: &str) -> Self {
        Editor {
            buffer: TextBuffer::from_string(normalize_newlines(text)),
            history: History::new(),
            cursor: 0,
            anchor: None,
            goal_x: None,
            modified: false,
            path: None,
            eol: Eol::native(),
            file_eol: FileEol::None,
            view: ViewMode::Markup,
            last_search: None,
            last_replace: String::new(),
            model: DocModel::new(),
            cur: Arc::new(Vec::new()),
            notice: None,
            last_copy: None,
        }
    }

    /// A document restored from a crash snapshot: it keeps its original
    /// path and line endings and starts as modified (not yet saved).
    pub fn from_recovered(text: &str, path: Option<PathBuf>, eol: Eol) -> Self {
        let mut ed = Self::from_text(text);
        ed.path = path;
        ed.eol = eol;
        ed.modified = true;
        ed
    }

    /// Opens `path`, or starts a new document there when it does not exist.
    /// Returns the editor and `true` when the file did not exist yet.
    pub fn open_or_new(path: Option<PathBuf>) -> io::Result<(Self, bool)> {
        let mut ed = Self::new();
        let Some(p) = path else {
            return Ok((ed, false));
        };
        match std::fs::read_to_string(&p) {
            Ok(raw) => {
                (ed.file_eol, ed.eol) = detect_eol(&raw);
                ed.buffer = TextBuffer::from_string(normalize_newlines(&raw));
                ed.path = Some(p);
                Ok((ed, false))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                ed.path = Some(p);
                Ok((ed, true))
            }
            Err(e) => Err(e),
        }
    }

    /// Replaces the document with an empty untitled one (view mode and
    /// search memory are kept).
    pub fn new_doc(&mut self) {
        self.reset_doc(TextBuffer::new(), None, (FileEol::None, Eol::native()));
    }

    /// Loads `path`, replacing the document.
    pub fn load(&mut self, path: PathBuf) -> io::Result<()> {
        let raw = std::fs::read_to_string(&path)?;
        let eols = detect_eol(&raw);
        self.reset_doc(
            TextBuffer::from_string(normalize_newlines(&raw)),
            Some(path),
            eols,
        );
        Ok(())
    }

    fn reset_doc(&mut self, buffer: TextBuffer, path: Option<PathBuf>, eols: (FileEol, Eol)) {
        self.buffer = buffer;
        self.history = History::new();
        self.cursor = 0;
        self.anchor = None;
        self.goal_x = None;
        self.modified = false;
        self.path = path;
        (self.file_eol, self.eol) = eols;
        if self.is_yaml() {
            self.view = ViewMode::Markup;
        }
    }

    /// Writes the document to `path` with its line endings and adopts the
    /// path on success.
    pub fn save_to(&mut self, path: PathBuf) -> io::Result<()> {
        let text = self.buffer.text();
        let lines = text.contains('\n');
        let out = match self.eol {
            Eol::Lf => text.to_string(),
            eol => text.replace('\n', eol.chars()),
        };
        // Writes directly to the destination. A failed write can leave a
        // truncated file; README.md documents this limitation.
        std::fs::write(&path, out)?;
        self.path = Some(path);
        self.modified = false;
        self.file_eol = if lines {
            FileEol::One(self.eol)
        } else {
            FileEol::None
        };
        Ok(())
    }

    /// File name for titles and prompts ("Untitled" without a path).
    pub fn doc_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_string())
    }

    /// "LF", "CRLF" or "CR": the line ends of the next save.
    pub fn line_ending_label(&self) -> &'static str {
        self.eol.label()
    }

    /// The line ends of the file on disk: "LF", "CRLF", "CR", "Mixed", or
    /// "none" (no file, or no line end in it).
    pub fn file_eol_label(&self) -> &'static str {
        match self.file_eol {
            FileEol::None => "none",
            FileEol::One(eol) => eol.label(),
            FileEol::Mixed => "Mixed",
        }
    }

    /// The status-bar text after a file opens: "Opened <name>", and a
    /// note for a file with mixed line ends.
    pub fn open_message(&self) -> String {
        let mut msg = format!("Opened {}", self.doc_name());
        if self.file_eol == FileEol::Mixed {
            msg.push_str(&format!(
                " — mixed line ends: the save uses {}",
                self.eol.label()
            ));
        }
        msg
    }

    /// True for `.yaml`/`.yml` files, which edit as markup only.
    pub fn is_yaml(&self) -> bool {
        is_yaml_path(self.path.as_deref())
    }

    /// Returns the non-empty selection as an ordered source-byte range.
    pub fn sel_range(&self) -> Option<Range<usize>> {
        let a = self.anchor?;
        if a == self.cursor {
            return None;
        }
        Some(a.min(self.cursor)..a.max(self.cursor))
    }

    /// The parsed blocks of the current buffer and how they changed since
    /// the previous version (re-parses only around edits).
    ///
    /// Callers drop the returned value before the next edit: a block list
    /// that something else still holds is copied, not updated in place.
    pub fn doc(&mut self) -> DocBlocks {
        // let go of the previous list so the model can update it in place
        self.cur = Arc::default();
        let doc = self.model.update(&mut self.buffer).clone();
        self.cur = Arc::clone(&doc.blocks);
        doc
    }

    /// The parsed block model of the current buffer.
    pub fn blocks(&mut self) -> Arc<Vec<Block>> {
        self.doc().blocks
    }

    /// Places the caret from a mouse click; `extend` keeps the selection
    /// anchor (Shift+click). A plain click seeds the anchor at the caret so
    /// a following drag selects from here.
    pub fn click(&mut self, offset: usize, extend: bool) {
        self.history.break_group();
        let old = self.cursor;
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(old);
            }
        } else {
            self.anchor = Some(offset);
        }
        self.cursor = offset;
        self.goal_x = None;
    }

    /// Extends the selection to `offset` (mouse drag).
    pub fn drag_to(&mut self, offset: usize) {
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = offset;
        self.goal_x = None;
    }

    /// True when the caret/selection may be edited in the current view
    /// (formatted-view tables and HTML are read-only). Sets a notice and
    /// canonicalizes the caret like the editing commands do.
    pub fn check_editable(&mut self, geo: &mut dyn Geometry) -> Result<(), Notice> {
        let doc = self.doc();
        geo.sync(&self.buffer, &doc);
        drop(doc);
        if self.fmt_edit_blocked(geo) {
            Err(self.notice.take().unwrap_or(Notice::ReadOnlyHere))
        } else {
            Ok(())
        }
    }

    /// Runs one command against the geometry of the active view.
    pub fn exec(&mut self, cmd: EditCmd, geo: &mut dyn Geometry) -> Outcome {
        let doc = self.doc();
        geo.sync(&self.buffer, &doc);
        drop(doc); // the edit below must not keep a second hold on the list
        let version = self.buffer.version();
        let mut clipboard = None;
        let formatted = self.view == ViewMode::Formatted;
        match cmd {
            EditCmd::Insert(text) => {
                if formatted {
                    self.formatted_insert(&text, geo);
                } else {
                    self.insert_text(&text);
                }
            }
            EditCmd::Enter => {
                if formatted {
                    self.formatted_enter(geo);
                } else {
                    self.insert_text("\n");
                }
            }
            EditCmd::Tab => {
                if formatted {
                    self.formatted_tab(geo);
                } else {
                    self.insert_text("\t");
                }
            }
            EditCmd::Backspace => {
                if formatted {
                    self.formatted_backspace(geo);
                } else {
                    self.markup_backspace();
                }
            }
            EditCmd::Delete => {
                if formatted {
                    self.formatted_delete(geo);
                } else {
                    self.markup_delete();
                }
            }
            EditCmd::Move { motion, select } => self.move_caret(motion, select, geo),
            EditCmd::Undo => self.undo(),
            EditCmd::Redo => self.redo(),
            EditCmd::SelectAll => {
                self.anchor = Some(0);
                self.cursor = self.buffer.len();
                self.history.break_group();
            }
            EditCmd::ClearSelection => self.anchor = None,
            EditCmd::Copy => match self.sel_range() {
                Some(sel) => clipboard = Some(self.selection_clip(&sel)),
                None => self.notice = Some(Notice::NothingSelected),
            },
            EditCmd::CopyCodeBlock => {
                let at = self.cursor;
                match self
                    .block_containing(at)
                    .filter(|b| b.kind == BlockKind::CodeBlock)
                    .cloned()
                {
                    Some(b) => clipboard = Some(self.code_block_clip(&b)),
                    None => self.notice = Some(Notice::NotInCodeBlock),
                }
            }
            EditCmd::Cut => match self.sel_range() {
                None => self.notice = Some(Notice::NothingSelected),
                Some(sel) if formatted && !self.fmt_sel_editable(&sel) => {
                    self.notice = Some(Notice::ReadOnlyHere)
                }
                Some(sel) => {
                    clipboard = Some(self.selection_clip(&sel));
                    self.history.break_group();
                    self.apply_edit(sel, "");
                }
            },
            EditCmd::Paste(text) => self.paste(&text, None, true, geo),
            EditCmd::PasteHtml { text, html } => self.paste(&text, Some(&html), true, geo),
            EditCmd::PastePlain(text) => self.paste(&text, None, false, geo),
            EditCmd::Inline(style) => self.toggle_inline(style.delim(), geo),
            EditCmd::Heading(level) => self.set_heading(level, geo),
            EditCmd::InsertRule => self.insert_paragraph("---", 0, geo),
            EditCmd::InsertCodeBlock => self.insert_paragraph("```\n\n```", 4, geo),
            EditCmd::InsertTable { cols, rows } => {
                self.insert_paragraph(&table_snippet(cols, rows), 0, geo)
            }
            EditCmd::InsertLink => self.insert_link(geo),
            EditCmd::InsertTree => self.insert_paragraph(TREE_TEMPLATE, 0, geo),
            EditCmd::SelectionToTree => self.selection_to_tree(geo),
            EditCmd::InsertGlyph(text) => {
                if !self.fmt_edit_blocked(geo) {
                    let at = self.cursor;
                    self.apply_edit(at..at, &text);
                }
            }
            EditCmd::Find { query, match_case } => {
                self.last_search = Some((query.clone(), match_case));
                self.do_find(&query, match_case);
            }
            EditCmd::FindNext => match self.last_search.clone() {
                Some((query, case)) => {
                    self.do_find(&query, case);
                }
                None => self.notice = Some(Notice::NoSearch),
            },
            EditCmd::ReplaceOne {
                query,
                replacement,
                match_case,
            } => self.replace_one(&query, &replacement, match_case),
            EditCmd::ReplaceAll {
                query,
                replacement,
                match_case,
            } => self.replace_all(&query, &replacement, match_case),
            EditCmd::ToggleView => {
                if self.is_yaml() {
                    self.notice = Some(Notice::YamlMarkupOnly);
                } else {
                    self.view = match self.view {
                        ViewMode::Markup => ViewMode::Formatted,
                        ViewMode::Formatted => ViewMode::Markup,
                    };
                    self.history.break_group();
                    self.goal_x = None;
                }
            }
            EditCmd::ToggleLineEndings => {
                self.eol = self.eol.next();
                self.modified = true;
                self.notice = Some(Notice::LineEndings(self.eol));
            }
        }
        if let Some(c) = &clipboard {
            self.last_copy = Some(c.clone());
        }
        Outcome {
            notice: self.notice.take(),
            clipboard,
            edited: self.buffer.version() != version,
        }
    }

    /// Inserts pasted text. With `rich`, the editor's own last copy comes
    /// back as its Markdown, and clipboard HTML with structure comes in as
    /// Markdown; a paste into a code block is always the plain text.
    fn paste(&mut self, text: &str, html: Option<&str>, rich: bool, geo: &mut dyn Geometry) {
        let text = normalize_newlines(text);
        let sel = self.sel_range().unwrap_or(self.cursor..self.cursor);
        let in_code = self.cur.iter().any(|b| {
            b.kind == BlockKind::CodeBlock && b.range.start < sel.start && sel.start < b.range.end
        });
        let mut insert = text.clone();
        if rich && !in_code {
            if let Some(c) = self.last_copy.as_ref().filter(|c| c.plain == text) {
                insert = c.markdown.clone();
            } else if let Some(md) = html.and_then(crate::md::html::html_to_markdown) {
                insert = self.fit_blocks(md, &sel);
            }
        }
        if self.view == ViewMode::Formatted {
            self.formatted_insert(&insert, geo);
        } else {
            self.insert_text(&insert);
        }
    }

    /// Markdown with several blocks gets blank lines to the text around
    /// `sel` on its line, so it does not merge into that paragraph.
    fn fit_blocks(&self, md: String, sel: &Range<usize>) -> String {
        if !md.contains('\n') {
            return md;
        }
        let src = self.buffer.text();
        let line_start = src[..sel.start].rfind('\n').map_or(0, |i| i + 1);
        let line_end = src[sel.end..].find('\n').map_or(src.len(), |i| sel.end + i);
        let mut out = md;
        if !src[line_start..sel.start].trim().is_empty() {
            out.insert_str(0, "\n\n");
        }
        if !src[sel.end..line_end].trim().is_empty() {
            out.push_str("\n\n");
        }
        out
    }

    // ------------------------------------------------------------ primitives

    /// Single mutation path for user edits: replaces `range` with `text`,
    /// records history, and moves the caret to the end of the insertion.
    fn apply_edit(&mut self, range: Range<usize>, text: &str) {
        let cursor_before = self.cursor;
        let new_cursor = range.start + text.len();
        let edit = self.buffer.replace(range, text);
        self.history.record(edit, cursor_before, new_cursor);
        self.cursor = new_cursor;
        self.anchor = None;
        self.goal_x = None;
        self.modified = true;
    }

    fn insert_text(&mut self, text: &str) {
        let range = self.sel_range().unwrap_or(self.cursor..self.cursor);
        if self.sel_range().is_some() {
            self.history.break_group(); // replacing a selection is its own undo step
        }
        self.apply_edit(range, text);
    }

    fn markup_backspace(&mut self) {
        if let Some(sel) = self.sel_range() {
            self.history.break_group();
            self.apply_edit(sel.clone(), "");
            self.cursor = sel.start;
        } else if self.cursor > 0 {
            let start = self.buffer.prev_grapheme(self.cursor);
            self.apply_edit(start..self.cursor, "");
        }
    }

    fn markup_delete(&mut self) {
        if let Some(sel) = self.sel_range() {
            self.history.break_group();
            self.apply_edit(sel.clone(), "");
            self.cursor = sel.start;
        } else if self.cursor < self.buffer.len() {
            let end = self.buffer.next_grapheme(self.cursor);
            self.apply_edit(self.cursor..end, "");
        }
    }

    fn undo(&mut self) {
        if let Some(cursor) = self.history.undo(&mut self.buffer) {
            self.cursor = cursor;
            self.anchor = None;
            self.goal_x = None;
            self.modified = true;
        } else {
            self.notice = Some(Notice::NothingToUndo);
        }
    }

    fn redo(&mut self) {
        if let Some(cursor) = self.history.redo(&mut self.buffer) {
            self.cursor = cursor;
            self.anchor = None;
            self.goal_x = None;
            self.modified = true;
        } else {
            self.notice = Some(Notice::NothingToRedo);
        }
    }

    // ------------------------------------------------------------ movement

    fn move_caret(&mut self, motion: Motion, select: bool, geo: &mut dyn Geometry) {
        self.history.break_group();
        if select {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            // plain Left/Right on an active selection collapses to its edge
            if let Some(sel) = self.sel_range() {
                match motion {
                    Motion::Left => {
                        self.cursor = sel.start;
                        self.anchor = None;
                        self.goal_x = None;
                        return;
                    }
                    Motion::Right => {
                        self.cursor = sel.end;
                        self.anchor = None;
                        self.goal_x = None;
                        return;
                    }
                    _ => {}
                }
            }
            self.anchor = None;
        }
        let formatted = self.view == ViewMode::Formatted;
        let buf = &self.buffer;
        let cur = self.cursor;
        let mut goal = None;
        self.cursor = match motion {
            Motion::Left => geo.prev_caret(buf, cur),
            Motion::Right => geo.next_caret(buf, cur),
            Motion::WordLeft if formatted => {
                let snapped = geo.snap(buf, buf.prev_word(cur));
                if snapped < cur {
                    snapped
                } else {
                    geo.prev_caret(buf, cur)
                }
            }
            Motion::WordRight if formatted => {
                let snapped = geo.snap(buf, buf.next_word(cur));
                if snapped > cur {
                    snapped
                } else {
                    geo.next_caret(buf, cur)
                }
            }
            Motion::WordLeft => buf.prev_word(cur),
            Motion::WordRight => buf.next_word(cur),
            Motion::Home => geo.row_start(buf, cur),
            Motion::End => geo.row_end(buf, cur),
            Motion::DocHome => geo.snap(buf, 0),
            Motion::DocEnd => geo.snap(buf, buf.len()),
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                let x = match self.goal_x {
                    Some(x) => x,
                    None => geo.caret_x(buf, cur),
                };
                let page = geo.page_rows() as isize;
                let rows = match motion {
                    Motion::Up => -1,
                    Motion::Down => 1,
                    Motion::PageUp => -page,
                    _ => page,
                };
                goal = Some(x);
                geo.vertical(buf, cur, x, rows)
            }
        };
        self.goal_x = goal;
    }
}

/// A line-end type of a saved file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eol {
    /// "\n": Unix, Linux and macOS.
    Lf,
    /// "\r\n": Windows.
    Crlf,
    /// "\r": classic Mac OS (before Mac OS X).
    Cr,
}

impl Eol {
    /// The type for new documents on this system.
    pub fn native() -> Self {
        if cfg!(windows) { Eol::Crlf } else { Eol::Lf }
    }

    /// The next type of the File → Rotate Line Endings command: LF, CRLF, CR.
    pub fn next(self) -> Self {
        match self {
            Eol::Lf => Eol::Crlf,
            Eol::Crlf => Eol::Cr,
            Eol::Cr => Eol::Lf,
        }
    }

    /// The short name: "LF", "CRLF" or "CR".
    pub fn label(self) -> &'static str {
        match self {
            Eol::Lf => "LF",
            Eol::Crlf => "CRLF",
            Eol::Cr => "CR",
        }
    }

    /// The short name with its systems, for notices.
    pub fn name(self) -> &'static str {
        match self {
            Eol::Lf => "LF (Unix, Linux, macOS)",
            Eol::Crlf => "CRLF (Windows)",
            Eol::Cr => "CR (classic Mac OS)",
        }
    }

    /// The characters of one line end.
    pub fn chars(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::Crlf => "\r\n",
            Eol::Cr => "\r",
        }
    }

    /// The type with this short name (any case), as in recovery files.
    pub fn from_label(label: &str) -> Option<Self> {
        [Eol::Lf, Eol::Crlf, Eol::Cr]
            .into_iter()
            .find(|e| e.label().eq_ignore_ascii_case(label))
    }
}

/// The line ends of a file on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileEol {
    /// No file, or a file without a line end.
    None,
    /// All line ends have this type.
    One(Eol),
    /// The file has more than one type.
    Mixed,
}

/// The line ends of `raw`, and the type to save it with. A mixed file
/// saves with the type of most of its lines (LF, then CRLF, on a tie). A
/// file without a line end saves with the native type.
pub fn detect_eol(raw: &str) -> (FileEol, Eol) {
    let crlf = raw.matches("\r\n").count();
    let counts = [
        (Eol::Lf, raw.matches('\n').count() - crlf),
        (Eol::Crlf, crlf),
        (Eol::Cr, raw.matches('\r').count() - crlf),
    ];
    let used = counts.iter().filter(|(_, n)| *n > 0).count();
    // max_by_key keeps the last maximum: reversed, that is the first one
    let (most, _) = *counts.iter().rev().max_by_key(|(_, n)| *n).unwrap();
    match used {
        0 => (FileEol::None, Eol::native()),
        1 => (FileEol::One(most), most),
        _ => (FileEol::Mixed, most),
    }
}

/// CRLF and lone CR become LF.
pub fn normalize_newlines(text: &str) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text.to_string()
    }
}

/// True when the file should be edited as YAML (no formatted view).
pub fn is_yaml_path(path: Option<&Path>) -> bool {
    path.and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml"))
}

#[cfg(test)]
mod eol_tests {
    use super::*;

    #[test]
    fn detect_eol_finds_each_type_and_mixed_files() {
        assert_eq!(detect_eol("a\nb\n"), (FileEol::One(Eol::Lf), Eol::Lf));
        assert_eq!(
            detect_eol("a\r\nb\r\n"),
            (FileEol::One(Eol::Crlf), Eol::Crlf)
        );
        assert_eq!(detect_eol("a\rb\r"), (FileEol::One(Eol::Cr), Eol::Cr));
        assert_eq!(detect_eol("a\r\nb\r\nc\n"), (FileEol::Mixed, Eol::Crlf));
        assert_eq!(
            detect_eol("a\nb\r\n"),
            (FileEol::Mixed, Eol::Lf),
            "a tie gives LF"
        );
        assert_eq!(detect_eol("one line"), (FileEol::None, Eol::native()));
    }

    #[test]
    fn line_endings_rotate_and_the_save_writes_each_type() {
        let path = std::env::temp_dir().join(format!("mdcore_eol_{}.md", std::process::id()));
        std::fs::write(&path, "a\r\nb\nc\r\n").unwrap();
        let (mut ed, _) = Editor::open_or_new(Some(path.clone())).unwrap();
        assert_eq!(ed.file_eol, FileEol::Mixed);
        assert!(
            ed.open_message()
                .ends_with("mixed line ends: the save uses CRLF")
        );
        let mut geo = crate::geometry::cells::CellMarkup::default();
        for (eol, bytes) in [
            (Eol::Cr, "a\rb\rc\r"),
            (Eol::Lf, "a\nb\nc\n"),
            (Eol::Crlf, "a\r\nb\r\nc\r\n"),
        ] {
            let out = ed.exec(EditCmd::ToggleLineEndings, &mut geo);
            assert_eq!(ed.eol, eol);
            assert_eq!(out.notice, Some(Notice::LineEndings(eol)));
            ed.save_to(path.clone()).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bytes);
            assert_eq!(ed.file_eol, FileEol::One(eol));
            assert_eq!(ed.line_ending_label(), eol.label());
        }
        // a CR file opens as CR, not as LF
        std::fs::write(&path, "x\ry\r").unwrap();
        ed.load(path.clone()).unwrap();
        assert_eq!((ed.file_eol, ed.eol), (FileEol::One(Eol::Cr), Eol::Cr));
        assert_eq!(ed.buffer.text(), "x\ny\n");
        ed.exec(EditCmd::ToggleLineEndings, &mut geo);
        assert_eq!(ed.line_ending_label(), "LF");
        let _ = std::fs::remove_file(path);
    }
}
