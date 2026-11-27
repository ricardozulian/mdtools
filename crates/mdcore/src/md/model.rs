//! Incremental document model: the parsed block list, kept up to date by
//! re-parsing only the region around each edit.
//!
//! A region is re-parsed on its own when both of its edges are *safe
//! boundaries*: the start of a top-level block (not in a list or quote, not
//! indented) that follows a blank line. Text before such a boundary cannot
//! change how the text after it parses, with three exceptions that force a
//! full parse: link reference definitions (they act document-wide), and a
//! region whose last construct does not close inside it (an open fence or
//! raw HTML) — detected by re-parsing the region together with the next
//! block and checking that block comes out unchanged.

use std::ops::Range;
use std::sync::{Arc, Weak};

use crate::buffer::{Change, TextBuffer};
use crate::md::parse::{self, Block};

/// How the block list changed between two buffer versions: blocks
/// `old` of the previous list became blocks `new` of the current one; every
/// block after them moved by `delta` bytes and is otherwise unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Splice {
    /// Buffer version of the previous block list.
    pub from: u64,
    /// Buffer version of the current block list.
    pub to: u64,
    /// Replaced block indices in the previous list.
    pub old: Range<usize>,
    /// Their replacement indices in the current list.
    pub new: Range<usize>,
    /// Byte shift of the blocks after the splice.
    pub delta: isize,
}

/// The parsed blocks of one buffer version plus how they changed.
#[derive(Clone, Debug)]
pub struct DocBlocks {
    /// The blocks.
    pub blocks: Arc<Vec<Block>>,
    /// Buffer version the blocks describe.
    pub version: u64,
    /// Change from the previous version, when known.
    pub splice: Option<Splice>,
    /// The text change from the previous version (`version_from`), merged
    /// into one replacement, when known — also when the blocks were fully
    /// re-parsed.
    pub change: Option<(u64, Change)>,
}

impl DocBlocks {
    /// The same blocks without change information (forces a full refresh
    /// in views; useful for tests and resets).
    pub fn clone_without_splice(&self) -> DocBlocks {
        DocBlocks {
            blocks: Arc::clone(&self.blocks),
            version: self.version,
            splice: None,
            change: None,
        }
    }
}

/// A view's handle on the block list. It is weak: a view that keeps a
/// strong `Arc` would force [`DocModel::update`] to copy the whole list on
/// every edit instead of changing it in place. A view sets it in its
/// refresh from the current [`DocBlocks`]; after the next update it gives
/// an empty list until the view refreshes again.
#[derive(Debug, Default, Clone)]
pub struct BlocksRef(Weak<Vec<Block>>);

impl BlocksRef {
    /// Points at `blocks`.
    pub fn set(&mut self, blocks: &Arc<Vec<Block>>) {
        self.0 = Arc::downgrade(blocks);
    }

    /// The block list, or an empty one when it changed since [`Self::set`].
    pub fn current(&self) -> Arc<Vec<Block>> {
        self.0.upgrade().unwrap_or_default()
    }
}

/// Blocks scanned outward from an edit looking for a safe boundary
/// before giving up and parsing from the document edge.
const BOUNDARY_SCAN: usize = 256;

/// The incremental parser state.
pub struct DocModel {
    doc: DocBlocks,
    has_refdefs: bool,
}

impl Default for DocModel {
    fn default() -> Self {
        Self::new()
    }
}

fn is_refdef_line(line: &str) -> bool {
    let t = line.trim_start_matches(' ');
    line.len() - t.len() <= 3
        && t.starts_with('[')
        && t.find("]:")
            .is_some_and(|i| i > 1 && !t[1..i].contains(']'))
}

fn has_refdefs(text: &str) -> bool {
    text.lines().any(is_refdef_line)
}

/// Merges consecutive changes into one change on the oldest text.
fn merge(changes: &[Change]) -> Change {
    let mut m = changes[0];
    for c in &changes[1..] {
        // m maps T0 -> T1 ([m.start, m.start+m.inserted) in T1); c is on T1
        let lo = m.start.min(c.start);
        let hi1 = (m.start + m.inserted).max(c.start + c.removed);
        let hi0 = hi1 - m.inserted + m.removed;
        let hi2 = hi1 - c.removed + c.inserted;
        m = Change {
            start: lo,
            removed: hi0 - lo,
            inserted: hi2 - lo,
        };
    }
    m
}

impl DocModel {
    /// An empty model (parses on first update).
    pub fn new() -> Self {
        DocModel {
            doc: DocBlocks {
                blocks: Arc::new(Vec::new()),
                version: u64::MAX,
                splice: None,
                change: None,
            },
            has_refdefs: false,
        }
    }

    /// The blocks of the buffer's current version (parsing what changed).
    pub fn update(&mut self, buffer: &mut TextBuffer) -> &DocBlocks {
        if self.doc.version == buffer.version() {
            return &self.doc;
        }
        let changes = buffer.take_changes(self.doc.version);
        let from = self.doc.version;
        let merged = changes
            .filter(|ch| !ch.is_empty() && from != u64::MAX)
            .map(|ch| merge(&ch));
        let incremental = match merged {
            Some(m) if !self.has_refdefs => {
                self.try_incremental(buffer.text(), m, from, buffer.version())
            }
            _ => None,
        };
        match incremental {
            Some((fresh, splice)) => {
                // in place when nothing else holds the list (views hold a
                // `BlocksRef`), else on a copy
                let blocks = Arc::make_mut(&mut self.doc.blocks);
                parse::shift_blocks(&mut blocks[splice.old.end..], splice.delta);
                blocks.splice(splice.old.clone(), fresh);
                #[cfg(test)]
                {
                    let blocks = &self.doc.blocks;
                    let full = parse::parse(buffer.text());
                    if **blocks != full {
                        let i = blocks
                            .iter()
                            .zip(&full)
                            .position(|(a, b)| a != b)
                            .unwrap_or(blocks.len().min(full.len()));
                        let around = |b: Option<&Block>| {
                            b.map(|b| {
                                let r = b.range.start.saturating_sub(20)
                                    ..(b.range.end + 20).min(buffer.len());
                                let mut r = r;
                                while !buffer.text().is_char_boundary(r.start) {
                                    r.start -= 1;
                                }
                                while !buffer.text().is_char_boundary(r.end) {
                                    r.end += 1;
                                }
                                format!("{:?}\n  src {:?}", b, &buffer.text()[r])
                            })
                        };
                        panic!(
                            "incremental parse diverged at block {i} (splice {splice:?}, counts {} vs {})\nincr: {:?}\nfull: {:?}",
                            blocks.len(),
                            full.len(),
                            around(blocks.get(i)),
                            around(full.get(i)),
                        );
                    }
                }
                self.doc.version = buffer.version();
                self.doc.splice = Some(splice);
                self.doc.change = merged.map(|m| (from, m));
            }
            None => {
                self.full(buffer.text(), buffer.version());
                self.doc.change = merged.map(|m| (from, m));
            }
        }
        &self.doc
    }

    fn full(&mut self, src: &str, version: u64) {
        self.has_refdefs = has_refdefs(src);
        self.doc = DocBlocks {
            blocks: Arc::new(parse::parse(src)),
            version,
            splice: None,
            change: None,
        };
    }

    /// Safe region boundary at block `i` (of the old list), checked in the
    /// new text at `pos` (the block's start in the new text).
    fn boundary_ok(src: &str, b: &Block, pos: usize) -> bool {
        // an empty line depends on the blocks around it: never a boundary
        !b.is_empty_line()
            && b.quote_depth == 0
            && b.list.is_none()
            && (pos == 0 || src[..pos].ends_with("\n\n"))
            && !matches!(src.as_bytes().get(pos), Some(b' ' | b'\t'))
    }

    fn try_incremental(
        &self,
        src: &str,
        c: Change,
        from: u64,
        to: u64,
    ) -> Option<(Vec<Block>, Splice)> {
        // returns the new blocks of the region and the splice; the caller
        // puts them into the list
        let old = &self.doc.blocks;
        let n = old.len();
        let delta = c.inserted as isize - c.removed as isize;
        let (s, old_end) = (c.start, c.start + c.removed);

        // blocks the edit touches, plus one neighbour on each side
        let first_t = old.partition_point(|b| b.range.end + 1 < s);
        let last_t = old.partition_point(|b| b.range.start <= old_end + 1);
        let mut j = first_t.saturating_sub(1);
        let mut scanned = 0;
        while j > 0 && !Self::boundary_ok(src, &old[j], old[j].range.start) {
            j -= 1;
            scanned += 1;
            if scanned > BOUNDARY_SCAN {
                return None;
            }
        }
        let start = if j == 0 { 0 } else { old[j].range.start };
        let mut k = (last_t + 1).min(n);
        scanned = 0;
        while k < n {
            let pos = (old[k].range.start as isize + delta) as usize;
            if old[k].range.start > old_end + 1 && Self::boundary_ok(src, &old[k], pos) {
                break;
            }
            k += 1;
            scanned += 1;
            if scanned > BOUNDARY_SCAN {
                return None;
            }
        }
        let end = if k == n {
            src.len()
        } else {
            (old[k].range.start as isize + delta) as usize
        };
        if start > end {
            return None;
        }
        let region = &src[start..end];
        if has_refdefs(region) || (start == 0 && src.starts_with("---")) {
            return None; // reference definitions or possible front matter
        }

        let fresh = parse::parse_region(src, start..end);
        if k < n {
            // Boundary check: parse once more including the next block. An
            // unclosed construct in the region (open fence, raw HTML) would
            // swallow it; then the region is not independent.
            // the next block is a real one; the empty lines after it come
            // along (a region ends at a block, not inside a blank run)
            let k2 = (k + 1..n).find(|&i| !old[i].is_empty_line()).unwrap_or(n);
            let next_end = if k2 < n {
                // the start of its line: a list item's block starts after
                // the marker
                let pos = (old[k2].range.start as isize + delta) as usize;
                src[..pos].rfind('\n').map_or(0, |i| i + 1)
            } else {
                src.len()
            };
            let ext = parse::parse_region(src, start..next_end);
            let mut want = old[k..k2].to_vec();
            parse::shift_blocks(&mut want, delta);
            if ext.len() != fresh.len() + want.len()
                || ext[..fresh.len()] != fresh[..]
                || ext[fresh.len()..] != want[..]
            {
                return None;
            }
        }
        let new_range = j..j + fresh.len();
        Some((
            fresh,
            Splice {
                from,
                to,
                old: j..k,
                new: new_range,
                delta,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic pseudo-random numbers (no dependency).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }

    const CORPUS: &str = "# Title\n\nSome **bold** and *it* text.\n\n- one\n- two\n  more\n\n1. a\n2. b\n\n> quote\n> more\n\npara\nline\n\n```\ncode\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\n    indented\n\nlast para\n";

    const TOKENS: &[&str] = &[
        "x", " ", "\n", "\n\n", "**", "*", "`", "```", "- ", "> ", "# ", "|", "---", "1. ", "    ",
        "[r]: u", "<!--", "word", "é", "日本", "\t",
    ];

    #[test]
    fn random_edits_match_a_full_parse() {
        // DocModel::update asserts incremental == full parse in tests
        let mut rng = Lcg(42);
        for round in 0..40 {
            let mut buf = TextBuffer::from_string(CORPUS.repeat(1 + round % 3));
            let mut model = DocModel::new();
            model.update(&mut buf);
            for _ in 0..150 {
                let len = buf.len();
                let mut at = rng.below(len + 1);
                while !buf.text().is_char_boundary(at) {
                    at -= 1;
                }
                if rng.below(3) == 0 && at < len {
                    // delete up to 6 bytes
                    let mut end = (at + 1 + rng.below(6)).min(len);
                    while !buf.text().is_char_boundary(end) {
                        end += 1;
                    }
                    buf.replace(at..end, "");
                } else {
                    let tok = TOKENS[rng.below(TOKENS.len())];
                    buf.replace(at..at, tok);
                }
                if rng.below(4) != 0 {
                    model.update(&mut buf); // sometimes merge several edits
                }
            }
            model.update(&mut buf);
        }
    }

    #[test]
    fn typing_updates_the_list_in_place() {
        let src = "intro\n\npara one\n\npara two\n\npara three\n".repeat(50);
        let mut buf = TextBuffer::from_string(src);
        let mut model = DocModel::new();
        let before = model.update(&mut buf).blocks.as_ptr();
        let at = buf.text().find("para two").unwrap() + 4;
        buf.replace(at..at, "X");
        let doc = model.update(&mut buf);
        assert!(doc.splice.is_some());
        assert_eq!(doc.blocks.as_ptr(), before, "the block list was copied");
    }

    #[test]
    fn a_held_list_is_copied_not_changed() {
        let mut buf = TextBuffer::from_string("one\n\ntwo\n".into());
        let mut model = DocModel::new();
        let held = Arc::clone(&model.update(&mut buf).blocks);
        buf.replace(0..0, "X");
        let doc = model.update(&mut buf);
        // the holder keeps the old offsets; the model has the new ones
        assert_eq!(held[1].range.start, 5);
        assert_eq!(doc.blocks[1].range.start, 6);
    }

    #[test]
    fn typing_in_a_paragraph_is_incremental() {
        let src = "intro\n\npara one\n\npara two\n\npara three\n".repeat(50);
        let mut buf = TextBuffer::from_string(src);
        let mut model = DocModel::new();
        let n = model.update(&mut buf).blocks.len();
        let at = buf.text().find("para two").unwrap() + 4;
        buf.replace(at..at, "X");
        let doc = model.update(&mut buf).clone();
        let sp = doc
            .splice
            .expect("edit inside a paragraph parses incrementally");
        assert!(sp.old.len() <= 4, "re-parsed {:?}", sp.old);
        assert_eq!(doc.blocks.len(), n);
        assert_eq!(sp.delta, 1);
    }

    #[test]
    fn two_rules_are_rules_not_front_matter() {
        use crate::md::parse::{BlockKind, parse};
        let blocks = parse("intro\n\n---\n\nmiddle text\n\n---\n\nend\n");
        let kinds: Vec<_> = blocks.iter().map(|b| b.kind.clone()).collect();
        assert_eq!(
            kinds,
            vec![
                BlockKind::Paragraph,
                BlockKind::Rule,
                BlockKind::Paragraph,
                BlockKind::Rule,
                BlockKind::Paragraph
            ]
        );
        // real front matter at the start is still recognized
        let fm = parse("---\ntitle: x\n---\n\nbody\n");
        assert_eq!(fm[0].kind, BlockKind::Metadata);
    }

    #[test]
    fn reference_definitions_force_a_full_parse() {
        let mut buf = TextBuffer::from_string("see [x][r]\n\npara\n\n[r]: http://e\n".into());
        let mut model = DocModel::new();
        model.update(&mut buf);
        buf.replace(0..0, "a");
        assert!(model.update(&mut buf).splice.is_none());
    }

    #[test]
    fn merge_composes_changes() {
        // "abcdef": replace "cd" by "XYZ" -> "abXYZef", then delete "Ze" -> "abXYf"
        let m = merge(&[
            Change {
                start: 2,
                removed: 2,
                inserted: 3,
            },
            Change {
                start: 4,
                removed: 2,
                inserted: 0,
            },
        ]);
        assert_eq!(
            m,
            Change {
                start: 2,
                removed: 3,
                inserted: 2
            }
        );
    }
}
