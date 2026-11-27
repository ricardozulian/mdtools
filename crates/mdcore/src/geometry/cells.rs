//! Terminal-cell geometries. [`CellView`] caches the cell layout of the
//! formatted view, projects the caret both ways, and knows which caret
//! positions are reachable. [`CellMarkup`] is the raw-source view: one
//! buffer line per screen row, tabs expanded. Drawing lives in the front end.

use std::ops::Range;
use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::buffer::TextBuffer;
use crate::geometry::Geometry;
use crate::md::layout::{self, Layout};
use crate::md::model::{BlocksRef, DocBlocks};
use crate::md::parse::{self, Block};

/// Tab stop width of the cell-based markup view.
pub const TAB_STOP: usize = 4;

/// Cached parse/layout state for the cell-based formatted editor view.
pub struct CellView {
    /// Parsed Markdown blocks for the cached buffer generation (weak: the
    /// editor's parse model owns them).
    blocks: BlocksRef,
    /// Blocks this view parsed itself ([`CellView::ensure`]).
    own: Arc<Vec<Block>>,
    /// Current source-mapped cell layout.
    pub layout: Layout,
    version: u64,
    /// Top visible formatted row.
    pub scroll: usize,
    /// Viewport width in cells, used by [`Geometry::sync`].
    pub width: u16,
    /// Viewport height in rows (one page).
    pub page_rows: usize,
}

impl Default for CellView {
    fn default() -> Self {
        Self::new()
    }
}

impl CellView {
    /// Creates an empty cache that is invalid until first use.
    pub fn new() -> Self {
        CellView {
            blocks: BlocksRef::default(),
            own: Arc::default(),
            layout: Layout::default(),
            version: u64::MAX,
            scroll: 0,
            width: 80,
            page_rows: 1,
        }
    }

    /// Re-parse and re-layout when the buffer or viewport width changed.
    pub fn ensure(&mut self, buffer: &TextBuffer, width: u16) {
        if self.version == buffer.version() && self.layout.width == width.max(16) {
            return;
        }
        self.own = Arc::new(parse::parse(buffer.text()));
        let blocks = Arc::clone(&self.own);
        self.relayout(buffer, &blocks, width);
    }

    /// True when a layout at `width` exists (maybe for an older version).
    pub fn has_layout(&self, width: u16) -> bool {
        self.version != u64::MAX && self.layout.width == width.max(16)
    }

    /// The blocks laid out (empty after the document changed, until the
    /// next sync).
    pub fn blocks(&self) -> Arc<Vec<Block>> {
        self.blocks.current()
    }

    /// Brings the layout up to `doc`: when the block list changed by a
    /// known splice from the version laid out, only the changed blocks are
    /// laid out again; otherwise the whole document is.
    pub fn ensure_doc(&mut self, buffer: &TextBuffer, doc: &DocBlocks, width: u16) {
        if self.version == buffer.version() && self.layout.width == width.max(16) {
            return;
        }
        if let Some(sp) = &doc.splice
            && doc.version == buffer.version()
            && sp.from == self.version
            && sp.to == doc.version
            && self.layout.width == width.max(16)
            && self.layout.splice(
                buffer.text(),
                &doc.blocks,
                sp.old.clone(),
                sp.new.clone(),
                sp.delta,
            )
        {
            self.blocks.set(&doc.blocks);
            self.own = Arc::default();
            self.version = buffer.version();
            #[cfg(test)]
            debug_assert_eq!(
                self.layout.lines,
                layout::layout(buffer.text(), &doc.blocks, width).lines,
                "incremental layout differs from a full layout"
            );
            return;
        }
        self.own = Arc::default();
        self.relayout(buffer, &doc.blocks, width);
    }

    fn relayout(&mut self, buffer: &TextBuffer, blocks: &Arc<Vec<Block>>, width: u16) {
        self.layout = layout::layout(buffer.text(), blocks, width);
        self.blocks.set(blocks);
        self.version = buffer.version();
    }

    /// Projects a source byte offset to a formatted row and column.
    pub fn visual_of(&self, src: &str, offset: usize) -> (usize, u16) {
        self.layout.visual_of(src, offset)
    }

    /// Projects a formatted row and column back to a source byte offset.
    pub fn offset_at(&self, src: &str, row: usize, col: u16) -> usize {
        self.layout.offset_at(src, row, col)
    }

    /// Next reachable caret offset to the right of `offset`.
    pub fn next_caret(&self, buffer: &TextBuffer, offset: usize) -> usize {
        let mut off = offset;
        while off < buffer.len() {
            off = buffer.next_grapheme(off);
            if self.layout.is_caret(off) {
                // canonicalize through the projection so seams resolve stably
                let (r, c) = self.visual_of(buffer.text(), off);
                let canon = self.offset_at(buffer.text(), r, c);
                if canon > offset {
                    return canon;
                }
            }
        }
        offset
    }

    /// Previous reachable caret offset to the left of `offset`.
    pub fn prev_caret(&self, buffer: &TextBuffer, offset: usize) -> usize {
        let mut off = offset;
        while off > 0 {
            off = buffer.prev_grapheme(off);
            if self.layout.is_caret(off) {
                let (r, c) = self.visual_of(buffer.text(), off);
                let canon = self.offset_at(buffer.text(), r, c);
                if canon < offset {
                    return canon;
                }
            }
        }
        offset
    }

    /// Nearest reachable caret at or after `offset` (used after word jumps).
    pub fn snap(&self, buffer: &TextBuffer, offset: usize) -> usize {
        let (r, c) = self.visual_of(buffer.text(), offset.min(buffer.len()));
        self.offset_at(buffer.text(), r, c)
    }

    /// Returns the number of formatted visual lines.
    pub fn line_count(&self) -> usize {
        self.layout.lines.len()
    }

    /// Keep the caret's row inside the viewport.
    pub fn ensure_visible(&mut self, src: &str, cursor: usize, view_rows: usize) {
        let (row, _) = self.visual_of(src, cursor);
        let max_top = self.line_count().saturating_sub(view_rows);
        self.scroll = self.scroll.min(max_top);
        if row < self.scroll {
            self.scroll = row;
        } else if row >= self.scroll + view_rows {
            self.scroll = row + 1 - view_rows;
        }
    }
}

impl Geometry for CellView {
    fn sync(&mut self, buffer: &TextBuffer, doc: &DocBlocks) {
        let width = self.width;
        self.ensure_doc(buffer, doc, width);
    }

    fn snap(&mut self, buffer: &TextBuffer, offset: usize) -> usize {
        CellView::snap(self, buffer, offset)
    }

    fn next_caret(&mut self, buffer: &TextBuffer, offset: usize) -> usize {
        CellView::next_caret(self, buffer, offset)
    }

    fn prev_caret(&mut self, buffer: &TextBuffer, offset: usize) -> usize {
        CellView::prev_caret(self, buffer, offset)
    }

    fn grapheme_before(&mut self, buffer: &TextBuffer, caret: usize) -> Option<Range<usize>> {
        let (row, col) = self.visual_of(buffer.text(), caret);
        self.layout.grapheme_ending_at(buffer.text(), row, col)
    }

    fn grapheme_after(&mut self, buffer: &TextBuffer, caret: usize) -> Option<Range<usize>> {
        let (row, col) = self.visual_of(buffer.text(), caret);
        self.layout.grapheme_at(buffer.text(), row, col)
    }

    fn row_start(&mut self, buffer: &TextBuffer, caret: usize) -> usize {
        let (row, _) = self.visual_of(buffer.text(), caret);
        self.offset_at(buffer.text(), row, 0)
    }

    fn row_end(&mut self, buffer: &TextBuffer, caret: usize) -> usize {
        let (row, _) = self.visual_of(buffer.text(), caret);
        self.offset_at(buffer.text(), row, u16::MAX)
    }

    fn caret_x(&mut self, buffer: &TextBuffer, caret: usize) -> f32 {
        self.visual_of(buffer.text(), caret).1 as f32
    }

    fn vertical(&mut self, buffer: &TextBuffer, caret: usize, goal_x: f32, rows: isize) -> usize {
        let src = buffer.text();
        let (row, _) = self.visual_of(src, caret);
        let goal = goal_x.max(0.0).round() as u16;
        let max_row = self.line_count().saturating_sub(1) as isize;
        let target = (row as isize + rows).clamp(0, max_row) as usize;
        if target == row {
            return caret;
        }
        // probe outward from the target row, skipping rows the caret
        // cannot enter (blank lines, table borders, rules)
        let step = rows.signum();
        let mut probe = target as isize;
        while (0..=max_row).contains(&probe) {
            let candidate = self.offset_at(src, probe as usize, goal);
            let (candidate_row, _) = self.visual_of(src, candidate);
            let reached = if step < 0 {
                candidate_row < row && candidate_row <= target
            } else {
                candidate_row > row && candidate_row >= target
            };
            if reached {
                // a skipped row's anchor can map to a later row (a blank
                // line before an empty line): land on that row at the goal
                return if candidate_row == probe as usize {
                    candidate
                } else {
                    self.offset_at(src, candidate_row, goal)
                };
            }
            probe += step;
        }
        caret
    }

    fn page_rows(&self) -> usize {
        self.page_rows.max(1)
    }
}

/// Markup (raw source) geometry of the terminal view: one buffer line per
/// row, horizontal scroll instead of wrap, tabs expanded to [`TAB_STOP`].
#[derive(Default)]
pub struct CellMarkup {
    /// Viewport height in rows (one page).
    pub page_rows: usize,
}

impl Geometry for CellMarkup {
    fn sync(&mut self, _buffer: &TextBuffer, _doc: &DocBlocks) {}

    fn snap(&mut self, _buffer: &TextBuffer, offset: usize) -> usize {
        offset
    }

    fn next_caret(&mut self, buffer: &TextBuffer, offset: usize) -> usize {
        buffer.next_grapheme(offset)
    }

    fn prev_caret(&mut self, buffer: &TextBuffer, offset: usize) -> usize {
        buffer.prev_grapheme(offset)
    }

    fn grapheme_before(&mut self, buffer: &TextBuffer, caret: usize) -> Option<Range<usize>> {
        (caret > 0).then(|| buffer.prev_grapheme(caret)..caret)
    }

    fn grapheme_after(&mut self, buffer: &TextBuffer, caret: usize) -> Option<Range<usize>> {
        (caret < buffer.len()).then(|| caret..buffer.next_grapheme(caret))
    }

    fn row_start(&mut self, buffer: &TextBuffer, caret: usize) -> usize {
        buffer.line_start(buffer.line_of(caret))
    }

    fn row_end(&mut self, buffer: &TextBuffer, caret: usize) -> usize {
        buffer.line_range(buffer.line_of(caret)).end
    }

    fn caret_x(&mut self, buffer: &TextBuffer, caret: usize) -> f32 {
        let line = buffer.line_of(caret);
        visual_col(buffer.line(line), caret - buffer.line_start(line)) as f32
    }

    fn vertical(&mut self, buffer: &TextBuffer, caret: usize, goal_x: f32, rows: isize) -> usize {
        let line = buffer.line_of(caret);
        let target = (line as isize + rows).clamp(0, buffer.line_count() as isize - 1) as usize;
        let col = goal_x.max(0.0).round() as usize;
        buffer.line_start(target) + offset_at_visual_col(buffer.line(target), col)
    }

    fn page_rows(&self) -> usize {
        self.page_rows.max(1)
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

    #[test]
    fn caret_stepping_skips_concealed_bytes() {
        let buffer = TextBuffer::from_string("a **b** c\n".into());
        let mut f = CellView::new();
        f.ensure(&buffer, 40);
        // step right from 0: a(0) -> 1 -> before-b(2) -> …
        let mut off = 0;
        let mut seen = vec![0];
        for _ in 0..10 {
            let next = f.next_caret(&buffer, off);
            if next == off {
                break;
            }
            off = next;
            seen.push(off);
        }
        // never lands strictly inside the "**" pairs (3 or 6)
        assert!(
            !seen.contains(&3),
            "caret entered opening delimiter: {seen:?}"
        );
        assert!(
            !seen.contains(&6),
            "caret entered closing delimiter: {seen:?}"
        );
        // and stepping back reaches 0 again
        for _ in 0..seen.len() {
            off = f.prev_caret(&buffer, off);
        }
        assert_eq!(off, 0);
    }

    #[test]
    fn toggle_preserves_cursor_byte_offset() {
        // the invariant is trivial by design (cursor IS the byte offset),
        // but verify the projection is sane for a mid-document position
        let src = "# H\n\nsome **bold** text\n";
        let buffer = TextBuffer::from_string(src.into());
        let mut f = CellView::new();
        f.ensure(&buffer, 40);
        // mid-run offsets round-trip exactly
        let bold_o = src.find("old").unwrap();
        let (row, col) = f.visual_of(src, bold_o);
        assert_eq!(f.offset_at(src, row, col), bold_o);
        // the run's left edge resolves canonically before the "**"
        let bold_b = src.find("bold").unwrap();
        let (row, col) = f.visual_of(src, bold_b);
        assert_eq!(f.offset_at(src, row, col), bold_b - 2);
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
    fn new_buffer_invalidates_cached_layout() {
        // a fresh buffer must never reuse the layout of the previous one
        let mut f = CellView::new();
        let a = TextBuffer::from_string("first doc\n".into());
        f.ensure(&a, 40);
        let b = TextBuffer::from_string("# other\n".into());
        f.ensure(&b, 40);
        assert_eq!(f.blocks().len(), 1);
        assert!(matches!(
            f.blocks()[0].kind,
            crate::md::parse::BlockKind::Heading(1)
        ));
    }

    /// Deterministic pseudo-random numbers (no dependency).
    struct Lcg(u64);
    impl Lcg {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) % n.max(1) as u64) as usize
        }
    }

    const CORPUS: &str = "# Title\n\nSome **bold** and *it* text that wraps a little.\n\n- one\n- two\n  more\n\n1. a\n2. b\n\n> quote\n> more\n\npara\nline\n\n```\ncode\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\n    indented\n\nlast para\n";

    const TOKENS: &[&str] = &[
        "x", " ", "\n", "\n\n", "**", "*", "`", "```", "- ", "> ", "# ", "|", "---", "1. ", "    ",
        "word", "é", "日本", "\t",
    ];

    /// The lookups before the block index: a scan of every line.
    fn visual_of_by_scan(l: &Layout, src: &str, offset: usize) -> (usize, u16) {
        let mut after = None;
        let mut last = (0usize, 0u16);
        for (row, line) in l.lines.iter().enumerate() {
            for seg in &line.segments {
                if let layout::SourceMap::Linear(r) = &seg.source {
                    if r.start <= offset && offset <= r.end {
                        let mut f = Layout::default();
                        f.lines = vec![line.clone()];
                        return (row, f.visual_of(src, offset).1);
                    }
                    if after.is_none() && r.start > offset {
                        after = Some((row, seg.col));
                    }
                    last = (row, seg.col + seg.width());
                }
            }
        }
        after.unwrap_or(last)
    }

    fn is_caret_by_scan(l: &Layout, offset: usize) -> bool {
        l.lines.iter().flat_map(|l| &l.segments).any(|seg| {
            matches!(&seg.source, layout::SourceMap::Linear(r) if r.start <= offset && offset <= r.end)
        })
    }

    #[test]
    fn indexed_lookups_match_a_full_scan() {
        let src = CORPUS.repeat(3);
        let buffer = TextBuffer::from_string(src.clone());
        for width in [16u16, 30, 80] {
            let mut f = CellView::new();
            f.ensure(&buffer, width);
            for off in 0..=src.len() {
                if !src.is_char_boundary(off) {
                    continue;
                }
                assert_eq!(
                    f.layout.visual_of(&src, off),
                    visual_of_by_scan(&f.layout, &src, off),
                    "visual_of({off}) at width {width}"
                );
                assert_eq!(
                    f.layout.is_caret(off),
                    is_caret_by_scan(&f.layout, off),
                    "is_caret({off}) at width {width}"
                );
            }
        }
    }

    #[test]
    fn random_edits_lay_out_like_a_full_layout() {
        // CellView::ensure_doc asserts incremental == full layout in tests
        use crate::md::model::DocModel;
        let mut rng = Lcg(7);
        let mut incremental = 0;
        for round in 0..30 {
            let mut buf = TextBuffer::from_string(CORPUS.repeat(1 + round % 3));
            let mut model = DocModel::new();
            let mut view = CellView::new();
            let width = [20u16, 40, 80][round % 3];
            let doc = model.update(&mut buf).clone();
            view.ensure_doc(&buf, &doc, width);
            for _ in 0..150 {
                let len = buf.len();
                let mut at = rng.below(len + 1);
                while !buf.text().is_char_boundary(at) {
                    at -= 1;
                }
                if rng.below(3) == 0 && at < len {
                    let mut end = (at + 1 + rng.below(6)).min(len);
                    while !buf.text().is_char_boundary(end) {
                        end += 1;
                    }
                    buf.replace(at..end, "");
                } else {
                    buf.replace(at..at, TOKENS[rng.below(TOKENS.len())]);
                }
                if rng.below(4) != 0 {
                    let doc = model.update(&mut buf).clone();
                    if doc.splice.as_ref().is_some_and(|s| s.from == view.version) {
                        incremental += 1;
                    }
                    view.ensure_doc(&buf, &doc, width);
                }
            }
        }
        assert!(incremental > 1000, "only {incremental} incremental layouts");
    }

    #[test]
    fn editing_through_the_editor_does_not_copy_the_block_list() {
        use crate::editor::{EditCmd, Editor, ViewMode};
        let src = "intro\n\npara one\n\npara two\n\npara three\n".repeat(50);
        let mut ed = Editor::from_text(&src);
        ed.view = ViewMode::Formatted;
        let mut v = CellView::new();
        ed.cursor = src.find("para two").unwrap() + 4;
        ed.exec(EditCmd::Insert("x".into()), &mut v);
        let before = ed.doc().blocks.as_ptr();
        for c in ["y", "z", " "] {
            ed.exec(EditCmd::Insert(c.into()), &mut v);
        }
        assert_eq!(
            ed.doc().blocks.as_ptr(),
            before,
            "the block list was copied"
        );
        // the view still sees the current blocks after its sync
        let doc = ed.doc();
        v.sync(&ed.buffer, &doc);
        assert_eq!(v.blocks().len(), doc.blocks.len());
    }
}
