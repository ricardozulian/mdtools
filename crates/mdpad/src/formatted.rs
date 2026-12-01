//! Formatted (WYSIWYG) view: each Markdown block becomes one or more egui
//! galleys whose characters map back to source bytes. Concealed syntax has
//! no characters; the boundary rule matches the terminal view exactly, so
//! the shared editing rules behave the same in both front ends.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use eframe::egui::text::{CCursor, LayoutJob, TextFormat};
use eframe::egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, Galley, Painter, Pos2, Rect, Stroke, Vec2,
    pos2, vec2,
};
use mdcore::buffer::TextBuffer;
use mdcore::geometry::Geometry;
use mdcore::md::layout::SourceMap;
use mdcore::md::model::{BlocksRef, DocBlocks};
use mdcore::md::parse::{Block, BlockKind, Span, flags};
use mdcore::md::runs::{self, Run, RunKind};

use crate::fonts;
use crate::page::PageView;
use crate::theme::PadTheme;

const LIST_INDENT: f32 = 28.0;
const QUOTE_INDENT: f32 = 20.0;
const CODE_PAD: f32 = 10.0;
const CELL_PAD_X: f32 = 10.0;
const CELL_PAD_Y: f32 = 5.0;
const CACHE_LIMIT: usize = 4000;

/// A run's source mapping relative to its block start.
#[derive(Clone, Debug)]
enum Map {
    Linear(Range<usize>),
    Anchor(usize),
}

#[derive(Clone, Debug)]
struct PRun {
    cstart: usize,
    clen: usize,
    map: Map,
}

impl PRun {
    fn cend(&self) -> usize {
        self.cstart + self.clen
    }
}

/// One laid-out text box of a block (a paragraph, a code block, a cell).
struct Part {
    origin: Vec2,
    galley: Arc<Galley>,
    runs: Vec<PRun>,
}

/// One visual row of a block: the (part, galley row) pairs on it.
struct VRow {
    items: Vec<(usize, usize)>,
}

/// Everything needed to draw and navigate one block.
struct BlockGeom {
    parts: Vec<Part>,
    vrows: Vec<VRow>,
    height: f32,
    marker: Option<(Arc<Galley>, Vec2)>,
    task: Option<(Rect, bool)>,
    bars: Vec<f32>,
    bg: Option<(Rect, Color32)>,
    header_bg: Option<Rect>,
    lines: Vec<([Pos2; 2], Color32)>,
}

/// Where a caret sits: block, part, char index in the part's galley.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    block: usize,
    part: usize,
    c: usize,
}

/// The formatted view's layout state and caches.
pub struct FormattedView {
    ctx: Context,
    font_size: f32,
    width: f32,
    theme: PadTheme,
    version: u64,
    /// The editor's blocks (weak, so the parse model updates them in place).
    blocks_ref: BlocksRef,
    keys: Vec<u64>,
    gaps: Vec<f32>,
    heights: Vec<f32>,
    prefix: Vec<f32>,
    prefix_dirty: bool,
    cache: HashMap<u64, Arc<BlockGeom>>,
    /// Rows per page, set from the viewport height.
    pub page_rows: usize,
}

fn ccursor(c: usize) -> CCursor {
    CCursor {
        index: c.into(),
        prefer_next_row: true,
    }
}

/// Byte offset of the `n`-th char of `s` (or `s.len()`).
fn char_byte(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map(|(b, _)| b).unwrap_or(s.len())
}

/// Moves a byte offset that falls inside a grapheme cluster (emoji with a
/// skin-tone modifier, a letter with a combining accent) to the nearer edge
/// of the cluster, staying within `lo..=hi`. Trailing parts of a cluster
/// draw with zero width, so "inside" usually means "at the end" visually.
pub(crate) fn snap_to_grapheme(buffer: &TextBuffer, byte: usize, lo: usize, hi: usize) -> usize {
    let start = buffer.prev_grapheme(buffer.next_grapheme(byte));
    if start >= byte {
        return byte; // already on a boundary
    }
    let end = buffer.next_grapheme(start);
    let src = buffer.text();
    let before = src[start..byte].chars().count();
    let total = src[start..end].chars().count();
    let snapped = if before * 2 >= total { end } else { start };
    snapped.clamp(lo, hi)
}

impl FormattedView {
    /// The blocks of the last refresh (empty after the document changed,
    /// until the next refresh).
    fn blocks(&self) -> Arc<Vec<Block>> {
        self.blocks_ref.current()
    }

    /// Creates an empty view bound to an egui context (for text layout).
    pub fn new(ctx: &Context) -> Self {
        FormattedView {
            ctx: ctx.clone(),
            font_size: 16.0,
            width: 600.0,
            theme: crate::theme::LIGHT,
            version: u64::MAX,
            blocks_ref: BlocksRef::default(),
            keys: Vec::new(),
            gaps: Vec::new(),
            heights: Vec::new(),
            prefix: vec![0.0],
            prefix_dirty: false,
            cache: HashMap::new(),
            page_rows: 20,
        }
    }

    // ------------------------------------------------------------ text formats

    fn size_for(&self, kind: &BlockKind) -> f32 {
        let f = self.font_size;
        match kind {
            BlockKind::Heading(1) => f * 2.0,
            BlockKind::Heading(2) => f * 1.6,
            BlockKind::Heading(3) => f * 1.3,
            BlockKind::Heading(_) => f * 1.1,
            _ => f,
        }
    }

    fn format(&self, kind: &BlockKind, fl: u8, rk: RunKind) -> TextFormat {
        let t = &self.theme;
        let heading = matches!(kind, BlockKind::Heading(_));
        let size = self.size_for(kind);
        let bold = heading || fl & flags::BOLD != 0;
        let italic = fl & flags::ITALIC != 0;
        let family = match (bold, italic) {
            (true, true) => FontFamily::Name(fonts::BOLD_ITALIC.into()),
            (true, false) => FontFamily::Name(fonts::BOLD.into()),
            (false, true) => FontFamily::Name(fonts::ITALIC.into()),
            (false, false) => FontFamily::Proportional,
        };
        let mut f = TextFormat {
            font_id: FontId::new(size, family),
            color: if heading { t.heading } else { t.text },
            line_height: Some((size * 1.45).round()),
            ..Default::default()
        };
        if fl & flags::CODE != 0 {
            f.font_id = FontId::new(size * 0.9, FontFamily::Monospace);
            f.color = t.code;
            f.background = t.code_bg;
        }
        if fl & flags::LINK != 0 {
            f.color = t.link;
            f.underline = Stroke::new(1.0, t.link);
        }
        if fl & flags::STRIKE != 0 {
            f.strikethrough = Stroke::new(1.0, f.color);
        }
        if rk == RunKind::Synthetic && fl & flags::LINK != 0 {
            f.color = t.muted; // image placeholder
        }
        f
    }

    fn raw_format(&self, kind: &BlockKind) -> TextFormat {
        let t = &self.theme;
        let size = self.font_size * 0.9;
        TextFormat {
            font_id: FontId::new(size, FontFamily::Monospace),
            color: match kind {
                BlockKind::Metadata => t.meta,
                BlockKind::Html => t.html,
                _ => t.code,
            },
            line_height: Some((size * 1.4).round()),
            ..Default::default()
        }
    }

    // ------------------------------------------------------------ layout

    /// Lays runs out into a galley; returns the galley and the run map.
    fn lay_runs(
        &self,
        runs: &[Run],
        base: usize,
        wrap: f32,
        fmt: impl Fn(&Run) -> TextFormat,
    ) -> (Arc<Galley>, Vec<PRun>) {
        let mut job = LayoutJob::default();
        job.wrap.max_width = wrap;
        let mut pruns = Vec::with_capacity(runs.len());
        let mut c = 0;
        for r in runs {
            let n = r.text.chars().count();
            let map = match &r.map {
                SourceMap::Linear(x) => Map::Linear(x.start - base..x.end - base),
                SourceMap::Anchor(a) => Map::Anchor(a.saturating_sub(base)),
            };
            pruns.push(PRun {
                cstart: c,
                clen: n,
                map,
            });
            job.append(&r.text, 0.0, fmt(r));
            c += n;
        }
        if runs.is_empty() || job.text.is_empty() {
            let f = runs
                .first()
                .map(&fmt)
                .unwrap_or_else(|| self.format(&BlockKind::Paragraph, 0, RunKind::Text));
            job.append("", 0.0, f);
        }
        let galley = self.ctx.fonts_mut(|f| f.layout_job(job));
        (galley, pruns)
    }

    fn indent(&self, block: &Block) -> f32 {
        let mut x = block.quote_depth as f32 * QUOTE_INDENT;
        if let Some(l) = &block.list {
            x += (l.depth + 1) as f32 * LIST_INDENT;
        }
        x
    }

    fn build(&self, src: &str, block: &Block) -> BlockGeom {
        let base = block.range.start;
        let indent = self.indent(block);
        let avail = (self.width - indent).max(60.0);
        let mut g = BlockGeom {
            parts: Vec::new(),
            vrows: Vec::new(),
            height: 0.0,
            marker: None,
            task: None,
            bars: (0..block.quote_depth)
                .map(|q| q as f32 * QUOTE_INDENT + 4.0)
                .collect(),
            bg: None,
            header_bg: None,
            lines: Vec::new(),
        };
        match &block.kind {
            BlockKind::Paragraph | BlockKind::Heading(_) => {
                let runs = runs::flow_runs(src, &block.spans, base);
                let kind = block.kind.clone();
                let (galley, pruns) =
                    self.lay_runs(&runs, base, avail, |r| self.format(&kind, r.flags, r.kind));
                g.height = galley.size().y;
                g.parts.push(Part {
                    origin: vec2(indent, 0.0),
                    galley,
                    runs: pruns,
                });
            }
            BlockKind::CodeBlock | BlockKind::Html | BlockKind::Metadata => {
                let runs = runs::raw_runs(src, block);
                let fmt = self.raw_format(&block.kind);
                let (galley, pruns) = self.lay_runs(&runs, base, f32::INFINITY, |_| fmt.clone());
                let h = galley.size().y;
                g.bg = Some((
                    Rect::from_min_size(pos2(indent, 0.0), vec2(avail, h + 2.0 * CODE_PAD)),
                    self.theme.code_bg,
                ));
                g.height = h + 2.0 * CODE_PAD;
                g.parts.push(Part {
                    origin: vec2(indent + CODE_PAD, CODE_PAD),
                    galley,
                    runs: pruns,
                });
            }
            BlockKind::Rule => {
                g.height = self.font_size * 1.2;
                let y = g.height / 2.0;
                g.lines
                    .push(([pos2(indent, y), pos2(indent + avail, y)], self.theme.rule));
            }
            BlockKind::Table { head, rows, .. } => {
                self.build_table(src, block, head, rows, indent, &mut g)
            }
        }
        // one visual row per galley row (tables set their own)
        if !matches!(block.kind, BlockKind::Table { .. }) {
            for (pi, p) in g.parts.iter().enumerate() {
                for ri in 0..p.galley.rows.len() {
                    g.vrows.push(VRow {
                        items: vec![(pi, ri)],
                    });
                }
            }
        }
        // list marker / task checkbox in the gutter of the item's first block
        if let Some(l) = &block.list
            && l.first
        {
            let row_h = g
                .parts
                .first()
                .and_then(|p| p.galley.rows.first().map(|r| r.rect().height()))
                .unwrap_or(self.font_size * 1.4);
            let gutter_right = indent - 8.0;
            if let Some(checked) = l.task {
                let s = (self.font_size * 0.85).round();
                let r = Rect::from_min_size(pos2(gutter_right - s, (row_h - s) / 2.0), vec2(s, s));
                g.task = Some((r, checked));
            } else {
                let text = l.display_marker().trim_end().to_string();
                let galley = self.ctx.fonts_mut(|f| {
                    f.layout_no_wrap(
                        text,
                        FontId::proportional(self.font_size),
                        self.theme.marker,
                    )
                });
                let pos = vec2(
                    gutter_right - galley.size().x,
                    (row_h - galley.size().y) / 2.0,
                );
                g.marker = Some((galley, pos));
            }
        }
        g
    }

    fn build_table(
        &self,
        src: &str,
        block: &Block,
        head: &[Vec<Span>],
        rows: &[Vec<Vec<Span>>],
        indent: f32,
        g: &mut BlockGeom,
    ) {
        let base = block.range.start;
        let all_rows: Vec<(&[Vec<Span>], bool)> = std::iter::once((head, true))
            .chain(rows.iter().map(|r| (r.as_slice(), false)))
            .filter(|(r, h)| !r.is_empty() || !*h)
            .collect();
        let ncols = all_rows.iter().map(|(r, _)| r.len()).max().unwrap_or(0);
        if ncols == 0 {
            return;
        }
        // lay out every cell (no wrap), measure columns and rows
        let mut cells: Vec<Vec<(Arc<Galley>, Vec<PRun>)>> = Vec::new();
        let mut col_w = vec![0.0f32; ncols];
        let mut row_h = Vec::new();
        for (row, is_head) in &all_rows {
            let mut out = Vec::new();
            let mut h = 0.0f32;
            #[allow(clippy::needless_range_loop)] // ci indexes both the row cells and col_w
            for ci in 0..ncols {
                let spans = row.get(ci).map(|c| c.as_slice()).unwrap_or(&[]);
                let runs = if spans.is_empty() {
                    Vec::new()
                } else {
                    runs::flow_runs(src, spans, base)
                };
                let kind = if *is_head {
                    BlockKind::Heading(9) // bold, body size
                } else {
                    BlockKind::Paragraph
                };
                let (galley, pruns) = self.lay_runs(&runs, base, f32::INFINITY, |r| {
                    let mut f = self.format(&kind, r.flags, r.kind);
                    if *is_head {
                        f.font_id.size = self.font_size;
                        f.color = self.theme.heading;
                    }
                    f
                });
                col_w[ci] = col_w[ci].max(galley.size().x);
                h = h.max(galley.size().y);
                out.push((galley, pruns));
            }
            row_h.push(h + 2.0 * CELL_PAD_Y);
            cells.push(out);
        }
        for w in &mut col_w {
            *w = (*w + 2.0 * CELL_PAD_X).max(40.0);
        }
        let total_w: f32 = col_w.iter().sum();
        let mut y = 0.0;
        for (ri, row) in cells.into_iter().enumerate() {
            let mut x = indent;
            let mut items = Vec::new();
            for (ci, (galley, pruns)) in row.into_iter().enumerate() {
                items.push((g.parts.len(), 0));
                g.parts.push(Part {
                    origin: vec2(x + CELL_PAD_X, y + CELL_PAD_Y),
                    galley,
                    runs: pruns,
                });
                x += col_w[ci];
            }
            g.vrows.push(VRow { items });
            if ri == 0 && all_rows[0].1 {
                g.header_bg = Some(Rect::from_min_size(
                    pos2(indent, y),
                    vec2(total_w, row_h[ri]),
                ));
            }
            y += row_h[ri];
        }
        // grid
        let c = self.theme.rule;
        let mut yy = 0.0;
        g.lines
            .push(([pos2(indent, 0.0), pos2(indent + total_w, 0.0)], c));
        for h in &row_h {
            yy += h;
            g.lines
                .push(([pos2(indent, yy), pos2(indent + total_w, yy)], c));
        }
        let mut xx = indent;
        g.lines.push(([pos2(xx, 0.0), pos2(xx, y)], c));
        for w in &col_w {
            xx += w;
            g.lines.push(([pos2(xx, 0.0), pos2(xx, y)], c));
        }
        g.height = y;
    }

    // ------------------------------------------------------------ block index

    fn key(&self, src: &str, block: &Block) -> u64 {
        let mut h = DefaultHasher::new();
        src[block.range.clone()].hash(&mut h);
        std::mem::discriminant(&block.kind).hash(&mut h);
        if let BlockKind::Heading(l) = block.kind {
            l.hash(&mut h);
        }
        block.quote_depth.hash(&mut h);
        if let Some(l) = &block.list {
            (l.depth, &l.marker, l.first, l.task).hash(&mut h);
        }
        // the spans decide styling (references can resolve differently)
        for s in &block.spans {
            (s.range.start - block.range.start, s.range.len(), s.flags).hash(&mut h);
        }
        self.width.to_bits().hash(&mut h);
        self.font_size.to_bits().hash(&mut h);
        self.theme.name.hash(&mut h);
        h.finish()
    }

    fn gap_before(&self, src: &str, i: usize) -> f32 {
        if i == 0 {
            return 0.0;
        }
        let prev = &self.blocks()[i - 1];
        let b = &self.blocks()[i];
        let prev_end = prev
            .spans
            .last()
            .map(|s| s.range.end)
            .unwrap_or(prev.range.end)
            .min(b.range.start);
        let gap = &src[prev_end..b.range.start];
        let needed = if prev_end > 0 && src.as_bytes()[prev_end - 1] == b'\n' {
            1
        } else {
            2
        };
        let blank = gap.matches('\n').count() >= needed;
        let f = self.font_size;
        let mut g = if blank { f * 0.75 } else { f * 0.2 };
        if blank && matches!(b.kind, BlockKind::Heading(1) | BlockKind::Heading(2)) {
            g += f * 0.6;
        }
        g
    }

    fn estimate(&self, src: &str, block: &Block) -> f32 {
        let size = self.size_for(&block.kind);
        let line = size * 1.45;
        let chars = src[block.range.clone()].chars().count() as f32;
        match &block.kind {
            BlockKind::CodeBlock | BlockKind::Html | BlockKind::Metadata => {
                src[block.range.clone()].lines().count() as f32 * size * 1.26 + 2.0 * CODE_PAD
            }
            BlockKind::Rule => self.font_size * 1.2,
            BlockKind::Table { rows, .. } => (rows.len() + 1) as f32 * (line + 2.0 * CELL_PAD_Y),
            _ => {
                let per_row = (self.width / (size * 0.5)).max(1.0);
                line * (chars / per_row).ceil().max(1.0)
            }
        }
    }

    fn geom(&mut self, buffer: &TextBuffer, bi: usize) -> Arc<BlockGeom> {
        let key = self.keys[bi];
        if let Some(g) = self.cache.get(&key) {
            return Arc::clone(g);
        }
        let g = Arc::new(self.build(buffer.text(), &self.blocks()[bi]));
        if self.cache.len() >= CACHE_LIMIT {
            self.cache.clear();
        }
        self.cache.insert(key, Arc::clone(&g));
        if (self.heights[bi] - g.height).abs() > 0.01 {
            self.heights[bi] = g.height;
            self.prefix_dirty = true;
        }
        g
    }

    fn ensure_prefix(&mut self) {
        if !self.prefix_dirty && self.prefix.len() == self.heights.len() + 1 {
            return;
        }
        self.prefix.clear();
        let mut y = 0.0;
        self.prefix.push(0.0);
        for (h, gap) in self.heights.iter().zip(&self.gaps) {
            y += gap + h;
            self.prefix.push(y);
        }
        self.prefix_dirty = false;
    }

    /// Top y of the drawn block (after its gap).
    fn block_top(&mut self, bi: usize) -> f32 {
        self.ensure_prefix();
        self.prefix[bi] + self.gaps[bi]
    }

    // ------------------------------------------------------------ caret mapping

    /// Blocks that may contain `off` (the last starting at or before it,
    /// and the one before that when ranges touch).
    fn candidates(&self, off: usize) -> impl Iterator<Item = usize> + '_ {
        let i = self.blocks().partition_point(|b| b.range.start <= off);
        let lo = i.saturating_sub(2);
        (lo..i)
            .rev()
            .filter(move |&bi| self.blocks()[bi].range.end >= off)
    }

    /// Exact Linear position of `off`, if the caret can sit there.
    fn exact(&mut self, buffer: &TextBuffer, off: usize) -> Option<Spot> {
        let cands: Vec<usize> = self.candidates(off).collect();
        for bi in cands {
            let g = self.geom(buffer, bi);
            let base = self.blocks()[bi].range.start;
            for (pi, p) in g.parts.iter().enumerate() {
                for r in &p.runs {
                    if let Map::Linear(x) = &r.map {
                        let (s, e) = (base + x.start, base + x.end);
                        if s <= off && off <= e {
                            let c = r.cstart + buffer.text()[s..off].chars().count();
                            return Some(Spot {
                                block: bi,
                                part: pi,
                                c,
                            });
                        }
                    }
                }
            }
        }
        None
    }

    fn is_caret(&mut self, buffer: &TextBuffer, off: usize) -> bool {
        self.exact(buffer, off).is_some()
    }

    /// Visual position of `off`; concealed offsets snap to the next visible
    /// position (or the document's last one).
    fn spot_of(&mut self, buffer: &TextBuffer, off: usize) -> Spot {
        if let Some(s) = self.exact(buffer, off) {
            return s;
        }
        let first = self.blocks().partition_point(|b| b.range.end < off);
        let mut last = None;
        for bi in first..self.blocks().len() {
            let g = self.geom(buffer, bi);
            let base = self.blocks()[bi].range.start;
            for (pi, p) in g.parts.iter().enumerate() {
                for r in &p.runs {
                    if let Map::Linear(x) = &r.map {
                        if base + x.start > off {
                            return Spot {
                                block: bi,
                                part: pi,
                                c: r.cstart,
                            };
                        }
                        last = Some(Spot {
                            block: bi,
                            part: pi,
                            c: r.cend(),
                        });
                    }
                }
            }
        }
        if let Some(s) = last {
            return s;
        }
        // nothing after: the document's last caret position
        for bi in (0..self.blocks().len()).rev() {
            let g = self.geom(buffer, bi);
            for (pi, p) in g.parts.iter().enumerate().rev() {
                if let Some(r) = p
                    .runs
                    .iter()
                    .rev()
                    .find(|r| matches!(r.map, Map::Linear(_)))
                {
                    return Spot {
                        block: bi,
                        part: pi,
                        c: r.cend(),
                    };
                }
            }
        }
        Spot {
            block: 0,
            part: 0,
            c: 0,
        }
    }

    /// Source offset of a char position — the canonical one. Boundary rule:
    /// where concealed bytes make two offsets share a position, the left
    /// edge of a styled run resolves before its delimiters and the right
    /// edge inside them (typed text inherits the style on its left).
    fn offset_of_spot(&mut self, buffer: &TextBuffer, s: Spot) -> usize {
        if self.blocks().is_empty() {
            return 0;
        }
        let g = self.geom(buffer, s.block);
        let base = self.blocks()[s.block].range.start;
        let Some(p) = g.parts.get(s.part) else {
            return base;
        };
        let src = buffer.text();
        let mut prev: Option<(usize, usize)> = None; // (abs end, cend)
        for r in &p.runs {
            let Map::Linear(x) = &r.map else {
                continue;
            };
            let (rs, re) = (base + x.start, base + x.end);
            if s.c <= r.cstart {
                if let Some((pe, pc)) = prev
                    && pe < rs
                    && pc == s.c
                {
                    return pe;
                }
                return rs;
            }
            if s.c < r.cend() {
                let byte = rs + char_byte(&src[rs..re], s.c - r.cstart);
                return snap_to_grapheme(buffer, byte, rs, re);
            }
            prev = Some((re, r.cend()));
        }
        match prev {
            Some((pe, _)) => pe,
            None => base,
        }
    }

    fn row_of(&mut self, buffer: &TextBuffer, s: Spot) -> usize {
        let g = self.geom(buffer, s.block);
        g.parts
            .get(s.part)
            .map(|p| p.galley.layout_from_cursor(ccursor(s.c)).row)
            .unwrap_or(0)
    }

    /// Index of the visual row of the block that holds this spot.
    fn vrow_of(&mut self, buffer: &TextBuffer, s: Spot) -> usize {
        let row = self.row_of(buffer, s);
        let g = self.geom(buffer, s.block);
        g.vrows
            .iter()
            .position(|v| v.items.contains(&(s.part, row)))
            .unwrap_or(0)
    }

    /// Spot nearest to x (block-relative) on a visual row.
    fn spot_on_vrow(&mut self, buffer: &TextBuffer, bi: usize, vr: usize, x: f32) -> Spot {
        let g = self.geom(buffer, bi);
        let v = &g.vrows[vr];
        // the item whose box contains x, else the nearest one
        let mut best = v.items[0];
        let mut best_d = f32::INFINITY;
        for &(pi, ri) in &v.items {
            let p = &g.parts[pi];
            let left = p.origin.x;
            let right = left + p.galley.rows[ri].rect().max.x.max(1.0);
            let d = if x < left {
                left - x
            } else if x > right {
                x - right
            } else {
                0.0
            };
            if d < best_d {
                best_d = d;
                best = (pi, ri);
            }
        }
        let (pi, ri) = best;
        let p = &g.parts[pi];
        let row_rect = p.galley.rows[ri].rect();
        let cc = p
            .galley
            .cursor_from_pos(vec2(x - p.origin.x, row_rect.center().y));
        Spot {
            block: bi,
            part: pi,
            c: cc.index.into(),
        }
    }

    // ------------------------------------------------------------ painting helpers

    fn sel_char_ranges(
        buffer: &TextBuffer,
        base: usize,
        runs: &[PRun],
        sel: &Range<usize>,
    ) -> Vec<Range<usize>> {
        let src = buffer.text();
        let mut out: Vec<Range<usize>> = Vec::new();
        for r in runs {
            let cr = match &r.map {
                Map::Linear(x) => {
                    let (s, e) = (base + x.start, base + x.end);
                    let a = sel.start.max(s);
                    let b = sel.end.min(e);
                    if a >= b {
                        continue;
                    }
                    let ca = r.cstart + src[s..a].chars().count();
                    let cb = r.cstart + src[s..b].chars().count();
                    ca..cb
                }
                Map::Anchor(a) => {
                    if !sel.contains(&(base + a)) {
                        continue;
                    }
                    r.cstart..r.cend()
                }
            };
            match out.last_mut() {
                Some(last) if last.end == cr.start => last.end = cr.end,
                _ => out.push(cr),
            }
        }
        out
    }

    fn sel_rects(galley: &Galley, ranges: &[Range<usize>]) -> Vec<Rect> {
        let mut rects = Vec::new();
        let mut row_start = 0usize;
        for placed in &galley.rows {
            let n = placed.char_count_including_newline().0;
            let row_end = row_start + n;
            for r in ranges {
                let a = r.start.max(row_start);
                let b = r.end.min(row_end);
                if a >= b {
                    continue;
                }
                let x0 = placed.pos.x + placed.row.x_offset((a - row_start).into());
                let x1 = placed.pos.x
                    + placed.row.x_offset(
                        (b - row_start)
                            .min(placed.row.char_count_excluding_newline().0)
                            .into(),
                    );
                let rr = placed.rect();
                rects.push(Rect::from_min_max(
                    pos2(x0, rr.min.y),
                    pos2(x1.max(x0 + 3.0), rr.max.y),
                ));
            }
            row_start = row_end;
        }
        rects
    }
}

impl PageView for FormattedView {
    fn configure(&mut self, text_width: f32, theme: &PadTheme, _yaml: bool, font_size: f32) {
        let text_width = text_width.max(120.0).round();
        if text_width != self.width || *theme != self.theme || font_size != self.font_size {
            self.width = text_width;
            self.theme = *theme;
            self.font_size = font_size;
            self.version = u64::MAX;
        }
    }

    fn reset_layout(&mut self) {
        self.cache.clear();
        self.version = u64::MAX;
    }

    #[cfg(test)]
    fn cached_galleys(&self) -> Vec<Arc<Galley>> {
        self.cache
            .values()
            .flat_map(|g| g.parts.iter().map(|p| Arc::clone(&p.galley)))
            .collect()
    }

    fn refresh(&mut self, buffer: &TextBuffer, doc: &DocBlocks) {
        if self.version == buffer.version() {
            self.blocks_ref.set(&doc.blocks);
            return;
        }
        let src = buffer.text();
        // incremental: only the spliced blocks get new keys, gaps and
        // heights; everything after them keeps its measured height
        if let Some(sp) = &doc.splice
            && sp.from == self.version
            && sp.old.end <= self.keys.len()
        {
            self.version = buffer.version();
            self.blocks_ref.set(&doc.blocks);
            let keys: Vec<u64> = sp
                .new
                .clone()
                .map(|i| self.key(src, &self.blocks()[i]))
                .collect();
            let heights: Vec<f32> = sp
                .new
                .clone()
                .zip(&keys)
                .map(|(i, k)| match self.cache.get(k) {
                    Some(g) => g.height,
                    None => self.estimate(src, &self.blocks()[i]),
                })
                .collect();
            let gaps: Vec<f32> = sp.new.clone().map(|i| self.gap_before(src, i)).collect();
            self.keys.splice(sp.old.clone(), keys);
            self.heights.splice(sp.old.clone(), heights);
            self.gaps.splice(sp.old.clone(), gaps);
            if sp.new.end < self.blocks().len() {
                self.gaps[sp.new.end] = self.gap_before(src, sp.new.end);
            }
            self.prefix_dirty = true;
            return;
        }
        self.version = buffer.version();
        self.blocks_ref.set(&doc.blocks);
        let n = self.blocks().len();
        self.keys = (0..n).map(|i| self.key(src, &self.blocks()[i])).collect();
        self.gaps = (0..n).map(|i| self.gap_before(src, i)).collect();
        self.heights = (0..n)
            .map(|i| match self.cache.get(&self.keys[i]) {
                Some(g) => g.height,
                None => self.estimate(src, &self.blocks()[i]),
            })
            .collect();
        self.prefix_dirty = true;
    }

    fn row_height(&self) -> f32 {
        (self.font_size * 1.45).round()
    }

    fn set_page_rows(&mut self, rows: usize) {
        self.page_rows = rows;
    }

    fn total_height(&mut self) -> f32 {
        self.ensure_prefix();
        *self.prefix.last().unwrap_or(&0.0)
    }

    fn item_count(&self) -> usize {
        self.blocks().len()
    }

    fn item_top(&mut self, i: usize) -> f32 {
        self.ensure_prefix();
        self.prefix[i.min(self.prefix.len() - 1)]
    }

    fn item_at_y(&mut self, y: f32) -> usize {
        self.ensure_prefix();
        let n = self.blocks().len();
        let i = self.prefix.partition_point(|top| *top <= y);
        i.saturating_sub(1).min(n.saturating_sub(1))
    }

    fn paint_item(
        &mut self,
        buffer: &TextBuffer,
        i: usize,
        painter: &Painter,
        origin: Pos2,
        sel: Option<&Range<usize>>,
    ) {
        let g = self.geom(buffer, i);
        let top = self.block_top(i);
        let o = origin + vec2(0.0, top);
        let t = self.theme;
        if let Some((r, c)) = g.bg {
            painter.rect_filled(r.translate(o.to_vec2()), CornerRadius::same(6), c);
        }
        if let Some(r) = g.header_bg {
            painter.rect_filled(r.translate(o.to_vec2()), CornerRadius::ZERO, t.code_bg);
        }
        for x in &g.bars {
            painter.rect_filled(
                Rect::from_min_max(o + vec2(*x, 0.0), o + vec2(x + 3.0, g.height)),
                CornerRadius::same(1),
                t.rule,
            );
        }
        for (seg, c) in &g.lines {
            painter.line_segment(
                [o + seg[0].to_vec2(), o + seg[1].to_vec2()],
                Stroke::new(1.0, *c),
            );
        }
        if let Some((galley, pos)) = &g.marker {
            painter.galley(o + *pos, Arc::clone(galley), t.marker);
        }
        if let Some((r, checked)) = g.task {
            let r = r.translate(o.to_vec2());
            painter.rect_stroke(
                r,
                CornerRadius::same(3),
                Stroke::new(1.5, t.marker),
                eframe::egui::StrokeKind::Inside,
            );
            if checked {
                let a = r.left_center() + vec2(r.width() * 0.2, 0.0);
                let b = r.center_bottom() - vec2(0.0, r.height() * 0.25);
                let c = r.right_top() + vec2(-r.width() * 0.2, r.height() * 0.25);
                painter.line_segment([a, b], Stroke::new(2.0, t.marker));
                painter.line_segment([b, c], Stroke::new(2.0, t.marker));
            }
        }
        let base = self.blocks()[i].range.start;
        for p in &g.parts {
            let po = o + p.origin;
            if let Some(s) = sel {
                let ranges = Self::sel_char_ranges(buffer, base, &p.runs, s);
                for r in Self::sel_rects(&p.galley, &ranges) {
                    painter.rect_filled(r.translate(po.to_vec2()), CornerRadius::ZERO, t.selection);
                }
            }
            painter.galley(po, Arc::clone(&p.galley), t.text);
        }
    }

    fn caret_rect(&mut self, buffer: &TextBuffer, offset: usize) -> Rect {
        if self.blocks().is_empty() {
            return Rect::from_min_size(Pos2::ZERO, vec2(1.0, self.row_height()));
        }
        let s = self.spot_of(buffer, offset);
        let g = self.geom(buffer, s.block);
        let top = self.block_top(s.block);
        match g.parts.get(s.part) {
            Some(p) => p
                .galley
                .pos_from_cursor(ccursor(s.c))
                .translate(p.origin + vec2(0.0, top)),
            None => Rect::from_min_size(pos2(0.0, top), vec2(1.0, self.row_height())),
        }
    }

    fn offset_at_point(&mut self, buffer: &TextBuffer, p: Vec2) -> usize {
        if self.blocks().is_empty() {
            return 0;
        }
        let mut bi = self.item_at_y(p.y.max(0.0));
        // rules have no text: use the nearest block that has rows
        while bi > 0 && self.geom(buffer, bi).vrows.is_empty() {
            bi -= 1;
        }
        let g = self.geom(buffer, bi);
        if g.vrows.is_empty() {
            return self.blocks()[bi].range.start;
        }
        let top = self.block_top(bi);
        let y = p.y - top;
        // visual row by y
        let mut vr = g.vrows.len() - 1;
        for (i, v) in g.vrows.iter().enumerate() {
            let (pi, ri) = v.items[0];
            let part = &g.parts[pi];
            if y < part.origin.y + part.galley.rows[ri].rect().max.y {
                vr = i;
                break;
            }
        }
        let s = self.spot_on_vrow(buffer, bi, vr, p.x);
        self.offset_of_spot(buffer, s)
    }
}

impl Geometry for FormattedView {
    fn sync(&mut self, buffer: &TextBuffer, doc: &DocBlocks) {
        self.refresh(buffer, doc);
    }

    fn snap(&mut self, buffer: &TextBuffer, offset: usize) -> usize {
        let s = self.spot_of(buffer, offset.min(buffer.len()));
        self.offset_of_spot(buffer, s)
    }

    fn next_caret(&mut self, buffer: &TextBuffer, offset: usize) -> usize {
        let mut off = offset;
        while off < buffer.len() {
            off = buffer.next_grapheme(off);
            if self.is_caret(buffer, off) {
                let canon = self.snap(buffer, off);
                if canon > offset {
                    return canon;
                }
            }
        }
        offset
    }

    fn prev_caret(&mut self, buffer: &TextBuffer, offset: usize) -> usize {
        let mut off = offset;
        while off > 0 {
            off = buffer.prev_grapheme(off);
            if self.is_caret(buffer, off) {
                let canon = self.snap(buffer, off);
                if canon < offset {
                    return canon;
                }
            }
        }
        offset
    }

    fn grapheme_before(&mut self, buffer: &TextBuffer, caret: usize) -> Option<Range<usize>> {
        let s = self.spot_of(buffer, caret);
        let g = self.geom(buffer, s.block);
        let p = g.parts.get(s.part)?;
        if s.c == 0 || p.galley.layout_from_cursor(ccursor(s.c)).column.0 == 0 {
            return None; // start of a visual row
        }
        let base = self.blocks()[s.block].range.start;
        let r = p.runs.iter().find(|r| r.cstart < s.c && s.c <= r.cend())?;
        let Map::Linear(x) = &r.map else {
            return None;
        };
        let (rs, re) = (base + x.start, base + x.end);
        let end = rs + char_byte(&buffer.text()[rs..re], s.c - r.cstart);
        let start = buffer.prev_grapheme(end).max(rs);
        (start < end).then_some(start..end)
    }

    fn grapheme_after(&mut self, buffer: &TextBuffer, caret: usize) -> Option<Range<usize>> {
        let s = self.spot_of(buffer, caret);
        let g = self.geom(buffer, s.block);
        let p = g.parts.get(s.part)?;
        let lc = p.galley.layout_from_cursor(ccursor(s.c));
        let row = &p.galley.rows[lc.row];
        if lc.column.0 >= row.row.char_count_excluding_newline().0
            && lc.row + 1 < p.galley.rows.len()
        {
            return None; // end of a soft-wrapped visual row
        }
        let base = self.blocks()[s.block].range.start;
        let r = p.runs.iter().find(|r| r.cstart <= s.c && s.c < r.cend())?;
        let Map::Linear(x) = &r.map else {
            return None;
        };
        let (rs, re) = (base + x.start, base + x.end);
        let start = rs + char_byte(&buffer.text()[rs..re], s.c - r.cstart);
        let end = buffer.next_grapheme(start).min(re);
        (start < end).then_some(start..end)
    }

    fn row_start(&mut self, buffer: &TextBuffer, caret: usize) -> usize {
        let s = self.spot_of(buffer, caret);
        let vr = self.vrow_of(buffer, s);
        let g = self.geom(buffer, s.block);
        let Some(v) = g.vrows.get(vr) else {
            return caret;
        };
        let (pi, ri) = v.items[0];
        let p = &g.parts[pi];
        let first = p.galley.rows[..ri]
            .iter()
            .map(|r| r.char_count_including_newline().0)
            .sum::<usize>();
        self.offset_of_spot(
            buffer,
            Spot {
                block: s.block,
                part: pi,
                c: first,
            },
        )
    }

    fn row_end(&mut self, buffer: &TextBuffer, caret: usize) -> usize {
        let s = self.spot_of(buffer, caret);
        let vr = self.vrow_of(buffer, s);
        let g = self.geom(buffer, s.block);
        let Some(v) = g.vrows.get(vr) else {
            return caret;
        };
        let &(pi, ri) = v.items.last().unwrap();
        let p = &g.parts[pi];
        let start = p.galley.rows[..ri]
            .iter()
            .map(|r| r.char_count_including_newline().0)
            .sum::<usize>();
        let mut end = start + p.galley.rows[ri].row.char_count_excluding_newline().0;
        // stop before the wrap space on a soft-wrapped row
        if ri + 1 < p.galley.rows.len() && end > start {
            let text = p.galley.text();
            if text.chars().nth(end - 1).is_some_and(char::is_whitespace) {
                end -= 1;
            }
        }
        self.offset_of_spot(
            buffer,
            Spot {
                block: s.block,
                part: pi,
                c: end,
            },
        )
    }

    fn caret_x(&mut self, buffer: &TextBuffer, caret: usize) -> f32 {
        self.caret_rect(buffer, caret).min.x
    }

    fn vertical(&mut self, buffer: &TextBuffer, caret: usize, goal_x: f32, rows: isize) -> usize {
        if self.blocks().is_empty() {
            return caret;
        }
        let s = self.spot_of(buffer, caret);
        let (mut bi, mut vr) = (s.block, self.vrow_of(buffer, s));
        let mut moved = false;
        for _ in 0..rows.unsigned_abs() {
            let mut nb = bi;
            let mut nvr = vr as isize + rows.signum();
            loop {
                let n = self.geom(buffer, nb).vrows.len() as isize;
                if nvr >= 0 && nvr < n {
                    break;
                }
                // leave the block: skip blocks without rows (rules)
                if rows < 0 {
                    if nb == 0 {
                        nb = usize::MAX;
                        break;
                    }
                    nb -= 1;
                    nvr = self.geom(buffer, nb).vrows.len() as isize - 1;
                } else {
                    nb += 1;
                    if nb >= self.blocks().len() {
                        nb = usize::MAX;
                        break;
                    }
                    nvr = 0;
                }
            }
            if nb == usize::MAX {
                break;
            }
            bi = nb;
            vr = nvr as usize;
            moved = true;
        }
        if !moved {
            return caret;
        }
        let s = self.spot_on_vrow(buffer, bi, vr, goal_x);
        self.offset_of_spot(buffer, s)
    }

    fn page_rows(&self) -> usize {
        self.page_rows.max(1)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use eframe::egui::RawInput;
    use mdcore::editor::Editor;

    fn ctx() -> Context {
        let ctx = Context::default();
        crate::fonts::install(&ctx, crate::fonts::FontChoice::BuiltIn);
        let mut out = ctx.run_ui(RawInput::default(), |_| {});
        out.textures_delta.clear(); // no renderer in tests
        ctx
    }

    fn view(ctx: &Context, width: f32) -> FormattedView {
        let mut v = FormattedView::new(ctx);
        v.configure(width, &crate::theme::LIGHT, false, 16.0);
        v
    }

    /// Heap bytes per structure for a 1 MB document. Run alone:
    /// `cargo test -p mdpad --release mem_breakdown -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn mem_breakdown() {
        use crate::heap::live;
        let mb = |b: isize| b as f64 / 1_048_576.0;
        let t0 = live();
        let ctx = ctx();
        let t1 = live();
        let doc_text = big_doc();
        let mut ed = Editor::from_text(&doc_text);
        drop(doc_text);
        let t2 = live();
        let doc = ed.doc();
        let t3 = live();
        let mut v = view(&ctx, 760.0);
        v.refresh(&ed.buffer, &doc);
        let r = v.caret_rect(&ed.buffer, ed.buffer.len() / 2);
        let (a, b) = (v.item_at_y(r.min.y - 600.0), v.item_at_y(r.max.y + 600.0));
        for bi in a..=b {
            v.geom(&ed.buffer, bi);
        }
        let t4 = live();
        let mut m = crate::markup::MarkupView::new(&ctx);
        m.configure(760.0, &crate::theme::LIGHT, false, 15.0);
        m.refresh_doc(&ed.buffer, &doc);
        let li = ed.buffer.line_count() / 2;
        for l in li..li + 60 {
            m.galley(&ed.buffer, l);
        }
        let t5 = live();
        eprintln!("egui context + fonts      {:7.2} MB", mb(t1 - t0));
        eprintln!("text buffer (1 MB)        {:7.2} MB", mb(t2 - t1));
        eprintln!(
            "parsed blocks ({} blocks) {:7.2} MB",
            doc.blocks.len(),
            mb(t3 - t2)
        );
        eprintln!("formatted view            {:7.2} MB", mb(t4 - t3));
        eprintln!("markup view               {:7.2} MB", mb(t5 - t4));
        eprintln!("total                     {:7.2} MB", mb(t5 - t0));
        eprintln!(
            "size_of: Block {} B, BlockKind {} B, Span {} B, ListCtx {} B",
            std::mem::size_of::<mdcore::md::parse::Block>(),
            std::mem::size_of::<BlockKind>(),
            std::mem::size_of::<Span>(),
            std::mem::size_of::<mdcore::md::parse::ListCtx>(),
        );
    }

    #[test]
    fn galley_geometry_passes_the_editing_suite() {
        let ctx = ctx();
        for width in [180.0, 420.0, 760.0] {
            mdcore::testkit::editing_suite(&mut || {
                let mut v = view(&ctx, width);
                v.page_rows = 10;
                Box::new(v)
            });
        }
    }

    #[test]
    fn canonical_offsets_are_stable_and_ordered() {
        let ctx = ctx();
        let src = "# Title\n\nSome **bold** and *it* `code` [link](u) end, then a longer sentence that wraps.\n\n- one\n- [x] two\n\n> quote é 日本 👍🏽\n\n```\nlet x = 1;\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut ed = Editor::from_text(src);
        let blocks = ed.doc();
        let buf = &ed.buffer;
        for width in [180.0, 420.0, 760.0] {
            let mut v = view(&ctx, width);
            v.refresh(buf, &blocks);
            let mut prev_y = f32::NEG_INFINITY;
            let mut prev_canon = 0;
            let mut off = 0;
            loop {
                if v.is_caret(buf, off) {
                    let canon = v.snap(buf, off);
                    assert_eq!(v.snap(buf, canon), canon, "unstable at {off} (w {width})");
                    assert!(canon >= prev_canon, "order broke at {off} (w {width})");
                    prev_canon = canon;
                    let r = v.caret_rect(buf, canon);
                    assert!(
                        r.min.y >= prev_y - 0.5,
                        "caret went up at {off} (w {width})"
                    );
                    prev_y = r.min.y;
                    // clicking the caret position finds the same offset
                    let back = v.offset_at_point(buf, r.center().to_vec2());
                    assert_eq!(
                        v.snap(buf, back),
                        canon,
                        "click mismatch at {off} (w {width})"
                    );
                }
                if off >= buf.len() {
                    break;
                }
                off = buf.next_grapheme(off);
            }
        }
    }

    /// A ~1 MB document mixing every block kind.
    pub(crate) fn big_doc() -> String {
        let chunk = "## Section heading\n\nSome **bold** text, *italic* words, `code` and a [link](http://example.com) in a paragraph that is long enough to wrap a few times on a normal page width.\n\n- item one\n- [x] done item\n- item three with more words\n\n> a quoted line\n> and another\n\n```\nfn main() {\n    println!(\"hi\");\n}\n```\n\n| a | b | c |\n|---|---|---|\n| 1 | 2 | 3 |\n\n";
        chunk.repeat(1_000_000 / chunk.len() + 1)
    }

    /// Keystroke latency on a 1 MB document: edit + parse + re-layout of
    /// the visible blocks. Run with
    /// `cargo test -p mdpad --profile release-gui -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn perf_keystroke_on_1mb() {
        use mdcore::editor::EditCmd;
        use std::time::Instant;
        let ctx = ctx();
        let mut ed = Editor::from_text(&big_doc());
        ed.view = mdcore::editor::ViewMode::Formatted;
        let mut v = view(&ctx, 760.0);
        let blocks = ed.doc();
        v.refresh(&ed.buffer, &blocks);
        drop(blocks); // a held list is copied on each edit
        ed.cursor = ed.buffer.len() / 2;
        ed.cursor = v.snap(&ed.buffer, ed.cursor);
        let mut times = Vec::new();
        for i in 0..40 {
            let t = Instant::now();
            ed.exec(
                EditCmd::Insert(if i % 5 == 4 { " " } else { "x" }.into()),
                &mut v,
            );
            let blocks = ed.doc();
            v.refresh(&ed.buffer, &blocks);
            let r = v.caret_rect(&ed.buffer, ed.cursor);
            let first = v.item_at_y((r.min.y - 400.0).max(0.0));
            let last = v.item_at_y(r.max.y + 400.0);
            for bi in first..=last {
                v.geom(&ed.buffer, bi);
            }
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        // breakdown of one keystroke
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        let t = Instant::now();
        let at = ed.cursor;
        ed.buffer.replace(at..at, "y");
        let t_replace = ms(t);
        let t = Instant::now();
        let _ = mdcore::md::parse::parse(ed.buffer.text());
        let t_parse = ms(t);
        let t = Instant::now();
        let blocks = ed.doc();
        let t_blocks = ms(t); // incremental model update
        let t = Instant::now();
        v.refresh(&ed.buffer, &blocks);
        let t_refresh = ms(t);
        eprintln!(
            "breakdown: replace {t_replace:.2} ms, full parse (reference) {t_parse:.2} ms, incremental model {t_blocks:.2} ms, view refresh {t_refresh:.2} ms"
        );
        // a view that missed the edits (the hidden view at Ctrl+W)
        let t = Instant::now();
        let mut v2 = view(&ctx, 760.0);
        v2.refresh(&ed.buffer, &blocks);
        let r = v2.caret_rect(&ed.buffer, ed.cursor);
        let first = v2.item_at_y((r.min.y - 400.0).max(0.0));
        let last = v2.item_at_y(r.max.y + 400.0);
        for bi in first..=last {
            v2.geom(&ed.buffer, bi);
        }
        eprintln!("full refresh of a stale view (Ctrl+W): {:.2} ms", ms(t));
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        eprintln!(
            "1 MB keystroke: p50 {:.2} ms, p90 {:.2} ms, max {:.2} ms ({} bytes)",
            times[times.len() / 2],
            times[times.len() * 9 / 10],
            times[times.len() - 1],
            ed.buffer.len()
        );
    }

    #[test]
    fn incremental_refresh_matches_a_fresh_view() {
        use mdcore::editor::EditCmd;
        let ctx = ctx();
        let src = "# T\n\npara one\n\n- a\n- b\n\n> q\n\n```\nc\n```\n\npara two\n\n| x | y |\n|---|---|\n| 1 | 2 |\n\nend\n".repeat(3);
        let mut ed = Editor::from_text(&src);
        ed.view = mdcore::editor::ViewMode::Formatted;
        let mut v = view(&ctx, 500.0);
        let doc = ed.doc();
        v.refresh(&ed.buffer, &doc);
        let edits = ["x", "\n\n", "- ", "**", " ", "# ", "\n"];
        for (i, t) in edits.iter().cycle().take(60).enumerate() {
            ed.cursor = (i * 37) % ed.buffer.len();
            while !ed.buffer.text().is_char_boundary(ed.cursor) {
                ed.cursor -= 1;
            }
            ed.view = mdcore::editor::ViewMode::Markup; // raw insert at the offset
            ed.exec(EditCmd::Insert((*t).into()), &mut v);
            ed.view = mdcore::editor::ViewMode::Formatted;
            let doc = ed.doc();
            v.refresh(&ed.buffer, &doc);
            let mut fresh = view(&ctx, 500.0);
            fresh.refresh(&ed.buffer, &doc.clone_without_splice());
            assert_eq!(v.keys, fresh.keys, "keys after edit {i}");
            assert_eq!(v.gaps, fresh.gaps, "gaps after edit {i}");
        }
    }

    #[test]
    fn walking_right_then_left_visits_the_same_stops() {
        let ctx = ctx();
        let src = "a **b** *c* `d` [e](u)\n\n- f\n\n> g\n";
        let mut ed = Editor::from_text(src);
        let blocks = ed.doc();
        let buf = &ed.buffer;
        let mut v = view(&ctx, 400.0);
        v.refresh(buf, &blocks);
        let mut fwd = vec![v.snap(buf, 0)];
        loop {
            let n = v.next_caret(buf, *fwd.last().unwrap());
            if n == *fwd.last().unwrap() {
                break;
            }
            fwd.push(n);
        }
        let mut back = vec![*fwd.last().unwrap()];
        loop {
            let p = v.prev_caret(buf, *back.last().unwrap());
            if p == *back.last().unwrap() {
                break;
            }
            back.push(p);
        }
        back.reverse();
        assert_eq!(fwd, back);
    }
}
