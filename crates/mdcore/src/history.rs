//! Source-buffer undo and redo with typing/backspace coalescing.
//!
//! History stores reversible byte-range edits. Cursor motion and mode changes
//! close the active group so unrelated user operations remain separate steps.

use unicode_segmentation::UnicodeSegmentation;

use crate::buffer::{Edit, TextBuffer};

/// One undo step: a batch of edits applied together, plus cursor restore points.
pub struct EditGroup {
    /// Mutations in the order originally applied.
    pub edits: Vec<Edit>,
    /// Caret byte offset before the group.
    pub cursor_before: usize,
    /// Caret byte offset after the group.
    pub cursor_after: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Insert,
    Remove,
    Other,
}

fn classify(e: &Edit) -> Kind {
    if e.removed.is_empty() && e.inserted.graphemes(true).count() == 1 {
        Kind::Insert
    } else if e.inserted.is_empty() && e.removed.graphemes(true).count() == 1 {
        Kind::Remove
    } else {
        Kind::Other
    }
}

/// Undo/redo stacks over the source buffer. Both views share this
/// automatically because both edit through `TextBuffer::replace`.
pub struct History {
    undo: Vec<EditGroup>,
    redo: Vec<EditGroup>,
    last_kind: Kind,
    open: bool,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    /// Creates empty undo and redo stacks.
    pub fn new() -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            last_kind: Kind::Other,
            open: false,
        }
    }

    /// Stop coalescing into the current group (cursor moved, view toggled, ...).
    pub fn break_group(&mut self) {
        self.open = false;
    }

    /// Records a reversible edit and coalesces compatible adjacent typing.
    ///
    /// Recording any new edit clears the redo stack.
    pub fn record(&mut self, edit: Edit, cursor_before: usize, cursor_after: usize) {
        self.redo.clear();
        let kind = classify(&edit);
        if self.open
            && kind == self.last_kind
            && let Some(last) = self.undo.last_mut()
            && try_merge(last.edits.last_mut().unwrap(), &edit, kind)
        {
            last.cursor_after = cursor_after;
            if kind == Kind::Insert && edit.inserted.chars().all(char::is_whitespace) {
                self.open = false; // word boundary: next char starts a new group
            }
            return;
        }
        let opens = match kind {
            Kind::Insert => !edit.inserted.chars().all(char::is_whitespace),
            Kind::Remove => true,
            Kind::Other => false,
        };
        self.undo.push(EditGroup {
            edits: vec![edit],
            cursor_before,
            cursor_after,
        });
        self.last_kind = kind;
        self.open = opens;
    }

    /// Reverts the newest group and returns its pre-edit caret offset.
    pub fn undo(&mut self, buf: &mut TextBuffer) -> Option<usize> {
        self.open = false;
        let group = self.undo.pop()?;
        for e in group.edits.iter().rev() {
            buf.replace(e.start..e.start + e.inserted.len(), &e.removed);
        }
        let cursor = group.cursor_before;
        self.redo.push(group);
        Some(cursor)
    }

    /// Reapplies the newest reverted group and returns its final caret offset.
    pub fn redo(&mut self, buf: &mut TextBuffer) -> Option<usize> {
        self.open = false;
        let group = self.redo.pop()?;
        for e in &group.edits {
            buf.replace(e.start..e.start + e.removed.len(), &e.inserted);
        }
        let cursor = group.cursor_after;
        self.undo.push(group);
        Some(cursor)
    }
}

fn try_merge(last: &mut Edit, new: &Edit, kind: Kind) -> bool {
    match kind {
        // typing left-to-right: new insert directly follows the previous one
        Kind::Insert if new.start == last.start + last.inserted.len() => {
            last.inserted.push_str(&new.inserted);
            true
        }
        // backspace: new removal ends where the previous one started
        Kind::Remove if new.start + new.removed.len() == last.start => {
            last.start = new.start;
            last.removed.insert_str(0, &new.removed);
            true
        }
        // forward delete: repeated removals at the same offset
        Kind::Remove if new.start == last.start => {
            last.removed.push_str(&new.removed);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_str(buf: &mut TextBuffer, h: &mut History, at: usize, s: &str) -> usize {
        let mut cursor = at;
        for g in s.graphemes(true) {
            let edit = buf.replace(cursor..cursor, g);
            let after = cursor + g.len();
            h.record(edit, cursor, after);
            cursor = after;
        }
        cursor
    }

    #[test]
    fn coalesces_typed_word_breaks_on_space() {
        let mut buf = TextBuffer::new();
        let mut h = History::new();
        let c = type_str(&mut buf, &mut h, 0, "hello world");
        assert_eq!(buf.text(), "hello world");
        assert_eq!(c, 11);
        // undo removes "world", then "hello " (trailing space joins its word)
        assert_eq!(h.undo(&mut buf), Some(6));
        assert_eq!(buf.text(), "hello ");
        assert_eq!(h.undo(&mut buf), Some(0));
        assert_eq!(buf.text(), "");
        assert_eq!(h.undo(&mut buf), None);
    }

    #[test]
    fn redo_restores_and_new_edit_clears_redo() {
        let mut buf = TextBuffer::new();
        let mut h = History::new();
        type_str(&mut buf, &mut h, 0, "abc");
        h.undo(&mut buf);
        assert_eq!(buf.text(), "");
        assert_eq!(h.redo(&mut buf), Some(3));
        assert_eq!(buf.text(), "abc");
        h.undo(&mut buf);
        let e = buf.replace(0..0, "x");
        h.record(e, 0, 1);
        assert_eq!(h.redo(&mut buf), None);
        assert_eq!(buf.text(), "x");
    }

    #[test]
    fn backspace_coalesces() {
        let mut buf = TextBuffer::from_string("abcd".into());
        let mut h = History::new();
        let mut cursor = 4;
        for _ in 0..3 {
            let start = buf.prev_grapheme(cursor);
            let edit = buf.replace(start..cursor, "");
            h.record(edit, cursor, start);
            cursor = start;
        }
        assert_eq!(buf.text(), "a");
        assert_eq!(h.undo(&mut buf), Some(4));
        assert_eq!(buf.text(), "abcd");
        assert_eq!(h.undo(&mut buf), None);
    }

    #[test]
    fn cursor_move_breaks_group() {
        let mut buf = TextBuffer::new();
        let mut h = History::new();
        type_str(&mut buf, &mut h, 0, "ab");
        h.break_group();
        type_str(&mut buf, &mut h, 2, "cd");
        assert_eq!(buf.text(), "abcd");
        h.undo(&mut buf);
        assert_eq!(buf.text(), "ab");
        h.undo(&mut buf);
        assert_eq!(buf.text(), "");
    }
}
