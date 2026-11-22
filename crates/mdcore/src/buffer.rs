//! UTF-8 document storage and byte-offset navigation primitives.
//!
//! Buffer text is normalized to LF internally. Every accepted offset and edit
//! boundary must be a UTF-8 character boundary; user movement is additionally
//! snapped to extended grapheme boundaries.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use unicode_segmentation::UnicodeSegmentation;

/// Process-wide generation counter. Every buffer state gets a fresh value,
/// so caches keyed on `version()` can never confuse two different buffers
/// (for example after File → Open replaces the document).
static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);

fn next_version() -> u64 {
    NEXT_VERSION.fetch_add(1, Ordering::Relaxed)
}

/// A single reversible mutation of the buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// Byte offset where the replacement began.
    pub start: usize,
    /// Source text removed by the mutation.
    pub removed: String,
    /// Replacement text inserted by the mutation.
    pub inserted: String,
}

/// One text change: `start`, bytes removed, bytes inserted (in the text
/// as it was right before the change).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    /// Byte offset of the change.
    pub start: usize,
    /// Bytes removed at `start`.
    pub removed: usize,
    /// Bytes inserted at `start`.
    pub inserted: usize,
}

/// Change-log entries kept before the log reports an overflow.
const CHANGE_LOG_LIMIT: usize = 64;

/// The document: one contiguous UTF-8 string (LF line endings only)
/// plus a line index. Byte offsets are the universal position type;
/// every view derives its own coordinates from them.
pub struct TextBuffer {
    text: String,
    line_starts: Vec<usize>,
    version: u64,
    /// Changes since the version in `log_base`; `None` = overflowed.
    log: Option<Vec<Change>>,
    log_base: u64,
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextBuffer {
    /// Creates an empty LF-normalized document.
    pub fn new() -> Self {
        Self::from_string(String::new())
    }

    /// Creates a document from already LF-normalized UTF-8 text.
    ///
    /// The caller must remove carriage returns before construction.
    pub fn from_string(text: String) -> Self {
        debug_assert!(!text.contains('\r'), "buffer text must be LF-normalized");
        let mut b = TextBuffer {
            text,
            line_starts: Vec::new(),
            version: next_version(),
            log: Some(Vec::new()),
            log_base: 0,
        };
        b.log_base = b.version;
        b.rebuild_lines();
        b
    }

    fn rebuild_lines(&mut self) {
        self.line_starts.clear();
        self.line_starts.push(0);
        for (i, byte) in self.text.bytes().enumerate() {
            if byte == b'\n' {
                self.line_starts.push(i + 1);
            }
        }
    }

    /// Returns the complete source document.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the source length in bytes.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Returns true when the document has no text.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Returns the mutation generation used to invalidate derived views.
    /// Unique across all buffers in the process.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Returns the number of logical lines, including a final empty line.
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Returns the byte offset where `line` begins.
    pub fn line_start(&self, line: usize) -> usize {
        self.line_starts[line]
    }

    /// Content range of `line`, excluding the trailing newline.
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let start = self.line_starts[line];
        let end = if line + 1 < self.line_starts.len() {
            self.line_starts[line + 1] - 1
        } else {
            self.text.len()
        };
        start..end
    }

    /// Returns the content of `line` without its trailing newline.
    pub fn line(&self, line: usize) -> &str {
        &self.text[self.line_range(line)]
    }

    /// Index of the line containing byte `offset` (offset == len maps to the last line).
    pub fn line_of(&self, offset: usize) -> usize {
        match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        }
    }

    /// The single mutation choke point: everything that changes the text
    /// (typing, paste, undo, replace-all) goes through here.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Edit {
        debug_assert!(self.text.is_char_boundary(range.start));
        debug_assert!(self.text.is_char_boundary(range.end));
        let removed = self.text[range.clone()].to_string();
        self.text.replace_range(range.clone(), text);
        self.version = next_version();
        self.splice_lines(range.clone(), text);
        if let Some(log) = &mut self.log {
            if log.len() < CHANGE_LOG_LIMIT {
                log.push(Change {
                    start: range.start,
                    removed: range.len(),
                    inserted: text.len(),
                });
            } else {
                self.log = None;
            }
        }
        Edit {
            start: range.start,
            removed,
            inserted: text.to_string(),
        }
    }

    /// Updates the line index for a replacement of `old` by `text` (already
    /// applied to `self.text`): drop the starts inside the old range, add
    /// the new ones, shift the rest. O(lines after the edit), no text scan.
    fn splice_lines(&mut self, old: Range<usize>, text: &str) {
        let delta = text.len() as isize - old.len() as isize;
        // line starts strictly inside (old.start, old.end] came from removed newlines
        let first = self.line_starts.partition_point(|&s| s <= old.start);
        let last = self.line_starts.partition_point(|&s| s <= old.end);
        let new_starts = text
            .bytes()
            .enumerate()
            .filter(|(_, b)| *b == b'\n')
            .map(|(i, _)| old.start + i + 1);
        let tail: Vec<usize> = self.line_starts[last..]
            .iter()
            .map(|&s| (s as isize + delta) as usize)
            .collect();
        self.line_starts.truncate(first);
        self.line_starts.extend(new_starts);
        self.line_starts.extend(tail);
        #[cfg(test)]
        {
            let mut full = vec![0];
            full.extend(
                self.text
                    .bytes()
                    .enumerate()
                    .filter(|(_, b)| *b == b'\n')
                    .map(|(i, _)| i + 1),
            );
            assert_eq!(full, self.line_starts, "incremental line index diverged");
        }
    }

    /// The changes since buffer version `since`, oldest first, or `None`
    /// when they are not known (other version, or too many changes).
    /// Taking the log resets it to start at the current version.
    pub fn take_changes(&mut self, since: u64) -> Option<Vec<Change>> {
        let ok = self.log_base == since;
        let log = self.log.replace(Vec::new());
        self.log_base = self.version;
        if ok { log } else { None }
    }

    /// Returns the previous extended-grapheme boundary at or before `offset`.
    pub fn prev_grapheme(&self, offset: usize) -> usize {
        self.text[..offset]
            .grapheme_indices(true)
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    /// Returns the next extended-grapheme boundary at or after `offset`.
    pub fn next_grapheme(&self, offset: usize) -> usize {
        self.text[offset..]
            .graphemes(true)
            .next()
            .map(|g| offset + g.len())
            .unwrap_or(self.text.len())
    }

    /// Start of the previous word (or preceding punctuation group).
    /// Scans at most the current and previous line.
    pub fn prev_word(&self, offset: usize) -> usize {
        let line = self.line_of(offset);
        let base = if offset == self.line_starts[line] && line > 0 {
            self.line_starts[line - 1]
        } else {
            self.line_starts[line]
        };
        self.text[base..offset]
            .split_word_bound_indices()
            .rev()
            .find(|(_, w)| !w.trim().is_empty())
            .map(|(i, _)| base + i)
            .unwrap_or(base)
    }

    /// Start of the next word. Scans at most through the end of the next line.
    pub fn next_word(&self, offset: usize) -> usize {
        let line = self.line_of(offset);
        let limit = if line + 2 < self.line_starts.len() {
            self.line_starts[line + 2] - 1
        } else {
            self.text.len()
        };
        let mut words = self.text[offset..limit]
            .split_word_bound_indices()
            .filter(|(_, w)| !w.trim().is_empty());
        match words.next() {
            Some((i, _)) if i > 0 => offset + i,
            Some(_) => match words.next() {
                Some((j, _)) => offset + j,
                None => limit,
            },
            None => limit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_index_tracks_edits() {
        let mut b = TextBuffer::from_string("ab\ncd\n".into());
        assert_eq!(b.line_count(), 3); // "ab", "cd", ""
        assert_eq!(b.line(0), "ab");
        assert_eq!(b.line(1), "cd");
        assert_eq!(b.line(2), "");
        b.replace(2..2, "X");
        assert_eq!(b.line(0), "abX");
        assert_eq!(b.line_start(1), 4);
    }

    #[test]
    fn line_of_boundaries() {
        let b = TextBuffer::from_string("ab\ncd".into());
        assert_eq!(b.line_of(0), 0);
        assert_eq!(b.line_of(2), 0); // on the newline itself
        assert_eq!(b.line_of(3), 1);
        assert_eq!(b.line_of(5), 1); // end of buffer
    }

    #[test]
    fn replace_returns_reversible_edit() {
        let mut b = TextBuffer::from_string("hello world".into());
        let e = b.replace(0..5, "goodbye");
        assert_eq!(
            e,
            Edit {
                start: 0,
                removed: "hello".into(),
                inserted: "goodbye".into()
            }
        );
        assert_eq!(b.text(), "goodbye world");
    }

    #[test]
    fn grapheme_motion_handles_multibyte() {
        let b = TextBuffer::from_string("aé🎉b".into());
        let mut off = b.len();
        off = b.prev_grapheme(off); // b
        off = b.prev_grapheme(off); // 🎉
        assert_eq!(&b.text()[off..b.next_grapheme(off)], "🎉");
        assert_eq!(b.prev_grapheme(0), 0);
        assert_eq!(b.next_grapheme(b.len()), b.len());
    }

    #[test]
    fn word_motion() {
        let b = TextBuffer::from_string("foo bar_baz  qux\nnext".into());
        assert_eq!(b.next_word(0), 4); // foo| -> |bar_baz
        assert_eq!(b.next_word(4), 13); // -> |qux
        assert_eq!(b.next_word(13), 17); // -> |next (across newline)
        assert_eq!(b.prev_word(17), 13);
        assert_eq!(b.prev_word(5), 4); // mid-word -> word start
        assert_eq!(b.prev_word(0), 0);
    }
}
