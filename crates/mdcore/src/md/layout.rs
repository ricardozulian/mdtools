//! Stage 2 of the render pipeline: soft-wrap the block model into visual
//! lines whose segments each map back to source bytes. `Layout` also hosts
//! the bidirectional cursor projection the view toggle depends on.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::md::parse::{Block, BlockKind, Span, SpanText};

#[derive(Debug, Clone, PartialEq, Eq)]
/// Relationship between displayed text and the Markdown source.
pub enum SourceMap {
    /// Display grapheme k corresponds to grapheme k of `src[range]`
    /// (display text may sanitize tabs to spaces, grapheme-for-grapheme).
    Linear(Range<usize>),
    /// Synthetic decoration (bullet, border, checkbox): resolves to one offset.
    Anchor(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// One styled run placed on a visual line.
pub struct Segment {
    /// Starting terminal column.
    pub col: u16,
    /// Display text after any grapheme-preserving sanitization.
    pub text: String,
    /// Inline formatting flags from [`crate::md::parse::flags`].
    pub flags: u8,
    /// Source bytes or source anchor represented by this run.
    pub source: SourceMap,
}

impl Segment {
    /// Returns terminal display width in cells.
    pub fn width(&self) -> u16 {
        self.text.width() as u16
    }

    fn end_col(&self) -> u16 {
        self.col + self.width()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// One formatted terminal row.
pub struct VisualLine {
    /// Index of the owning parsed block.
    pub block: usize,
    /// Where the caret lands when this line has no addressable text.
    pub anchor: usize,
    /// Ordered display segments on this row.
    pub segments: Vec<Segment>,
}

/// Complete formatted projection at one viewport width.
#[derive(Debug, Default)]
pub struct Layout {
    /// Formatted rows in display order.
    pub lines: Vec<VisualLine>,
    /// Layout width in terminal cells.
    pub width: u16,
    /// Index of the first line of each block (the blank line before a
    /// block belongs to it), plus `lines.len()` at the end.
    first_line: Vec<usize>,
    /// `range.end` of each block: the lookups binary-search it.
    block_end: Vec<usize>,
}

/// Grapheme-count-preserving display form of a source slice.
fn sanitize(s: &str) -> String {
    if s.contains('\t') {
        s.replace('\t', " ")
    } else {
        s.to_string()
    }
}

// ---------------------------------------------------------------- building

enum Tok {
    Word {
        range: Range<usize>,
        flags: u8,
    },
    Space {
        range: Range<usize>,
        flags: u8,
    },
    SynthWord {
        text: String,
        anchor: usize,
        flags: u8,
    },
    Break,
}

struct Builder<'a> {
    src: &'a str,
    width: u16,
    lines: Vec<VisualLine>,
}

impl<'a> Builder<'a> {
    /// Decoration segments starting a visual line of `block`.
    /// `first_line` is true only for the block's first visual line.
    fn prefix(&self, block: &Block) -> (Vec<Segment>, Vec<Segment>) {
        let mut first = Vec::new();
        let mut cont = Vec::new();
        let mut col = 0u16;
        let anchor = block.range.start;
        for _ in 0..block.quote_depth {
            let seg = Segment {
                col,
                text: "│ ".into(),
                flags: 0,
                source: SourceMap::Anchor(anchor),
            };
            col += 2;
            first.push(seg.clone());
            cont.push(seg);
        }
        if let Some(list) = &block.list {
            let pad = " ".repeat(list.depth * 2);
            if !pad.is_empty() {
                let seg = Segment {
                    col,
                    text: pad.clone(),
                    flags: 0,
                    source: SourceMap::Anchor(anchor),
                };
                col += seg.width();
                first.push(seg.clone());
                cont.push(seg);
            }
            let marker = list.display_marker();
            let mw = marker.width() as u16;
            if list.first {
                first.push(Segment {
                    col,
                    text: marker,
                    flags: 0,
                    source: SourceMap::Anchor(anchor),
                });
            } else {
                first.push(Segment {
                    col,
                    text: " ".repeat(mw as usize),
                    flags: 0,
                    source: SourceMap::Anchor(anchor),
                });
            }
            cont.push(Segment {
                col,
                text: " ".repeat(mw as usize),
                flags: 0,
                source: SourceMap::Anchor(anchor),
            });
        }
        (first, cont)
    }

    fn push_line(&mut self, block: usize, anchor: usize, segments: Vec<Segment>) {
        self.lines.push(VisualLine {
            block,
            anchor,
            segments,
        });
    }

    /// Append text to a line, merging with the previous segment when contiguous.
    fn append(segs: &mut Vec<Segment>, col: &mut u16, text: &str, fl: u8, source: SourceMap) {
        if let (Some(last), SourceMap::Linear(r)) = (segs.last_mut(), &source)
            && last.flags == fl
            && last.end_col() == *col
            && matches!(&last.source, SourceMap::Linear(lr) if lr.end == r.start)
        {
            last.text.push_str(text);
            if let SourceMap::Linear(lr) = &mut last.source {
                lr.end = r.end;
            }
            *col += text.width() as u16;
            return;
        }
        let seg = Segment {
            col: *col,
            text: text.to_string(),
            flags: fl,
            source,
        };
        *col += seg.width();
        segs.push(seg);
    }

    /// Wrap a paragraph-like block's spans to the viewport width.
    #[allow(unused_assignments)] // flush_line! resets state that later iterations read
    fn flow(&mut self, bi: usize, block: &Block) {
        let (first_prefix, cont_prefix) = self.prefix(block);
        let indent = first_prefix.iter().map(|s| s.width()).sum::<u16>();
        let avail = self.width.saturating_sub(indent).max(8);

        if block.spans.is_empty() {
            // empty block (e.g. a just-created list item): a zero-width
            // verbatim segment gives the caret a place to sit
            let mut segs = first_prefix.clone();
            segs.push(Segment {
                col: indent,
                text: String::new(),
                flags: 0,
                source: SourceMap::Linear(block.range.start..block.range.start),
            });
            self.push_line(bi, block.range.start, segs);
            return;
        }

        let mut toks: Vec<Tok> = Vec::new();
        for span in &block.spans {
            match &span.text {
                SpanText::Verbatim => {
                    let s = &self.src[span.range.clone()];
                    let mut start = span.range.start;
                    let mut is_ws = None::<bool>;
                    let mut chunk_start = start;
                    for (i, c) in s.char_indices() {
                        let ws = c.is_whitespace();
                        if is_ws != Some(ws) {
                            if is_ws.is_some() && chunk_start < span.range.start + i {
                                let r = chunk_start..span.range.start + i;
                                toks.push(if is_ws == Some(true) {
                                    Tok::Space {
                                        range: r,
                                        flags: span.flags,
                                    }
                                } else {
                                    Tok::Word {
                                        range: r,
                                        flags: span.flags,
                                    }
                                });
                            }
                            chunk_start = span.range.start + i;
                            is_ws = Some(ws);
                        }
                        start = span.range.start + i + c.len_utf8();
                    }
                    if chunk_start < start {
                        let r = chunk_start..span.range.end;
                        toks.push(if is_ws == Some(true) {
                            Tok::Space {
                                range: r,
                                flags: span.flags,
                            }
                        } else {
                            Tok::Word {
                                range: r,
                                flags: span.flags,
                            }
                        });
                    }
                }
                SpanText::Synthetic(text) => toks.push(Tok::SynthWord {
                    text: text.to_string(),
                    anchor: span.range.start,
                    flags: span.flags,
                }),
                SpanText::LineBreak => toks.push(Tok::Break),
            }
        }

        let mut segs = first_prefix.clone();
        let mut col = indent;
        let mut has_content = false;
        let mut pending_space: Option<(Range<usize>, u8)> = None;

        macro_rules! flush_line {
            () => {{
                let anchor = line_anchor(&segs, block.range.start);
                let done = std::mem::replace(&mut segs, cont_prefix.clone());
                self.push_line(bi, anchor, done);
                col = segs.last().map(|s| s.end_col()).unwrap_or(0);
                has_content = false;
                pending_space = None;
            }};
        }

        for tok in toks {
            match tok {
                Tok::Break => flush_line!(),
                Tok::Space { range, flags: fl } => {
                    if has_content {
                        pending_space = Some((range, fl));
                    }
                }
                Tok::Word { range, flags: fl } => {
                    let text = sanitize(&self.src[range.clone()]);
                    let w = text.width() as u16;
                    let sp_w = pending_space.as_ref().map(|_| 1u16).unwrap_or(0);
                    if has_content && col + sp_w + w > self.width {
                        flush_line!();
                    }
                    if let Some((sr, sf)) = pending_space.take() {
                        // render collapsed inter-word space, mapped to its source run
                        Builder::append(
                            &mut segs,
                            &mut col,
                            " ",
                            sf,
                            SourceMap::Linear(sr.start..sr.start + space_head(self.src, &sr)),
                        );
                    }
                    if w > avail {
                        // word longer than the line: hard-split by graphemes
                        let mut chunk = String::new();
                        let mut chunk_start = range.start;
                        let mut chunk_end = range.start;
                        for (gi, g) in self.src[range.clone()].grapheme_indices(true) {
                            let gw = g.width().max(1) as u16;
                            if col + chunk.width() as u16 + gw > self.width && !chunk.is_empty() {
                                Builder::append(
                                    &mut segs,
                                    &mut col,
                                    &sanitize(&chunk),
                                    fl,
                                    SourceMap::Linear(chunk_start..chunk_end),
                                );
                                flush_line!();
                                chunk.clear();
                                chunk_start = range.start + gi;
                            }
                            chunk.push_str(g);
                            chunk_end = range.start + gi + g.len();
                        }
                        if !chunk.is_empty() {
                            Builder::append(
                                &mut segs,
                                &mut col,
                                &sanitize(&chunk),
                                fl,
                                SourceMap::Linear(chunk_start..chunk_end),
                            );
                            has_content = true;
                        }
                    } else {
                        Builder::append(&mut segs, &mut col, &text, fl, SourceMap::Linear(range));
                        has_content = true;
                    }
                }
                Tok::SynthWord {
                    text,
                    anchor,
                    flags: fl,
                } => {
                    let w = text.width() as u16;
                    let sp_w = pending_space.as_ref().map(|_| 1u16).unwrap_or(0);
                    if has_content && col + sp_w + w > self.width {
                        flush_line!();
                    }
                    if let Some((sr, sf)) = pending_space.take() {
                        Builder::append(
                            &mut segs,
                            &mut col,
                            " ",
                            sf,
                            SourceMap::Linear(sr.start..sr.start + space_head(self.src, &sr)),
                        );
                    }
                    let seg = Segment {
                        col,
                        text,
                        flags: fl,
                        source: SourceMap::Anchor(anchor),
                    };
                    col += seg.width();
                    segs.push(seg);
                    has_content = true;
                }
            }
        }
        if let Some((sr, sf)) = pending_space.take() {
            // a space typed at the end of the block shows, so the caret
            // can sit after it (the parse makes it a span: see
            // `trailing_spaces` in md::parse)
            if col + 1 > self.width {
                flush_line!();
            }
            Builder::append(
                &mut segs,
                &mut col,
                " ",
                sf,
                SourceMap::Linear(sr.start..sr.start + space_head(self.src, &sr)),
            );
        }
        let anchor = line_anchor(&segs, block.range.start);
        self.push_line(bi, anchor, segs);
    }

    /// Code blocks, HTML and metadata: verbatim lines, no wrap (clipped).
    fn raw(&mut self, bi: usize, block: &Block) {
        let (first_prefix, cont_prefix) = self.prefix(block);
        let mut first_line = true;
        let mut emitted = false;
        for span in &block.spans {
            let SpanText::Verbatim = span.text else {
                continue;
            };
            let mut pos = span.range.start;
            for line in self.src[span.range.clone()].split_inclusive('\n') {
                let content = line.strip_suffix('\n').unwrap_or(line);
                let prefix = if first_line {
                    &first_prefix
                } else {
                    &cont_prefix
                };
                let mut segs = prefix.clone();
                let mut col = segs.last().map(|s| s.end_col()).unwrap_or(0);
                // clip to width, keeping the linear range in step
                let mut end = pos;
                let mut text = String::new();
                for (gi, g) in content.grapheme_indices(true) {
                    let gw = g.width().max(1) as u16;
                    if col + text.width() as u16 + gw > self.width {
                        break;
                    }
                    text.push_str(g);
                    end = pos + gi + g.len();
                }
                if !text.is_empty() {
                    Builder::append(
                        &mut segs,
                        &mut col,
                        &sanitize(&text),
                        span.flags,
                        SourceMap::Linear(pos..end),
                    );
                }
                let anchor = line_anchor(&segs, pos);
                self.push_line(bi, anchor, segs);
                first_line = false;
                emitted = true;
                pos += line.len();
            }
        }
        if !emitted {
            let (first_prefix, _) = self.prefix(block);
            let anchor = block.range.start;
            self.push_line(bi, anchor, first_prefix);
        }
    }

    fn rule(&mut self, bi: usize, block: &Block) {
        let (prefix, _) = self.prefix(block);
        let indent = prefix.last().map(|s| s.end_col()).unwrap_or(0);
        let mut segs = prefix;
        segs.push(Segment {
            col: indent,
            text: "─".repeat(self.width.saturating_sub(indent) as usize),
            flags: 0,
            source: SourceMap::Anchor(block.range.start),
        });
        self.push_line(bi, block.range.start, segs);
    }

    fn table(&mut self, bi: usize, block: &Block) {
        let BlockKind::Table { head, rows, .. } = &block.kind else {
            return;
        };
        let (prefix, _) = self.prefix(block);
        let indent = prefix.last().map(|s| s.end_col()).unwrap_or(0);
        let anchor = block.range.start;
        let ncols = head
            .len()
            .max(rows.iter().map(|r| r.len()).max().unwrap_or(0));
        if ncols == 0 {
            return;
        }
        let cell_text = |cell: &[Span]| -> String {
            cell.iter().map(|s| sanitize(s.display(self.src))).collect()
        };
        let mut widths = vec![3usize; ncols];
        for (i, cell) in head.iter().enumerate() {
            widths[i] = widths[i].max(cell_text(cell).width());
        }
        for row in rows {
            for (i, cell) in row.iter().enumerate() {
                if i < ncols {
                    widths[i] = widths[i].max(cell_text(cell).width());
                }
            }
        }

        let border = |l: char, m: char, r: char| -> String {
            let mut s = String::new();
            s.push(l);
            for (i, w) in widths.iter().enumerate() {
                s.push_str(&"─".repeat(w + 2));
                s.push(if i + 1 == ncols { r } else { m });
            }
            s
        };
        let synth = |col: u16, text: String| Segment {
            col,
            text,
            flags: 0,
            source: SourceMap::Anchor(anchor),
        };
        let push_border = |b: &mut Builder, l, m, r| {
            let mut segs = prefix.clone();
            segs.push(synth(indent, border(l, m, r)));
            b.push_line(bi, anchor, segs);
        };
        push_border(self, '┌', '┬', '┐');

        let push_row = |b: &mut Builder, cells: &[Vec<Span>]| {
            let mut segs = prefix.clone();
            let mut col = indent;
            #[allow(clippy::needless_range_loop)] // i indexes both widths and cells
            for i in 0..ncols {
                let seg = synth(col, "│ ".into());
                col += 2;
                segs.push(seg);
                let mut used = 0usize;
                if let Some(cell) = cells.get(i) {
                    for span in cell {
                        let text = sanitize(span.display(b.src));
                        if text.is_empty() {
                            continue;
                        }
                        // clip to column width
                        let remain = widths[i].saturating_sub(used);
                        let (shown, shown_bytes) = clip_graphemes(&text, remain);
                        if shown.is_empty() {
                            break;
                        }
                        let source = match &span.text {
                            SpanText::Verbatim => {
                                SourceMap::Linear(span.range.start..span.range.start + shown_bytes)
                            }
                            _ => SourceMap::Anchor(span.range.start),
                        };
                        let seg = Segment {
                            col,
                            text: shown.clone(),
                            flags: span.flags,
                            source,
                        };
                        col += seg.width();
                        used += shown.width();
                        segs.push(seg);
                    }
                }
                let pad = widths[i].saturating_sub(used) + 1;
                let seg = synth(col, " ".repeat(pad));
                col += pad as u16;
                segs.push(seg);
            }
            segs.push(synth(col, "│".into()));
            b.push_line(bi, anchor, segs);
        };

        if !head.is_empty() {
            push_row(self, head);
            push_border(self, '├', '┼', '┤');
        }
        for row in rows {
            push_row(self, row);
        }
        push_border(self, '└', '┴', '┘');
    }
}

/// Leading bytes of a whitespace run that display as the single wrap space.
fn space_head(src: &str, range: &Range<usize>) -> usize {
    src[range.clone()]
        .graphemes(true)
        .next()
        .map(|g| g.len())
        .unwrap_or(range.len())
}

fn clip_graphemes(text: &str, max_width: usize) -> (String, usize) {
    let mut out = String::new();
    let mut bytes = 0;
    for (i, g) in text.grapheme_indices(true) {
        let gw = g.width().max(1);
        if out.width() + gw > max_width {
            break;
        }
        out.push_str(g);
        bytes = i + g.len();
    }
    (out, bytes)
}

fn line_anchor(segs: &[Segment], fallback: usize) -> usize {
    segs.iter()
        .find_map(|s| match &s.source {
            SourceMap::Linear(r) => Some(r.start),
            SourceMap::Anchor(_) => None,
        })
        .unwrap_or(fallback)
}

/// Visual lines of `blocks[range]` (block indices stay global: the blank
/// line before a block depends on the block before it).
fn build_lines(src: &str, blocks: &[Block], range: Range<usize>, width: u16) -> Vec<VisualLine> {
    let mut b = Builder {
        src,
        width,
        lines: Vec::new(),
    };
    for bi in range {
        let block = &blocks[bi];
        if bi > 0 {
            // block ranges may swallow trailing newlines/blank lines; the last
            // span's end is the reliable "end of visible content" marker
            let prev = &blocks[bi - 1];
            let prev_end = prev
                .spans
                .last()
                .map(|s| s.range.end)
                .unwrap_or(prev.range.end)
                .min(block.range.start);
            let gap = &src[prev_end..block.range.start];
            let needed = if prev_end > 0 && src.as_bytes()[prev_end - 1] == b'\n' {
                1
            } else {
                2
            };
            if gap.matches('\n').count() >= needed {
                b.lines.push(VisualLine {
                    block: bi,
                    anchor: blocks[bi - 1].range.end,
                    segments: Vec::new(),
                });
            }
        }
        match &block.kind {
            BlockKind::Paragraph | BlockKind::Heading(_) => b.flow(bi, block),
            BlockKind::CodeBlock | BlockKind::Html | BlockKind::Metadata => b.raw(bi, block),
            BlockKind::Rule => b.rule(bi, block),
            BlockKind::Table { .. } => b.table(bi, block),
        }
    }
    b.lines
}

/// Builds a formatted, source-mapped layout for parsed Markdown blocks.
pub fn layout(src: &str, blocks: &[Block], width: u16) -> Layout {
    let width = width.max(16);
    let mut lines = build_lines(src, blocks, 0..blocks.len(), width);
    if lines.is_empty() {
        lines.push(VisualLine {
            block: 0,
            anchor: 0,
            segments: Vec::new(),
        });
    }
    let mut l = Layout {
        lines,
        width,
        first_line: Vec::new(),
        block_end: Vec::new(),
    };
    l.reindex(blocks);
    l
}

fn shift(v: usize, delta: isize) -> usize {
    (v as isize + delta) as usize
}

impl Layout {
    /// Rebuilds the block -> line index.
    fn reindex(&mut self, blocks: &[Block]) {
        self.block_end = blocks.iter().map(|b| b.range.end).collect();
        self.first_line = vec![self.lines.len(); blocks.len() + 1];
        for (i, line) in self.lines.iter().enumerate().rev() {
            if line.block < blocks.len() {
                self.first_line[line.block] = i;
            }
        }
        // a block without lines starts where the next block starts
        for k in (0..blocks.len()).rev() {
            self.first_line[k] = self.first_line[k].min(self.first_line[k + 1]);
        }
    }

    /// Updates the layout after the block list changed as `old` -> `new`
    /// (see [`crate::md::model::Splice`]): only the new blocks and the
    /// block after them are laid out again; the lines after them move by
    /// `delta` bytes. `blocks` is the new block list. Returns false when
    /// the layout does not match the splice (the caller lays out in full).
    pub fn splice(
        &mut self,
        src: &str,
        blocks: &[Block],
        old: Range<usize>,
        new: Range<usize>,
        delta: isize,
    ) -> bool {
        let n_old = self.block_end.len();
        if n_old == 0
            || blocks.is_empty()
            || old.start != new.start
            || old.end > n_old
            || new.end > blocks.len()
            || n_old - old.end != blocks.len() - new.end
        {
            return false;
        }
        // the block after the splice gets its blank line from the last
        // spliced block, so it is laid out again too
        let o_end = (old.end + 1).min(n_old);
        let n_end = (new.end + 1).min(blocks.len());
        let lo = self.first_line[new.start];
        let hi = self.first_line[o_end];
        let fresh = build_lines(src, blocks, new.start..n_end, self.width);
        let block_shift = n_end as isize - o_end as isize;
        for line in &mut self.lines[hi..] {
            line.block = shift(line.block, block_shift);
            line.anchor = shift(line.anchor, delta);
            for seg in &mut line.segments {
                match &mut seg.source {
                    SourceMap::Linear(r) => *r = shift(r.start, delta)..shift(r.end, delta),
                    SourceMap::Anchor(a) => *a = shift(*a, delta),
                }
            }
        }
        self.lines.splice(lo..hi, fresh);
        if self.lines.is_empty() {
            return false;
        }
        self.reindex(blocks);
        true
    }

    /// The first line that can hold a source position at or after
    /// `offset`: the first line of the first block that does not end
    /// before it (the last block's lines when all end before it).
    fn scan_start(&self, offset: usize) -> usize {
        let n = self.block_end.len();
        if n == 0 {
            return 0;
        }
        let k = self.block_end.partition_point(|&e| e < offset).min(n - 1);
        self.first_line[k].min(self.lines.len())
    }
}

// ---------------------------------------------------------------- mapping

impl Layout {
    /// Project a source offset to (row, col). Offsets inside concealed
    /// syntax snap to the nearest visible position, preferring the right.
    pub fn visual_of(&self, src: &str, offset: usize) -> (usize, u16) {
        // no line before the scan start holds `offset` or a later position
        let start = self.scan_start(offset);
        let mut last = None;
        for (row, line) in self.lines.iter().enumerate().skip(start) {
            for seg in &line.segments {
                if let SourceMap::Linear(r) = &seg.source {
                    if r.start <= offset && offset <= r.end {
                        let col = seg.col + width_up_to(src, r, &seg.text, offset);
                        return (row, col);
                    }
                    if r.start > offset {
                        return (row, seg.col);
                    }
                    last = Some((row, seg.end_col()));
                }
            }
        }
        last.unwrap_or_else(|| self.last_position(start))
    }

    /// The end of the last verbatim segment before line `before`.
    fn last_position(&self, before: usize) -> (usize, u16) {
        let lines = &self.lines[..before.min(self.lines.len())];
        for (row, line) in lines.iter().enumerate().rev() {
            let seg = line
                .segments
                .iter()
                .rev()
                .find(|s| matches!(s.source, SourceMap::Linear(_)));
            if let Some(seg) = seg {
                return (row, seg.end_col());
            }
        }
        (0, 0)
    }

    /// Resolve a visual position to a source offset — the canonical one.
    ///
    /// Boundary rule: where concealed delimiters make two offsets share a
    /// column, the seam resolves to the offset *before* the styled run's
    /// opening delimiter (left edge) and *inside* the delimiters at its
    /// right edge — so typed characters inherit the style of the character
    /// to their left, like a classic word processor.
    pub fn offset_at(&self, src: &str, row: usize, col: u16) -> usize {
        let Some(line) = self.lines.get(row.min(self.lines.len().saturating_sub(1))) else {
            return 0;
        };
        let mut fallback = line.anchor;
        // (end offset, end column) of the previous verbatim segment
        let mut prev_end: Option<(usize, u16)> = None;
        for seg in &line.segments {
            match &seg.source {
                SourceMap::Linear(r) => {
                    if col <= seg.col {
                        // Zero-width seam (concealed delimiters only): the
                        // column is shared, resolve before them — typed text
                        // inherits the style to the left. If synthetic cells
                        // sit in between, this column is a distinct caret.
                        if let Some((pe, pc)) = prev_end
                            && pe < r.start
                            && pc == col
                        {
                            return pe;
                        }
                        return r.start;
                    }
                    if col < seg.end_col() {
                        return offset_in_seg(src, r, &seg.text, col - seg.col);
                    }
                    prev_end = Some((r.end, seg.end_col()));
                    fallback = r.end;
                }
                SourceMap::Anchor(a) => {
                    if col < seg.end_col() && col >= seg.col && prev_end.is_none() {
                        return *a;
                    }
                    if line
                        .segments
                        .iter()
                        .all(|s| matches!(s.source, SourceMap::Anchor(_)))
                    {
                        fallback = *a;
                    }
                }
            }
        }
        fallback.min(src.len())
    }

    /// True when the caret can sit at `offset` in this layout.
    pub fn is_caret(&self, offset: usize) -> bool {
        let start = self.scan_start(offset);
        for seg in self.lines[start..].iter().flat_map(|l| &l.segments) {
            if let SourceMap::Linear(r) = &seg.source {
                if r.start <= offset && offset <= r.end {
                    return true;
                }
                if r.start > offset {
                    return false;
                }
            }
        }
        false
    }

    /// Source bytes of the visible grapheme whose cells end exactly at
    /// `col` on `row` — what Backspace removes.
    pub fn grapheme_ending_at(&self, src: &str, row: usize, col: u16) -> Option<Range<usize>> {
        self.scan_row(src, row, |gcol, gw, range| {
            (gcol + gw == col).then_some(range)
        })
    }

    /// Source bytes of the visible grapheme covering `col` on `row` —
    /// what Delete removes.
    pub fn grapheme_at(&self, src: &str, row: usize, col: u16) -> Option<Range<usize>> {
        self.scan_row(src, row, |gcol, gw, range| {
            (gcol <= col && col < gcol + gw).then_some(range)
        })
    }

    fn scan_row<F>(&self, src: &str, row: usize, mut pick: F) -> Option<Range<usize>>
    where
        F: FnMut(u16, u16, Range<usize>) -> Option<Range<usize>>,
    {
        let line = self.lines.get(row)?;
        for seg in &line.segments {
            let SourceMap::Linear(r) = &seg.source else {
                continue;
            };
            let mut gcol = seg.col;
            for ((si, sg), dg) in src[r.clone()]
                .grapheme_indices(true)
                .zip(seg.text.graphemes(true))
            {
                let gw = dg.width().max(1) as u16;
                let range = r.start + si..r.start + si + sg.len();
                if let Some(hit) = pick(gcol, gw, range) {
                    return Some(hit);
                }
                gcol += gw;
            }
        }
        None
    }
}

/// Display width of the graphemes of `src[range]` before `offset`.
fn width_up_to(src: &str, range: &Range<usize>, display: &str, offset: usize) -> u16 {
    let slice = &src[range.clone()];
    let mut w = 0u16;
    for ((si, _), dg) in slice.grapheme_indices(true).zip(display.graphemes(true)) {
        if range.start + si >= offset {
            break;
        }
        w += dg.width().max(1) as u16;
    }
    w
}

/// Source offset of the grapheme at display column `col` within a segment.
fn offset_in_seg(src: &str, range: &Range<usize>, display: &str, col: u16) -> usize {
    let slice = &src[range.clone()];
    let mut w = 0u16;
    for ((si, _), dg) in slice.grapheme_indices(true).zip(display.graphemes(true)) {
        let gw = dg.width().max(1) as u16;
        if w + gw > col {
            return range.start + si;
        }
        w += gw;
    }
    range.end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::parse::parse;

    fn lay(src: &str, width: u16) -> (Vec<Block>, Layout) {
        let blocks = parse(src);
        let l = layout(src, &blocks, width);
        (blocks, l)
    }

    fn line_text(l: &VisualLine) -> String {
        let mut out = String::new();
        for seg in &l.segments {
            while out.width() < seg.col as usize {
                out.push(' ');
            }
            out.push_str(&seg.text);
        }
        out
    }

    #[test]
    fn wraps_paragraph_and_conceals_syntax() {
        let src = "Some **bold** text here\n";
        let (_, l) = lay(src, 80);
        assert_eq!(l.lines.len(), 1);
        assert_eq!(line_text(&l.lines[0]), "Some bold text here");
    }

    #[test]
    fn wrap_at_width() {
        let src = "aaa bbb ccc ddd\n";
        let (_, l) = lay(src, 16);
        // "aaa bbb ccc" fits in 11 cols; wrapping happens beyond width 16
        let texts: Vec<String> = l.lines.iter().map(line_text).collect();
        assert!(!texts.is_empty());
        for t in &texts {
            assert!(t.width() <= 16, "line too wide: {t:?}");
        }
        assert_eq!(texts.join(" "), "aaa bbb ccc ddd");
    }

    #[test]
    fn list_marker_becomes_bullet() {
        let src = "- item text\n- [x] done\n";
        let (_, l) = lay(src, 40);
        assert_eq!(line_text(&l.lines[0]), "• item text");
        assert_eq!(line_text(&l.lines[1]), "• [×] done");
    }

    #[test]
    fn quote_bar_prefix() {
        let src = "> quoted words\n";
        let (_, l) = lay(src, 40);
        assert_eq!(line_text(&l.lines[0]), "│ quoted words");
    }

    #[test]
    fn round_trip_every_offset() {
        let fixtures = [
            "# Title\n\nSome **bold** and *italic* text `code` [link](http://x) end\n",
            "- one\n- two words here\n  continued\n\n1. first\n2. second\n",
            "> quote line one\n> and two\n\n```\nlet x = 1;\nlet y = 2;\n```\n",
            "para one\n\npara two with a much longer line that will certainly wrap at narrow widths\n",
            "| a | b |\n|---|---|\n| 1 | 2 |\n\ntail\n",
        ];
        for src in fixtures {
            let blocks = parse(src);
            for width in [20u16, 40, 80] {
                let l = layout(src, &blocks, width);
                for off in 0..=src.len() {
                    if !src.is_char_boundary(off) || !l.is_caret(off) {
                        continue;
                    }
                    let (row, col) = l.visual_of(src, off);
                    let back = l.offset_at(src, row, col);
                    // at styled-run seams two offsets share a column; the
                    // canonical one must be visually equivalent and stable
                    assert!(
                        back == off || l.visual_of(src, back) == (row, col),
                        "round trip failed at offset {off}->{back} (row {row}, col {col}) width {width} in {src:?}"
                    );
                    let (r2, c2) = l.visual_of(src, back);
                    assert_eq!(
                        l.offset_at(src, r2, c2),
                        back,
                        "canonical offset not stable at {off}->{back} width {width} in {src:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_linear_segment_matches_source_graphemes() {
        let src = "# T\n\nsome **bold** text\n\n- item one\n\n> quote\n";
        let blocks = parse(src);
        let l = layout(src, &blocks, 30);
        for line in &l.lines {
            for seg in &line.segments {
                if let SourceMap::Linear(r) = &seg.source {
                    let sg = src[r.clone()].graphemes(true).count();
                    let dg = seg.text.graphemes(true).count();
                    assert_eq!(sg, dg, "grapheme count mismatch in {seg:?}");
                }
            }
        }
    }

    #[test]
    fn concealed_offset_resolves_before_delimiters() {
        let src = "a **b** c\n";
        let (_, l) = lay(src, 40);
        // offset 3 (inside the opening "**") displays at the 'b' column…
        let (row, col) = l.visual_of(src, 3);
        let (brow, bcol) = l.visual_of(src, 4); // offset of 'b' itself
        assert_eq!((row, col), (brow, bcol));
        // …and that column canonically resolves to offset 2, *before* the
        // "**" — typing there stays unbold (left-edge boundary rule)
        assert_eq!(l.offset_at(src, row, col), 2);
        // the right edge of the run resolves *inside* the delimiters:
        // after 'b' (offset 5, before the closing "**")
        let (erow, ecol) = l.visual_of(src, 5);
        assert_eq!(l.offset_at(src, erow, ecol), 5);
    }

    #[test]
    fn empty_doc_has_one_line() {
        let (_, l) = lay("", 40);
        assert_eq!(l.lines.len(), 1);
        assert_eq!(l.offset_at("", 0, 0), 0);
    }

    #[test]
    fn blank_line_between_loose_blocks_only() {
        let src = "- a\n- b\n\npara\n";
        let (_, l) = lay(src, 40);
        let texts: Vec<String> = l.lines.iter().map(line_text).collect();
        // two tight list lines, blank, then para
        assert_eq!(texts[0], "• a");
        assert_eq!(texts[1], "• b");
        assert_eq!(texts[2], "");
        assert_eq!(texts[3], "para");
    }

    #[test]
    fn table_renders_box_drawing() {
        let src = "| ab | c |\n|----|---|\n| 1 | 22 |\n";
        let (_, l) = lay(src, 40);
        let texts: Vec<String> = l.lines.iter().map(line_text).collect();
        assert!(texts[0].starts_with('┌'), "got {:?}", texts[0]);
        assert!(texts[1].contains("ab"));
        assert!(texts[2].starts_with('├'));
        assert!(texts[3].contains("22"));
        assert!(texts[4].starts_with('└'));
    }
}
