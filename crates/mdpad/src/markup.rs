//! Markup (raw source) view: one soft-wrapped monospace galley per logical
//! line, syntax colors from the shared highlighter, only visible lines laid
//! out. Implements [`Geometry`] in logical pixels for the shared editor.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use eframe::egui::text::{CCursor, LayoutJob, TextFormat};
use eframe::egui::{
    Context, CornerRadius, FontFamily, FontId, Galley, Painter, Pos2, Rect, Stroke, Vec2, vec2,
};
use mdcore::buffer::TextBuffer;
use mdcore::geometry::Geometry;
use mdcore::md::highlight::{self, Hl};
use mdcore::md::model::DocBlocks;
use mdcore::md::parse::Block;
use mdcore::md::yaml;

use crate::fonts;
use crate::page::PageView;
use crate::theme::{PadTheme, hl_style};

/// Galley cache entries kept before the cache is cleared.
const CACHE_LIMIT: usize = 6000;

/// Lines highlighted around a requested line (before / after it).
const HL_BEFORE: usize = 80;
const HL_AFTER: usize = 240;

/// The markup view's layout state and caches.
pub struct MarkupView {
    ctx: Context,
    /// Font size in points.
    pub font_size: f32,
    /// Wrap width of the text column in points.
    wrap_width: f32,
    theme: PadTheme,
    yaml: bool,
    version: u64,
    /// Line heights (measured or estimated) and their prefix sums.
    heights: Vec<f32>,
    prefix: Vec<f32>,
    prefix_dirty: bool,
    /// Parsed blocks, used to cut highlight windows at safe boundaries.
    blocks: Arc<Vec<Block>>,
    /// Highlight runs (relative to line start) for the lines in `hl_window`.
    hl_window: Range<usize>,
    hl_lines: Vec<Vec<(Range<usize>, Hl)>>,
    hl_version: u64,
    cache: HashMap<u64, Arc<Galley>>,
    /// Rows per page, set from the viewport height.
    pub page_rows: usize,
}

impl MarkupView {
    /// Creates an empty view bound to an egui context (for text layout).
    pub fn new(ctx: &Context) -> Self {
        MarkupView {
            ctx: ctx.clone(),
            font_size: 15.0,
            wrap_width: 600.0,
            theme: crate::theme::LIGHT,
            yaml: false,
            version: u64::MAX,
            heights: Vec::new(),
            prefix: vec![0.0],
            prefix_dirty: false,
            blocks: Arc::new(Vec::new()),
            hl_window: 0..0,
            hl_lines: Vec::new(),
            hl_version: u64::MAX,
            cache: HashMap::new(),
            page_rows: 20,
        }
    }

    /// Changes the inputs that affect every line's layout.
    pub fn configure(&mut self, wrap_width: f32, theme: &PadTheme, yaml: bool, font_size: f32) {
        let wrap_width = wrap_width.max(80.0).round();
        if wrap_width != self.wrap_width
            || *theme != self.theme
            || yaml != self.yaml
            || font_size != self.font_size
        {
            self.wrap_width = wrap_width;
            self.theme = *theme;
            self.yaml = yaml;
            self.font_size = font_size;
            self.version = u64::MAX; // force a rebuild on the next sync
        }
    }

    fn font(&self, bold: bool) -> FontId {
        let family = if bold {
            FontFamily::Name(fonts::MONO_BOLD.into())
        } else {
            FontFamily::Monospace
        };
        FontId::new(self.font_size, family)
    }

    /// Height of one unwrapped text row.
    pub fn row_height(&self) -> f32 {
        let font = self.font(false);
        self.ctx.fonts_mut(|f| f.row_height(&font))
    }

    fn estimate(&self, line: &str, row_h: f32) -> f32 {
        let per_row = (self.wrap_width / (self.font_size * 0.6)).max(1.0);
        row_h * (line.chars().count() as f32 / per_row).ceil().max(1.0)
    }

    /// Rebuilds the per-line index from scratch (estimated heights).
    pub fn refresh(&mut self, buffer: &TextBuffer) {
        if self.version == buffer.version() {
            return;
        }
        self.version = buffer.version();
        let row_h = self.row_height();
        self.heights = (0..buffer.line_count())
            .map(|li| self.estimate(buffer.line(li), row_h))
            .collect();
        self.prefix_dirty = true;
        self.hl_version = u64::MAX;
    }

    /// Updates the line index after an edit: only the lines the change
    /// touched get new (estimated) heights; all others keep theirs.
    pub fn refresh_doc(&mut self, buffer: &TextBuffer, doc: &DocBlocks) {
        if self.version == buffer.version() {
            return;
        }
        self.blocks = Arc::clone(&doc.blocks);
        if let Some((from, ch)) = doc.change
            && from == self.version
        {
            let n0 = buffer.line_of(ch.start.min(buffer.len()));
            let n1 = buffer.line_of((ch.start + ch.inserted).min(buffer.len()));
            let added = buffer.line_count() as isize - self.heights.len() as isize;
            let old_count = (n1 - n0 + 1) as isize - added;
            if old_count >= 1 && n0 + old_count as usize <= self.heights.len() {
                let row_h = self.row_height();
                let fresh: Vec<f32> = (n0..=n1)
                    .map(|li| self.estimate(buffer.line(li), row_h))
                    .collect();
                self.heights.splice(n0..n0 + old_count as usize, fresh);
                self.prefix_dirty = true;
                self.version = buffer.version();
                self.hl_version = u64::MAX;
                return;
            }
        }
        self.refresh(buffer);
    }

    /// Highlights the window of lines around `li` (cut at safe block
    /// boundaries so it matches a whole-document pass).
    fn ensure_hl(&mut self, buffer: &TextBuffer, li: usize) {
        if self.hl_version == self.version && self.hl_window.contains(&li) {
            return;
        }
        let first = li.saturating_sub(HL_BEFORE);
        let last = (li + HL_AFTER).min(buffer.line_count() - 1);
        let mut start = buffer.line_start(first);
        let mut end = buffer.line_range(last).end;
        if !self.yaml {
            // widen to top-level blocks that follow a blank line
            let safe = |b: &Block, src: &str| {
                b.quote_depth == 0
                    && b.list.is_none()
                    && (b.range.start == 0 || src[..b.range.start].ends_with("\n\n"))
            };
            let src = buffer.text();
            let bi = self.blocks.partition_point(|b| b.range.start <= start);
            start = self.blocks[..bi]
                .iter()
                .rev()
                .find(|b| safe(b, src))
                .map(|b| b.range.start)
                .unwrap_or(0);
            let bj = self.blocks.partition_point(|b| b.range.start <= end);
            end = self.blocks[bj..]
                .iter()
                .find(|b| safe(b, src))
                .map(|b| b.range.start)
                .unwrap_or(src.len());
        }
        let hls = if self.yaml {
            yaml::yaml_highlights(buffer.text(), start..end)
        } else {
            highlight::highlights_range(buffer.text(), start..end)
        };
        let w0 = buffer.line_of(start);
        // `end` is exclusive: a window ending at a line start stops on the
        // line before it (the document's last line always belongs to it)
        let w1 = if end >= buffer.len() {
            buffer.line_count() - 1
        } else {
            buffer.line_of(end.saturating_sub(1).max(start))
        };
        self.hl_lines = vec![Vec::new(); w1 - w0 + 1];
        for (r, hl) in hls {
            let a = buffer.line_of(r.start).max(w0);
            let b = buffer.line_of(r.end.max(r.start)).min(w1);
            for l in a..=b {
                let lr = buffer.line_range(l);
                let s = r.start.max(lr.start);
                let e = r.end.min(lr.end);
                if s < e {
                    self.hl_lines[l - w0].push((s - lr.start..e - lr.start, hl));
                }
            }
        }
        self.hl_window = w0..w1 + 1;
        self.hl_version = self.version;
    }

    fn key(&self, text: &str, hls: &[(Range<usize>, Hl)]) -> u64 {
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        for (r, hl) in hls {
            r.hash(&mut h);
            (*hl as u8).hash(&mut h);
        }
        self.wrap_width.to_bits().hash(&mut h);
        self.font_size.to_bits().hash(&mut h);
        self.theme.name.hash(&mut h);
        h.finish()
    }

    fn ensure_prefix(&mut self) {
        if !self.prefix_dirty && self.prefix.len() == self.heights.len() + 1 {
            return;
        }
        self.prefix.clear();
        self.prefix.reserve(self.heights.len() + 1);
        let mut y = 0.0;
        self.prefix.push(0.0);
        for h in &self.heights {
            y += h;
            self.prefix.push(y);
        }
        self.prefix_dirty = false;
    }

    /// Total content height in points.
    pub fn total_height(&mut self) -> f32 {
        self.ensure_prefix();
        *self.prefix.last().unwrap_or(&0.0)
    }

    /// Top y of logical line `li`.
    pub fn line_top(&mut self, li: usize) -> f32 {
        self.ensure_prefix();
        self.prefix[li.min(self.prefix.len() - 1)]
    }

    /// Logical line at content y.
    pub fn line_at_y(&mut self, y: f32) -> usize {
        self.ensure_prefix();
        let n = self.heights.len();
        let i = self.prefix.partition_point(|top| *top <= y);
        i.saturating_sub(1).min(n.saturating_sub(1))
    }

    /// The laid-out galley of line `li` (cached by content).
    pub fn galley(&mut self, buffer: &TextBuffer, li: usize) -> Arc<Galley> {
        self.ensure_hl(buffer, li);
        let hls = &self.hl_lines[li - self.hl_window.start];
        let key = self.key(buffer.line(li), hls);
        if let Some(g) = self.cache.get(&key) {
            let g = Arc::clone(g);
            self.set_height(li, g.size().y);
            return g;
        }
        let job = self.job(buffer.line(li), hls);
        let galley = self.ctx.fonts_mut(|f| f.layout_job(job));
        if self.cache.len() >= CACHE_LIMIT {
            self.cache.clear();
        }
        self.cache.insert(key, Arc::clone(&galley));
        self.set_height(li, galley.size().y);
        galley
    }

    fn set_height(&mut self, li: usize, h: f32) {
        if (self.heights[li] - h).abs() > 0.01 {
            self.heights[li] = h;
            self.prefix_dirty = true;
        }
    }

    fn job(&self, line: &str, hls: &[(Range<usize>, Hl)]) -> LayoutJob {
        // per-byte style index; later (inner) ranges refine earlier ones
        let mut style: Vec<Option<Hl>> = vec![None; line.len()];
        for (r, hl) in hls {
            for s in &mut style[r.clone()] {
                *s = Some(*hl);
            }
        }
        // tabs become one space each: char counts (and so caret math) stay equal
        let shown = line.replace('\t', " ");
        let mut job = LayoutJob::default();
        job.wrap.max_width = self.wrap_width;
        let mut start = 0;
        while start < shown.len() {
            let cur = style[start];
            let mut end = start;
            while end < shown.len() && style[end] == cur {
                end += 1;
            }
            while !shown.is_char_boundary(end) {
                end += 1;
            }
            job.append(&shown[start..end], 0.0, self.format(cur));
            start = end;
        }
        if shown.is_empty() {
            job.append("", 0.0, self.format(None));
        }
        job
    }

    fn format(&self, hl: Option<Hl>) -> TextFormat {
        let t = &self.theme;
        let (color, bold, italics, underline, strike) = match hl {
            Some(h) => hl_style(t, h),
            None => (t.text, false, false, false, false),
        };
        TextFormat {
            font_id: self.font(bold),
            color,
            italics,
            underline: if underline {
                Stroke::new(1.0, color)
            } else {
                Stroke::NONE
            },
            strikethrough: if strike {
                Stroke::new(1.0, color)
            } else {
                Stroke::NONE
            },
            ..Default::default()
        }
    }

    // ------------------------------------------------------------ offset <-> galley

    /// (line, char index in line) of a source offset.
    fn locate(buffer: &TextBuffer, offset: usize) -> (usize, usize) {
        let li = buffer.line_of(offset);
        let rel = offset - buffer.line_start(li);
        (li, buffer.line(li)[..rel].chars().count())
    }

    /// Source offset of a char index in line `li`, snapped to a grapheme start.
    fn offset_of(buffer: &TextBuffer, li: usize, ci: usize) -> usize {
        let line = buffer.line(li);
        let byte = line
            .char_indices()
            .nth(ci)
            .map(|(b, _)| b)
            .unwrap_or(line.len());
        // never land inside a grapheme cluster (combining marks, emoji ZWJ)
        let start = buffer.line_start(li);
        crate::formatted::snap_to_grapheme(buffer, start + byte, start, start + line.len())
    }

    fn ccursor(ci: usize) -> CCursor {
        CCursor {
            index: ci.into(),
            prefer_next_row: true,
        }
    }

    /// Caret rectangle of `offset` in content coordinates (x from the
    /// text column's left edge, y from the document top).
    pub fn caret_rect(&mut self, buffer: &TextBuffer, offset: usize) -> eframe::egui::Rect {
        let (li, ci) = Self::locate(buffer, offset);
        let g = self.galley(buffer, li);
        let top = self.line_top(li);
        g.pos_from_cursor(Self::ccursor(ci))
            .translate(vec2(0.0, top))
    }

    /// Source offset under a content-coordinate point.
    pub fn offset_at_point(&mut self, buffer: &TextBuffer, p: Vec2) -> usize {
        let li = self.line_at_y(p.y.max(0.0));
        let g = self.galley(buffer, li);
        let top = self.line_top(li);
        let cc = g.cursor_from_pos(vec2(p.x, p.y - top));
        Self::offset_of(buffer, li, cc.index.into())
    }

    /// (line, row) of a caret and the row count of that line.
    fn row_of(&mut self, buffer: &TextBuffer, offset: usize) -> (usize, usize) {
        let (li, ci) = Self::locate(buffer, offset);
        let g = self.galley(buffer, li);
        (li, g.layout_from_cursor(Self::ccursor(ci)).row)
    }

    /// Selection highlight rectangles for line `li`, in galley coordinates.
    pub fn selection_rects(
        &mut self,
        buffer: &TextBuffer,
        li: usize,
        sel: &Range<usize>,
    ) -> Vec<eframe::egui::Rect> {
        let lr = buffer.line_range(li);
        // the newline belongs to the selection when sel reaches past line end
        let newline_selected = sel.start <= lr.end && sel.end > lr.end;
        let s = sel.start.max(lr.start);
        let e = sel.end.min(lr.end);
        if s > e || (s == e && !newline_selected) {
            return Vec::new();
        }
        let line = buffer.line(li);
        let cs = line[..s - lr.start].chars().count();
        let ce = line[..e - lr.start].chars().count();
        let g = self.galley(buffer, li);
        let mut rects = Vec::new();
        let mut row_start = 0usize;
        let space = self.font_size * 0.6;
        for (ri, placed) in g.rows.iter().enumerate() {
            let n = placed.row.char_count_excluding_newline().0;
            let row_end = row_start + n;
            let last_row = ri + 1 == g.rows.len();
            let a = cs.max(row_start);
            let b = ce.min(row_end);
            let mut x0 = None;
            let mut x1 = 0.0;
            if a < b || (a == b && a >= row_start && a <= row_end) {
                x0 = Some(placed.pos.x + placed.row.x_offset((a - row_start).into()));
                x1 = placed.pos.x + placed.row.x_offset((b - row_start).into());
            }
            // selection continues past this row's end (wrap or newline)
            let continues = ce > row_end || (last_row && newline_selected);
            if let Some(x0v) = x0
                && (a < b || continues)
            {
                let x1v = if continues { x1 + space } else { x1 };
                let r = placed.rect();
                rects.push(eframe::egui::Rect::from_min_max(
                    eframe::egui::pos2(x0v, r.min.y),
                    eframe::egui::pos2(x1v, r.max.y),
                ));
            }
            row_start = row_end;
        }
        rects
    }

    /// Number of logical lines currently indexed.
    pub fn line_count(&self) -> usize {
        self.heights.len()
    }
}

impl PageView for MarkupView {
    fn configure(&mut self, text_width: f32, theme: &PadTheme, yaml: bool, font_size: f32) {
        MarkupView::configure(self, text_width, theme, yaml, font_size);
    }

    fn refresh(&mut self, buffer: &TextBuffer, doc: &DocBlocks) {
        MarkupView::refresh_doc(self, buffer, doc);
    }

    fn row_height(&self) -> f32 {
        MarkupView::row_height(self)
    }

    fn set_page_rows(&mut self, rows: usize) {
        self.page_rows = rows;
    }

    fn total_height(&mut self) -> f32 {
        MarkupView::total_height(self)
    }

    fn item_count(&self) -> usize {
        self.line_count()
    }

    fn item_top(&mut self, i: usize) -> f32 {
        self.line_top(i)
    }

    fn item_at_y(&mut self, y: f32) -> usize {
        self.line_at_y(y)
    }

    fn paint_item(
        &mut self,
        buffer: &TextBuffer,
        i: usize,
        painter: &Painter,
        origin: Pos2,
        sel: Option<&Range<usize>>,
    ) {
        let galley = self.galley(buffer, i);
        let line_origin = origin + vec2(0.0, self.line_top(i));
        if let Some(s) = sel {
            for r in self.selection_rects(buffer, i, s) {
                painter.rect_filled(
                    r.translate(line_origin.to_vec2()),
                    CornerRadius::ZERO,
                    self.theme.selection,
                );
            }
        }
        painter.galley(line_origin, galley, self.theme.text);
    }

    fn caret_rect(&mut self, buffer: &TextBuffer, offset: usize) -> Rect {
        MarkupView::caret_rect(self, buffer, offset)
    }

    fn offset_at_point(&mut self, buffer: &TextBuffer, p: Vec2) -> usize {
        MarkupView::offset_at_point(self, buffer, p)
    }
}

impl Geometry for MarkupView {
    fn sync(&mut self, buffer: &TextBuffer, doc: &DocBlocks) {
        self.refresh_doc(buffer, doc);
    }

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
        let (li, ci) = Self::locate(buffer, caret);
        let g = self.galley(buffer, li);
        let cc = g.cursor_begin_of_row(&Self::ccursor(ci));
        Self::offset_of(buffer, li, cc.index.into())
    }

    fn row_end(&mut self, buffer: &TextBuffer, caret: usize) -> usize {
        let (li, ci) = Self::locate(buffer, caret);
        let g = self.galley(buffer, li);
        let row = g.layout_from_cursor(Self::ccursor(ci)).row;
        let cc = g.cursor_end_of_row(&Self::ccursor(ci));
        let mut end: usize = cc.index.into();
        // On a soft-wrapped row the end equals the next row's start (same
        // byte offset). Stop before the wrap space instead, like a word
        // processor, so the caret stays on this row.
        if row + 1 < g.rows.len() && end > 0 {
            let line = buffer.line(li);
            if line.chars().nth(end - 1).is_some_and(char::is_whitespace) {
                end -= 1;
            }
        }
        Self::offset_of(buffer, li, end)
    }

    fn caret_x(&mut self, buffer: &TextBuffer, caret: usize) -> f32 {
        self.caret_rect(buffer, caret).min.x
    }

    fn vertical(&mut self, buffer: &TextBuffer, caret: usize, goal_x: f32, rows: isize) -> usize {
        let (mut li, mut row) = self.row_of(buffer, caret);
        let last_line = buffer.line_count() - 1;
        let mut moved = false;
        for _ in 0..rows.unsigned_abs() {
            if rows < 0 {
                if row > 0 {
                    row -= 1;
                } else if li > 0 {
                    li -= 1;
                    row = self.galley(buffer, li).rows.len().saturating_sub(1);
                } else {
                    break;
                }
            } else {
                let n = self.galley(buffer, li).rows.len();
                if row + 1 < n {
                    row += 1;
                } else if li < last_line {
                    li += 1;
                    row = 0;
                } else {
                    break;
                }
            }
            moved = true;
        }
        if !moved {
            return caret;
        }
        let g = self.galley(buffer, li);
        let r = g.rows[row.min(g.rows.len() - 1)].rect();
        let cc = g.cursor_from_pos(vec2(goal_x, r.center().y));
        Self::offset_of(buffer, li, cc.index.into())
    }

    fn page_rows(&self) -> usize {
        self.page_rows.max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::RawInput;
    use mdcore::editor::{EditCmd, Editor, Motion};

    /// A context with fonts ready, no window needed.
    fn ctx() -> Context {
        let ctx = Context::default();
        crate::fonts::install(&ctx);
        let mut out = ctx.run_ui(RawInput::default(), |_| {});
        out.textures_delta.clear(); // no renderer in tests
        ctx
    }

    fn view(ctx: &Context, width: f32) -> MarkupView {
        let mut v = MarkupView::new(ctx);
        v.configure(width, &crate::theme::LIGHT, false, 15.0);
        v
    }

    fn mv(ed: &mut Editor, v: &mut MarkupView, motion: Motion) {
        ed.exec(
            EditCmd::Move {
                motion,
                select: false,
            },
            v,
        );
    }

    #[test]
    fn caret_point_round_trip_on_every_offset() {
        let ctx = ctx();
        let src = "# Title\n\nsome **bold** text and a much longer line that wraps around\n- é 日本 👍🏽\n";
        let buf = TextBuffer::from_string(src.into());
        for width in [120.0, 300.0, 800.0] {
            let mut v = view(&ctx, width);
            v.refresh(&buf);
            let mut off = 0;
            loop {
                let r = v.caret_rect(&buf, off);
                let back = v.offset_at_point(&buf, r.center().to_vec2());
                assert_eq!(back, off, "width {width}: offset {off} -> {back}");
                if off == buf.len() {
                    break;
                }
                off = buf.next_grapheme(off);
            }
        }
    }

    #[test]
    fn vertical_moves_follow_wrapped_rows_and_keep_goal_x() {
        let ctx = ctx();
        let long = "word ".repeat(40);
        let src = format!("short\n{long}\nend");
        let mut ed = Editor::from_text(&src);
        let mut v = view(&ctx, 200.0);
        // Down from line 0 enters the first wrapped row of line 1
        ed.cursor = 2;
        mv(&mut ed, &mut v, Motion::Down);
        let li = ed.buffer.line_of(ed.cursor);
        assert_eq!(li, 1);
        let first_row_end = ed.cursor;
        // further Downs stay inside the wrapped line before reaching "end"
        mv(&mut ed, &mut v, Motion::Down);
        assert_eq!(ed.buffer.line_of(ed.cursor), 1);
        assert!(ed.cursor > first_row_end);
        for _ in 0..40 {
            mv(&mut ed, &mut v, Motion::Down);
        }
        assert_eq!(ed.buffer.line_of(ed.cursor), 2);
        // all the way up returns to the goal column on line 0
        for _ in 0..60 {
            mv(&mut ed, &mut v, Motion::Up);
        }
        assert_eq!(ed.cursor, 2);
    }

    #[test]
    fn home_end_use_the_visual_row() {
        let ctx = ctx();
        let long = "word ".repeat(40);
        let mut ed = Editor::from_text(&long);
        let mut v = view(&ctx, 200.0);
        ed.cursor = 2;
        mv(&mut ed, &mut v, Motion::End);
        let end = ed.cursor;
        assert!(end > 2 && end < long.len(), "End stops at the wrap, got {end}");
        mv(&mut ed, &mut v, Motion::Home);
        assert_eq!(ed.cursor, 0);
    }

    /// Keystroke latency of the markup view on a 1 MB document. Run with
    /// `cargo test -p mdpad --profile release-gui -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn perf_markup_keystroke_on_1mb() {
        use std::time::Instant;
        let ctx = ctx();
        let mut ed = Editor::from_text(&crate::formatted::tests::big_doc());
        let mut v = view(&ctx, 700.0);
        v.refresh(&ed.buffer);
        ed.cursor = ed.buffer.len() / 2;
        while !ed.buffer.text().is_char_boundary(ed.cursor) {
            ed.cursor -= 1;
        }
        let mut times = Vec::new();
        for _ in 0..30 {
            let t = Instant::now();
            ed.exec(EditCmd::Insert("x".into()), &mut v);
            let doc = ed.doc();
            v.refresh_doc(&ed.buffer, &doc);
            let r = v.caret_rect(&ed.buffer, ed.cursor);
            let first = v.line_at_y((r.min.y - 400.0).max(0.0));
            let last = v.line_at_y(r.max.y + 400.0);
            for li in first..=last {
                v.galley(&ed.buffer, li);
            }
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        eprintln!(
            "markup 1 MB keystroke: p50 {:.2} ms, max {:.2} ms",
            times[times.len() / 2],
            times[times.len() - 1]
        );
    }

    #[test]
    fn windowed_highlights_match_a_whole_document_pass() {
        let ctx = ctx();
        let src = "# H\n\npara **b**\n\n```\nlet x = 1;\n```\n\n- a\n- b\n\n> q *i*\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n".repeat(40);
        let mut ed = Editor::from_text(&src);
        let doc = ed.doc();
        let buf = &ed.buffer;
        let mut v = view(&ctx, 600.0);
        v.refresh_doc(buf, &doc);
        // whole-document highlights, split per line like the view does
        let full = highlight::highlights(buf.text());
        let per_line = |li: usize| -> Vec<(Range<usize>, Hl)> {
            let lr = buf.line_range(li);
            full.iter()
                .filter_map(|(r, h)| {
                    let s = r.start.max(lr.start);
                    let e = r.end.min(lr.end);
                    (s < e).then(|| (s - lr.start..e - lr.start, *h))
                })
                .collect()
        };
        for li in [0, 5, 137, 400, buf.line_count() - 1] {
            v.ensure_hl(buf, li);
            for l in v.hl_window.clone() {
                assert_eq!(
                    v.hl_lines[l - v.hl_window.start],
                    per_line(l),
                    "line {l} {:?} window {:?}",
                    buf.line(l),
                    v.hl_window
                );
            }
        }
    }

    #[test]
    fn heights_follow_edits() {
        let ctx = ctx();
        let mut ed = Editor::from_text("a\nb\n");
        let mut v = view(&ctx, 400.0);
        v.refresh(&ed.buffer);
        let before = v.total_height();
        ed.cursor = 1;
        ed.exec(EditCmd::Insert("\nnew line".into()), &mut v);
        v.refresh(&ed.buffer);
        assert!(v.total_height() > before);
        assert_eq!(v.line_count(), 4);
    }
}
