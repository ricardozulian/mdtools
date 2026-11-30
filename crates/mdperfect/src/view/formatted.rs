//! Terminal drawing of the formatted (word-processor) view. The caret
//! geometry itself lives in [`mdcore::geometry::cells::CellView`].

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::md::layout::SourceMap;
use crate::md::parse::{Block, BlockKind, flags};
use crate::term::screen::{Screen, Style};
use crate::theme::Theme;

pub use mdcore::geometry::cells::CellView as Formatted;

/// Terminal rendering for the cell-based formatted view.
pub trait FormattedDraw {
    /// Draws the formatted viewport rows starting at screen row `y0`.
    fn draw(
        &self,
        screen: &mut Screen,
        theme: &Theme,
        src: &str,
        sel: Option<Range<usize>>,
        y0: u16,
        rows: usize,
    );
}

impl FormattedDraw for Formatted {
    fn draw(
        &self,
        screen: &mut Screen,
        theme: &Theme,
        src: &str,
        sel: Option<Range<usize>>,
        y0: u16,
        rows: usize,
    ) {
        let (w, _) = screen.size();
        let blocks = self.blocks();
        for r in 0..rows {
            let y = y0 + r as u16;
            screen.fill(0, y, w, " ", theme.text);
            let Some(line) = self.layout.lines.get(self.scroll + r) else {
                continue;
            };
            let block = blocks.get(line.block);
            for seg in &line.segments {
                let style = seg_style(theme, block, seg.flags, &seg.source);
                match (&seg.source, &sel) {
                    (SourceMap::Linear(range), Some(s)) if ranges_touch(range, s) => {
                        // per-grapheme selection styling
                        let mut col = seg.col;
                        for ((si, _), dg) in src[range.clone()]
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
        // a color too: Terminal.app (macOS) does not draw the strikethrough line
        if style.fg == theme.text.fg {
            style.fg = theme.md.strike.fg;
        }
    }
    style
}
