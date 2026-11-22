//! The formatted (word-processor) view: renders the layout, projects the
//! caret both ways, and knows which caret positions are reachable.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::buffer::TextBuffer;
use crate::md::layout::{self, Layout, SourceMap};
use crate::md::parse::{self, Block, BlockKind, flags};
use crate::term::screen::{Screen, Style};
use crate::theme::Theme;

/// Cached parse/layout state for the formatted editor view.
pub struct Formatted {
    /// Parsed Markdown blocks for the cached buffer generation.
    pub blocks: Vec<Block>,
    /// Current source-mapped terminal layout.
    pub layout: Layout,
    version: u64,
    /// Top visible formatted row.
    pub scroll: usize,
}

impl Formatted {
    /// Creates an empty cache that is invalid until first use.
    pub fn new() -> Self {
        Formatted {
            blocks: Vec::new(),
            layout: Layout {
                lines: Vec::new(),
                width: 0,
            },
            version: u64::MAX,
            scroll: 0,
        }
    }

    /// Re-parse and re-layout when the buffer or viewport width changed.
    pub fn ensure(&mut self, buffer: &TextBuffer, width: u16) {
        if self.version == buffer.version() && self.layout.width == width.max(16) {
            return;
        }
        self.blocks = parse::parse(buffer.text());
        self.layout = layout::layout(buffer.text(), &self.blocks, width);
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

    /// Draws the formatted viewport and updates the hardware cursor target.
    pub fn draw(
        &self,
        screen: &mut Screen,
        theme: &Theme,
        src: &str,
        sel: Option<Range<usize>>,
        y0: u16,
        rows: usize,
    ) {
        let (w, _) = screen.size();
        for r in 0..rows {
            let y = y0 + r as u16;
            screen.fill(0, y, w, " ", theme.text);
            let Some(line) = self.layout.lines.get(self.scroll + r) else {
                continue;
            };
            let block = self.blocks.get(line.block);
            for seg in &line.segments {
                let style = seg_style(theme, block, seg.flags, &seg.source);
                match (&seg.source, &sel) {
                    (SourceMap::Linear(range), Some(s)) if ranges_touch(range, s) => {
                        // per-grapheme selection styling
                        let mut col = seg.col;
                        for ((si, sg), dg) in src[range.clone()]
                            .grapheme_indices(true)
                            .zip(seg.text.graphemes(true))
                        {
                            let off = range.start + si;
                            let gs = if s.contains(&off) {
                                theme.selection
                            } else {
                                style
                            };
                            screen.put(col, y, dg, gs);
                            col += dg.width().max(1) as u16;
                            let _ = sg;
                        }
                    }
                    (SourceMap::Anchor(a), Some(s)) if s.contains(a) => {
                        screen.print(seg.col, y, &seg.text, theme.selection);
                    }
                    _ => {
                        screen.print(seg.col, y, &seg.text, style);
                    }
                }
            }
        }
    }
}

fn ranges_touch(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Style for a segment: block kind sets the base, inline flags refine it.
fn seg_style(theme: &Theme, block: Option<&Block>, fl: u8, source: &SourceMap) -> Style {
    let is_synthetic = matches!(source, SourceMap::Anchor(_));
    let mut style = match block.map(|b| &b.kind) {
        Some(BlockKind::Heading(1)) => theme.md.heading1,
        Some(BlockKind::Heading(2)) => theme.md.heading2,
        Some(BlockKind::Heading(_)) => theme.md.heading3,
        Some(BlockKind::CodeBlock) => theme.md.code_block,
        Some(BlockKind::Html) => theme.md.html,
        Some(BlockKind::Metadata) => theme.md.meta,
        Some(BlockKind::Rule) => theme.md.rule,
        Some(BlockKind::Table { .. }) if is_synthetic => theme.md.table,
        _ => theme.text,
    };
    if is_synthetic && !matches!(block.map(|b| &b.kind), Some(BlockKind::Table { .. })) {
        // decorations: bullets, quote bars, checkboxes, rules
        if let Some(b) = block {
            if b.quote_depth > 0 || b.list.is_some() {
                style = theme.md.marker;
            }
            if matches!(b.kind, BlockKind::Rule) {
                style = theme.md.rule;
            }
        }
    }
    if fl & flags::CODE != 0 {
        style = Style {
            fg: theme.md.code.fg,
            bg: theme.md.code.bg,
            attrs: style.attrs | theme.md.code.attrs,
        };
    }
    if fl & flags::LINK != 0 {
        style = Style {
            fg: theme.md.link.fg,
            bg: theme.md.link.bg,
            attrs: style.attrs | theme.md.link.attrs,
        };
    }
    if fl & flags::BOLD != 0 {
        style.attrs |= theme.md.bold.attrs;
        if style.fg == theme.text.fg {
            style.fg = theme.md.bold.fg;
        }
    }
    if fl & flags::ITALIC != 0 {
        style.attrs |= theme.md.italic.attrs;
        if style.fg == theme.text.fg {
            style.fg = theme.md.italic.fg;
        }
    }
    if fl & flags::STRIKE != 0 {
        style.attrs |= theme.md.strike.attrs;
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_stepping_skips_concealed_bytes() {
        let buffer = TextBuffer::from_string("a **b** c\n".into());
        let mut f = Formatted::new();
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
        let mut f = Formatted::new();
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
}
