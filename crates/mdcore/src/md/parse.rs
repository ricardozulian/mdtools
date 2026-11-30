//! Stage 1 of the render pipeline: fold pulldown-cmark's offset events into
//! a flat block model where every piece of display text knows its source
//! byte range. This mapping is what makes the formatted view editable.

use std::borrow::Cow;
use std::ops::Range;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// Bit flags describing inline Markdown styles.
pub mod flags {
    /// Strong emphasis.
    pub const BOLD: u8 = 1;
    /// Emphasis.
    pub const ITALIC: u8 = 1 << 1;
    /// Strikethrough.
    pub const STRIKE: u8 = 1 << 2;
    /// Inline code.
    pub const CODE: u8 = 1 << 3;
    /// Link text.
    pub const LINK: u8 = 1 << 4;
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// How a parsed span obtains its displayed text.
pub enum SpanText {
    /// Display text is exactly `src[range]` — the common case, and the
    /// only kind the cursor can enter grapheme-by-grapheme.
    Verbatim,
    /// Generated text (checkbox glyphs, image placeholders, soft-break
    /// spaces); `range` is only an anchor into the source.
    Synthetic(Cow<'static, str>),
    /// A hard line break inside a block.
    LineBreak,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Inline content with style flags and a source-byte relationship.
pub struct Span {
    /// Whether display text is source-backed, generated, or a line break.
    pub text: SpanText,
    /// Combined inline [`flags`].
    pub flags: u8,
    /// Source range, or source anchor range for synthetic content.
    pub range: Range<usize>,
}

impl Span {
    /// Resolves the text displayed for this span.
    pub fn display<'a>(&'a self, src: &'a str) -> &'a str {
        match &self.text {
            SpanText::Verbatim => &src[self.range.clone()],
            SpanText::Synthetic(s) => s,
            SpanText::LineBreak => "",
        }
    }
}

/// List-item context carried by blocks inside a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListCtx {
    /// Zero-based nesting depth.
    pub depth: usize,
    /// The literal source marker ("- ", "3. ").
    pub marker: String,
    /// True on the item's first block — the one that displays the marker.
    pub first: bool,
    /// Task-list state: `Some(true)` checked, `Some(false)` unchecked.
    pub task: Option<bool>,
}

impl ListCtx {
    /// What the marker looks like on screen: bullets become "• ",
    /// ordered markers stay literal, task items append their checkbox.
    pub fn display_marker(&self) -> String {
        let mut marker = if self.marker.trim_end().len() == 1
            && matches!(self.marker.as_bytes()[0], b'-' | b'*' | b'+')
        {
            "• ".to_string()
        } else {
            self.marker.clone()
        };
        if let Some(checked) = self.task {
            marker.push_str(if checked { "[×] " } else { "[ ] " });
        }
        marker
    }
}

/// Inline spans belonging to one table cell.
pub type CellSpans = Vec<Span>;

#[derive(Debug, Clone, PartialEq)]
/// Supported block-level Markdown presentation.
pub enum BlockKind {
    /// Normal paragraph text.
    Paragraph,
    /// Heading with a one-based level.
    Heading(u8),
    /// Fenced or indented code.
    CodeBlock,
    /// GFM table model.
    Table {
        /// Column alignment declarations.
        alignments: Vec<Alignment>,
        /// Header cells.
        head: Vec<CellSpans>,
        /// Body rows and cells.
        rows: Vec<Vec<CellSpans>>,
    },
    /// Horizontal rule.
    Rule,
    /// Raw HTML block.
    Html,
    /// YAML-style metadata block.
    Metadata,
}

#[derive(Debug, Clone, PartialEq)]
/// Parsed block plus source and nesting context.
pub struct Block {
    /// Block presentation kind.
    pub kind: BlockKind,
    /// Number of containing block quotes.
    pub quote_depth: usize,
    /// Containing list-item context, when applicable.
    pub list: Option<ListCtx>,
    /// Complete source-byte range occupied by the block.
    pub range: Range<usize>,
    /// Inline display spans in source order.
    pub spans: Vec<Span>,
}

/// Returns the CommonMark/GFM extensions enabled by mdperfect.
///
/// pulldown-cmark's YAML metadata option is deliberately off: it accepts a
/// `---` … `---` pair anywhere in the document, so the text between two
/// horizontal rules turned into "front matter". [`front_matter`] detects
/// real front matter (document start only) instead.
pub fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// YAML front matter at the very start of `src`: a `---` line, at least
/// one non-blank line, then a `---` or `...` line. Returns the block range
/// (opening line start to the end of the closing delimiter) and the
/// content range (between the delimiter lines, with its newlines).
pub fn front_matter(src: &str) -> Option<(Range<usize>, Range<usize>)> {
    let first_end = src.find('\n')?;
    if src[..first_end].trim_end() != "---" {
        return None;
    }
    let content_start = first_end + 1;
    let mut pos = content_start;
    for (i, line) in src[content_start..].split_inclusive('\n').enumerate() {
        let l = line.trim_end_matches('\n').trim_end();
        if i == 0 && l.is_empty() {
            return None; // "---" followed by a blank line is a rule
        }
        if i > 0 && (l == "---" || l == "...") {
            return Some((0..pos + l.len(), content_start..pos));
        }
        if i == 0 && (l == "---" || l == "...") {
            return None;
        }
        pos += line.len();
    }
    None
}

/// The literal list marker ("- ", "12. ") at a source offset.
fn item_marker(src: &str, start: usize) -> String {
    // an indented top-level item's range starts at its indentation
    let s = src[start..].trim_start_matches([' ', '\t']);
    let end = s
        .char_indices()
        .find(|(i, c)| c.is_whitespace() || *i > 8)
        .map(|(i, _)| i)
        .unwrap_or(s.len().min(2));
    format!("{} ", &s[..end])
}

/// The offset after a task checkbox ("[ ] ", "[x] ") at `at`, or `at`.
fn after_checkbox(src: &str, at: usize) -> usize {
    let s = src[at..].trim_start_matches([' ', '\t']);
    let skipped = src.len() - at - s.len();
    let b = s.as_bytes();
    if b.len() >= 3 && b[0] == b'[' && b[2] == b']' {
        let mut end = at + skipped + 3;
        if src[end..].starts_with(' ') {
            end += 1;
        }
        end
    } else {
        at
    }
}

struct ItemCtx {
    marker: String,
    task: Option<bool>,
    /// True until the item's first block claims the marker.
    fresh: bool,
}

#[derive(Default)]
struct TableBuilder {
    alignments: Vec<Alignment>,
    head: Vec<CellSpans>,
    rows: Vec<Vec<CellSpans>>,
    cur_row: Vec<CellSpans>,
    cur_cell: Option<CellSpans>,
}

struct Builder<'a> {
    src: &'a str,
    blocks: Vec<Block>,
    cur: Option<Block>,
    quote_depth: usize,
    list_depth: usize,
    items: Vec<ItemCtx>,
    bold: u32,
    italic: u32,
    strike: u32,
    link: u32,
    image: u32,
    image_alt: String,
    image_start: usize,
    table: Option<TableBuilder>,
}

impl<'a> Builder<'a> {
    fn new(src: &'a str) -> Self {
        Builder {
            src,
            blocks: Vec::new(),
            cur: None,
            quote_depth: 0,
            list_depth: 0,
            items: Vec::new(),
            bold: 0,
            italic: 0,
            strike: 0,
            link: 0,
            image: 0,
            image_alt: String::new(),
            image_start: 0,
            table: None,
        }
    }

    fn flags(&self) -> u8 {
        let mut f = 0;
        if self.bold > 0 {
            f |= flags::BOLD;
        }
        if self.italic > 0 {
            f |= flags::ITALIC;
        }
        if self.strike > 0 {
            f |= flags::STRIKE;
        }
        if self.link > 0 {
            f |= flags::LINK;
        }
        f
    }

    fn list_ctx(&mut self) -> Option<ListCtx> {
        let depth = self.items.len().checked_sub(1)?;
        let item = self.items.last_mut()?;
        let first = item.fresh;
        item.fresh = false;
        Some(ListCtx {
            depth,
            marker: item.marker.clone(),
            first,
            task: item.task,
        })
    }

    fn start_block(&mut self, kind: BlockKind, start: usize) {
        self.finish(start);
        let list = self.list_ctx();
        self.cur = Some(Block {
            kind,
            quote_depth: self.quote_depth,
            list,
            range: start..start,
            spans: Vec::new(),
        });
    }

    /// Tight list items emit inline content without a Paragraph wrapper.
    fn ensure_block(&mut self, start: usize) {
        if self.cur.is_none() {
            self.start_block(BlockKind::Paragraph, start);
        }
    }

    fn finish(&mut self, end: usize) {
        if let Some(mut b) = self.cur.take() {
            // the list lives as long as the document: no spare capacity
            b.spans.shrink_to_fit();
            b.range.end = b.range.end.max(end.min(self.src.len()));
            self.blocks.push(b);
        }
    }

    /// Spaces at the end of a paragraph's last line are not Markdown text,
    /// but the caret must get past them: a space typed at the end of a
    /// paragraph stays there until the next word. They become a plain span.
    fn trailing_spaces(&mut self, end: usize) {
        if self.table.is_some() || self.image > 0 {
            return;
        }
        let line = self.src[..end.min(self.src.len())].trim_end_matches(['\n', '\r']);
        let text = line.trim_end_matches([' ', '\t']);
        let Some(cur) = self.cur.as_mut() else {
            return;
        };
        let last = cur.spans.last().map_or(cur.range.start, |s| s.range.end);
        if text.len() < line.len() && text.len() >= last {
            cur.spans.push(Span {
                text: SpanText::Verbatim,
                flags: 0,
                range: text.len()..line.len(),
            });
            cur.range.end = cur.range.end.max(line.len());
        }
    }

    fn sink(&mut self, span: Span) {
        if self.image > 0 {
            if let SpanText::Verbatim = span.text {
                self.image_alt.push_str(&self.src[span.range]);
            } else if let SpanText::Synthetic(s) = &span.text {
                self.image_alt.push_str(s);
            }
            return;
        }
        if let Some(t) = &mut self.table
            && let Some(cell) = &mut t.cur_cell
        {
            cell.push(span);
            return;
        }
        self.ensure_block(span.range.start);
        let cur = self.cur.as_mut().unwrap();
        cur.range.end = cur.range.end.max(span.range.end);
        cur.spans.push(span);
    }

    fn build(self) -> Vec<Block> {
        self.build_with(options())
    }

    fn build_with(mut self, opts: Options) -> Vec<Block> {
        let parser = Parser::new_ext(self.src, opts);
        for (event, range) in parser.into_offset_iter() {
            self.event(event, range);
        }
        self.finish(self.src.len());
        self.blocks
    }

    fn event(&mut self, event: Event, range: Range<usize>) {
        match event {
            Event::Start(tag) => self.start_tag(tag, range),
            Event::End(tag) => self.end_tag(tag, range),
            Event::Text(_) => {
                self.sink(Span {
                    text: SpanText::Verbatim,
                    flags: self.flags(),
                    range,
                });
            }
            Event::Code(s) => {
                // range includes the backticks; recover the inner verbatim range
                let inner = self.src[range.clone()].find(s.as_ref()).map(|i| {
                    let start = range.start + i;
                    start..start + s.len()
                });
                let span = match inner {
                    Some(r) => Span {
                        text: SpanText::Verbatim,
                        flags: self.flags() | flags::CODE,
                        range: r,
                    },
                    None => Span {
                        text: SpanText::Synthetic(s.to_string().into()),
                        flags: self.flags() | flags::CODE,
                        range,
                    },
                };
                self.sink(span);
            }
            Event::Html(_) => {
                self.sink(Span {
                    text: SpanText::Verbatim,
                    flags: self.flags(),
                    range,
                });
            }
            Event::InlineHtml(_) => {
                self.sink(Span {
                    text: SpanText::Verbatim,
                    flags: self.flags() | flags::CODE,
                    range,
                });
            }
            Event::SoftBreak => {
                self.sink(Span {
                    text: SpanText::Synthetic(" ".into()),
                    flags: self.flags(),
                    range,
                });
            }
            Event::HardBreak => {
                self.sink(Span {
                    text: SpanText::LineBreak,
                    flags: 0,
                    range,
                });
            }
            Event::Rule => {
                self.finish(range.start);
                let list = self.list_ctx();
                self.blocks.push(Block {
                    kind: BlockKind::Rule,
                    quote_depth: self.quote_depth,
                    list,
                    range,
                    spans: Vec::new(),
                });
            }
            Event::TaskListMarker(checked) => {
                // in tight lists this precedes the item's first block
                if let Some(b) = &mut self.cur
                    && let Some(l) = &mut b.list
                {
                    l.task = Some(checked);
                } else if let Some(item) = self.items.last_mut() {
                    item.task = Some(checked);
                }
            }
            _ => {}
        }
    }

    fn start_tag(&mut self, tag: Tag, range: Range<usize>) {
        match tag {
            Tag::Paragraph => self.start_block(BlockKind::Paragraph, range.start),
            Tag::Heading { level, .. } => {
                self.start_block(BlockKind::Heading(level as u8), range.start)
            }
            Tag::BlockQuote(_) => {
                self.finish(range.start);
                self.quote_depth += 1;
            }
            Tag::CodeBlock(kind) => {
                self.start_block(BlockKind::CodeBlock, range.start);
                let _ = matches!(kind, CodeBlockKind::Fenced(_));
            }
            Tag::List(_) => {
                self.finish(range.start);
                self.list_depth += 1;
            }
            Tag::Item => {
                self.finish(range.start);
                self.items.push(ItemCtx {
                    marker: item_marker(self.src, range.start),
                    task: None,
                    fresh: true,
                });
            }
            Tag::Table(alignments) => {
                self.finish(range.start);
                self.table = Some(TableBuilder {
                    alignments,
                    ..Default::default()
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(t) = &mut self.table {
                    t.cur_row = Vec::new();
                }
            }
            Tag::TableCell => {
                if let Some(t) = &mut self.table {
                    t.cur_cell = Some(Vec::new());
                }
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { .. } => self.link += 1,
            Tag::Image { .. } => {
                if self.image == 0 {
                    self.image_alt.clear();
                    self.image_start = range.start;
                }
                self.image += 1;
            }
            Tag::HtmlBlock => self.start_block(BlockKind::Html, range.start),
            Tag::MetadataBlock(_) => self.start_block(BlockKind::Metadata, range.start),
            _ => {}
        }
    }

    fn end_tag(&mut self, tag: TagEnd, range: Range<usize>) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) => {
                self.trailing_spaces(range.end);
                self.finish(range.end)
            }
            TagEnd::CodeBlock | TagEnd::HtmlBlock | TagEnd::MetadataBlock(_) => {
                self.finish(range.end)
            }
            TagEnd::BlockQuote(_) => {
                self.finish(range.end);
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            TagEnd::List(_) => {
                self.finish(range.end);
                self.list_depth = self.list_depth.saturating_sub(1);
            }
            TagEnd::Item => {
                self.finish(range.end);
                // an item with no content produced no block; emit an empty
                // one so the caret has somewhere to sit after its marker
                let unclaimed = self
                    .items
                    .last()
                    .map(|i| (i.fresh, i.marker.len(), i.task.is_some()));
                if let Some((true, mlen, task)) = unclaimed {
                    let mut content = (range.start + mlen).min(range.end);
                    if task {
                        // the caret sits after the checkbox, not inside "[ ] "
                        content = after_checkbox(self.src, content).min(range.end);
                    }
                    let list = self.list_ctx();
                    self.blocks.push(Block {
                        kind: BlockKind::Paragraph,
                        quote_depth: self.quote_depth,
                        list,
                        range: content..content,
                        spans: Vec::new(),
                    });
                }
                self.items.pop();
            }
            TagEnd::Table => {
                if let Some(mut t) = self.table.take() {
                    t.rows.shrink_to_fit();
                    let list = self.list_ctx();
                    self.blocks.push(Block {
                        kind: BlockKind::Table {
                            alignments: t.alignments,
                            head: t.head,
                            rows: t.rows,
                        },
                        quote_depth: self.quote_depth,
                        list,
                        range,
                        spans: Vec::new(),
                    });
                }
            }
            TagEnd::TableHead => {
                if let Some(t) = &mut self.table {
                    t.head = std::mem::take(&mut t.cur_row);
                    t.head.shrink_to_fit();
                }
            }
            TagEnd::TableRow => {
                if let Some(t) = &mut self.table {
                    let mut row = std::mem::take(&mut t.cur_row);
                    row.shrink_to_fit();
                    t.rows.push(row);
                }
            }
            TagEnd::TableCell => {
                if let Some(t) = &mut self.table
                    && let Some(mut cell) = t.cur_cell.take()
                {
                    cell.shrink_to_fit();
                    t.cur_row.push(cell);
                }
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => self.link = self.link.saturating_sub(1),
            TagEnd::Image => {
                self.image = self.image.saturating_sub(1);
                if self.image == 0 {
                    let alt = std::mem::take(&mut self.image_alt);
                    let start = self.image_start;
                    self.sink(Span {
                        text: SpanText::Synthetic(format!("[image: {alt}]").into()),
                        flags: flags::LINK,
                        range: start..range.end,
                    });
                }
            }
            _ => {}
        }
    }
}

/// Parses Markdown into source-mapped display blocks.
pub fn parse(src: &str) -> Vec<Block> {
    let blocks = match front_matter(src) {
        Some((block, content)) => {
            let mut blocks = vec![Block {
                kind: BlockKind::Metadata,
                quote_depth: 0,
                list: None,
                range: block.clone(),
                spans: vec![Span {
                    text: SpanText::Verbatim,
                    flags: 0,
                    range: content,
                }],
            }];
            blocks.extend(parse_blocks(src, block.end..src.len()));
            blocks
        }
        None => Builder::new(src).build(),
    };
    let mut blocks = with_empty_lines(src, blocks, 0..src.len());
    blocks.shrink_to_fit();
    blocks
}

/// Parses only `src[range]` as a stand-alone document (no front matter)
/// and returns blocks with offsets into the whole `src`. `range` must
/// start at 0 or at a block start, and end at the end of `src` or at the
/// start of a block's line (as the incremental parse uses it): the empty
/// lines then come out as in [`parse`].
pub fn parse_region(src: &str, range: Range<usize>) -> Vec<Block> {
    with_empty_lines(src, parse_blocks(src, range.clone()), range)
}

/// One inline style in the source: emphasis, strong, strikethrough or a
/// code span, with the byte lengths of its two delimiters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleRun {
    /// Source range, delimiters included.
    pub range: Range<usize>,
    /// Length of the opening delimiter (`*`, `**`, `~~`, `` ` ``).
    pub open: usize,
    /// Length of the closing delimiter.
    pub close: usize,
}

impl StyleRun {
    /// The range between the two delimiters.
    pub fn inner(&self) -> Range<usize> {
        self.range.start + self.open..self.range.end - self.close
    }
}

/// The inline styles of `src[range]`, parsed as a stand-alone document,
/// with offsets into the whole `src`. Links are not included.
pub fn style_runs(src: &str, range: Range<usize>) -> Vec<StyleRun> {
    let text = &src[range.clone()];
    let mut runs = Vec::new();
    for (event, r) in Parser::new_ext(text, options()).into_offset_iter() {
        let s = &text[r.clone()];
        let ends = |c: u8| {
            let b = s.as_bytes();
            let lead = b.iter().take_while(|&&x| x == c).count();
            let trail = b.iter().rev().take_while(|&&x| x == c).count();
            (lead, trail)
        };
        let (open, close) = match event {
            Event::Start(Tag::Emphasis) => (1, 1),
            Event::Start(Tag::Strong) => (2, 2),
            Event::Start(Tag::Strikethrough) => {
                let (lead, trail) = ends(b'~');
                (lead.min(2), trail.min(2))
            }
            Event::Code(_) => ends(b'`'),
            _ => continue,
        };
        if open > 0 && close > 0 && open + close < s.len() {
            runs.push(StyleRun {
                range: range.start + r.start..range.start + r.end,
                open,
                close,
            });
        }
    }
    runs
}

/// The Markdown blocks of `src[range]`, without empty lines.
fn parse_blocks(src: &str, range: Range<usize>) -> Vec<Block> {
    let mut blocks = Builder::new(&src[range.clone()]).build_with(options());
    shift_blocks(&mut blocks, range.start as isize);
    blocks
}

impl Block {
    /// An empty line of the formatted view: a blank line where the user
    /// can type a new paragraph (see [`with_empty_lines`]).
    pub fn is_empty_line(&self) -> bool {
        self.kind == BlockKind::Paragraph
            && self.list.is_none()
            && self.quote_depth == 0
            && self.spans.is_empty()
            && self.range.is_empty()
    }
}

/// The start of the line that contains `off`.
fn line_start(src: &str, off: usize) -> usize {
    src[..off].rfind('\n').map_or(0, |i| i + 1)
}

/// The start of the first line after block `b`'s content, or past the
/// end of `src` when the content ends on the last line.
fn line_after(src: &str, b: &Block) -> usize {
    let end = if b.kind == BlockKind::CodeBlock {
        // blank lines inside a code block are code
        if b.range.end == 0 || src[..b.range.end].ends_with('\n') {
            return b.range.end;
        }
        b.range.end
    } else {
        // other block ranges can take in the blank lines after them
        b.range.start + src[b.range.clone()].trim_end().len()
    };
    src[end..].find('\n').map_or(src.len() + 1, |i| end + i + 1)
}

/// Adds an empty paragraph ([`Block::is_empty_line`]) for each blank line
/// that does more than separate two blocks, so the formatted view has a
/// place for the caret there. Enter at the end of a paragraph inserts two
/// newlines; the line between them must be such a place.
///
/// In a run of `m` blank lines (1-based line `i`):
/// - between two blocks: the even lines with `i < m` ("a\n\n\n\nb" has one);
/// - at the document end: the even lines with `i <= m`, where the line
///   after a final newline counts ("a\n\n" has one, "a\n" has none);
/// - at the document start: the odd lines with `i < m` ("\n\na" has one).
///
/// `blocks` are the blocks of `src[region]`. The region starts at 0 or at
/// a block, and ends at the end of `src` or at the start of a block's line.
fn with_empty_lines(src: &str, blocks: Vec<Block>, region: Range<usize>) -> Vec<Block> {
    if blocks.is_empty() && region.start == 0 && region.end == src.len() {
        return blocks; // a blank document is one empty line already
    }
    let mut out = Vec::with_capacity(blocks.len());
    let mut from = region.start;
    let mut at_start = region.start == 0;
    for b in blocks {
        empty_lines_in(
            src,
            from,
            Some(line_start(src, b.range.start)),
            at_start,
            &mut out,
        );
        from = line_after(src, &b);
        at_start = false;
        out.push(b);
    }
    let to = (region.end < src.len()).then_some(region.end);
    empty_lines_in(src, from, to, at_start, &mut out);
    out
}

/// Pushes the empty lines of the gap from line start `from` to the line
/// start `to` (`None`: to the end of the document).
fn empty_lines_in(src: &str, from: usize, to: Option<usize>, at_start: bool, out: &mut Vec<Block>) {
    let mut run: Vec<usize> = Vec::new();
    let mut run_at_start = at_start;
    let mut at_end = false;
    let mut p = from;
    while p <= src.len() && to.is_none_or(|t| p < t) {
        let q = src[p..].find('\n').map_or(src.len(), |i| p + i);
        if src[p..q].trim().is_empty() {
            run.push(p);
        } else {
            push_empty_lines(&run, run_at_start, false, out);
            run.clear();
            run_at_start = false;
        }
        if q == src.len() {
            at_end = to.is_none();
            break;
        }
        p = q + 1;
    }
    push_empty_lines(&run, run_at_start, at_end, out);
}

fn push_empty_lines(run: &[usize], at_start: bool, at_end: bool, out: &mut Vec<Block>) {
    let m = run.len();
    let lines = match (at_start, at_end) {
        (true, true) => return,
        (true, false) => (1..m).step_by(2),
        (false, true) => (2..m + 1).step_by(2),
        (false, false) => (2..m).step_by(2),
    };
    for i in lines {
        let at = run[i - 1];
        out.push(Block {
            kind: BlockKind::Paragraph,
            quote_depth: 0,
            list: None,
            range: at..at,
            spans: Vec::new(),
        });
    }
}

fn shift_range(r: &mut Range<usize>, delta: isize) {
    r.start = (r.start as isize + delta) as usize;
    r.end = (r.end as isize + delta) as usize;
}

fn shift_spans(spans: &mut [Span], delta: isize) {
    for s in spans {
        shift_range(&mut s.range, delta);
    }
}

/// Moves every source offset in `blocks` by `delta` bytes.
pub fn shift_blocks(blocks: &mut [Block], delta: isize) {
    if delta == 0 {
        return;
    }
    for b in blocks {
        shift_range(&mut b.range, delta);
        shift_spans(&mut b.spans, delta);
        if let BlockKind::Table { head, rows, .. } = &mut b.kind {
            for cell in head.iter_mut() {
                shift_spans(cell, delta);
            }
            for row in rows.iter_mut() {
                for cell in row.iter_mut() {
                    shift_spans(cell, delta);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts<'a>(src: &'a str, b: &'a Block) -> Vec<&'a str> {
        b.spans.iter().map(|s| s.display(src)).collect()
    }

    #[test]
    fn heading_and_paragraph() {
        let src = "# Title\n\nSome **bold** text\n";
        let blocks = parse(src);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].kind, BlockKind::Heading(1));
        assert_eq!(texts(src, &blocks[0]), vec!["Title"]);
        // the heading span maps exactly onto the source bytes of "Title"
        assert_eq!(&src[blocks[0].spans[0].range.clone()], "Title");
        assert_eq!(blocks[1].kind, BlockKind::Paragraph);
        assert_eq!(texts(src, &blocks[1]), vec!["Some ", "bold", " text"]);
        assert_eq!(blocks[1].spans[1].flags, flags::BOLD);
        assert_eq!(&src[blocks[1].spans[1].range.clone()], "bold");
    }

    /// Offsets of the empty lines in `src`.
    fn empty_lines(src: &str) -> Vec<usize> {
        parse(src)
            .iter()
            .filter(|b| b.is_empty_line())
            .map(|b| b.range.start)
            .collect()
    }

    #[test]
    fn blank_lines_that_only_separate_blocks_are_no_empty_lines() {
        for src in [
            "",
            "\n",
            "abc",
            "abc\n",
            "abc\n\ndef\n",
            "abc\n\n\ndef\n",
            "- a\n\n- b\n",
        ] {
            assert_eq!(empty_lines(src), Vec::<usize>::new(), "{src:?}");
        }
    }

    #[test]
    fn empty_lines_between_blocks_and_at_the_ends() {
        let cases: &[(&str, &[usize])] = &[
            ("abc\n\n\n\ndef\n", &[5]),
            ("abc\n\n\n\n\n\ndef\n", &[5, 7]),
            ("abc\n\n", &[5]),
            ("abc\n\n\n", &[5]),
            ("abc\n\n\n\n", &[5, 7]),
            ("\n\nabc\n", &[0]),
            ("# T\n\n\n\n- a\n", &[5]),
            ("- one\n\n\n\n- two\n", &[7]),
            // blank lines inside a code block are code
            ("```\na\n\n\n\nb\n```\n", &[]),
            ("```\na\n```\n\n\n\nb\n", &[11]),
        ];
        for (src, want) in cases {
            assert_eq!(empty_lines(src), *want, "{src:?}");
        }
    }

    #[test]
    fn a_region_parse_gives_the_same_empty_lines() {
        let src = "abc\n\n\n\ndef\n\n\n\nghi\n";
        let full = parse(src);
        // regions as the incremental parse uses them: from a block start
        // to a block's line start, or to the end
        let def = src.find("def").unwrap();
        let ghi = src.find("ghi").unwrap();
        let mut parts = parse_region(src, 0..def);
        parts.extend(parse_region(src, def..ghi));
        parts.extend(parse_region(src, ghi..src.len()));
        assert_eq!(parts, full);
    }

    #[test]
    fn an_empty_task_item_puts_the_caret_after_its_box() {
        for (src, at) in [("- a\n- [ ] \n", 10), ("- a\n- [x]\n", 9), ("- a\n- \n", 6)] {
            let blocks = parse(src);
            let empty = blocks.last().unwrap();
            assert!(empty.spans.is_empty(), "{src:?}");
            assert_eq!(empty.range, at..at, "{src:?}");
        }
    }

    #[test]
    fn list_items_carry_literal_markers() {
        let src = "- one\n- [x] done\n\n1. first\n";
        let blocks = parse(src);
        assert_eq!(blocks.len(), 3);
        let l0 = blocks[0].list.as_ref().unwrap();
        assert_eq!(l0.marker, "- ");
        assert!(l0.first);
        assert_eq!(l0.depth, 0);
        let l1 = blocks[1].list.as_ref().unwrap();
        assert_eq!(l1.task, Some(true));
        let l2 = blocks[2].list.as_ref().unwrap();
        assert_eq!(l2.marker, "1. ");
        assert_eq!(texts(src, &blocks[2]), vec!["first"]);
    }

    #[test]
    fn quote_depth_and_code_block() {
        let src = "> quoted\n\n```\nlet x = 1;\n```\n";
        let blocks = parse(src);
        assert_eq!(blocks[0].quote_depth, 1);
        assert_eq!(texts(src, &blocks[0]), vec!["quoted"]);
        assert_eq!(blocks[1].kind, BlockKind::CodeBlock);
        assert_eq!(texts(src, &blocks[1]), vec!["let x = 1;\n"]);
    }

    #[test]
    fn inline_code_maps_to_inner_bytes() {
        let src = "run `cargo test` now\n";
        let blocks = parse(src);
        let code = &blocks[0].spans[1];
        assert_eq!(code.flags, flags::CODE);
        assert_eq!(code.text, SpanText::Verbatim);
        assert_eq!(&src[code.range.clone()], "cargo test");
    }

    #[test]
    fn soft_break_becomes_synthetic_space() {
        let src = "line one\nline two\n";
        let blocks = parse(src);
        assert_eq!(blocks.len(), 1);
        let sp = &blocks[0].spans[1];
        assert_eq!(sp.text, SpanText::Synthetic(" ".into()));
        assert_eq!(&src[sp.range.clone()], "\n");
    }

    #[test]
    fn table_model() {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n";
        let blocks = parse(src);
        match &blocks[0].kind {
            BlockKind::Table { head, rows, .. } => {
                assert_eq!(head.len(), 2);
                assert_eq!(rows.len(), 1);
                assert_eq!(head[0][0].display(src), "a");
                assert_eq!(rows[0][1][0].display(src), "2");
            }
            other => panic!("expected table, got {other:?}"),
        }
    }

    #[test]
    fn image_becomes_placeholder() {
        let src = "see ![a cat](cat.png) here\n";
        let blocks = parse(src);
        let img = &blocks[0].spans[1];
        assert_eq!(img.text, SpanText::Synthetic("[image: a cat]".into()));
    }

    #[test]
    fn yaml_front_matter_is_metadata_block() {
        let src = "---\ntitle: Test\n---\n\nBody\n";
        let blocks = parse(src);
        assert_eq!(blocks[0].kind, BlockKind::Metadata);
        assert_eq!(texts(src, &blocks[0]), vec!["title: Test\n"]);
        assert_eq!(blocks[1].kind, BlockKind::Paragraph);
    }

    #[test]
    fn trailing_spaces_of_a_paragraph_are_a_plain_span() {
        let blocks = parse("abc \n");
        let spans: Vec<_> = blocks[0]
            .spans
            .iter()
            .map(|s| (s.range.clone(), s.flags))
            .collect();
        assert_eq!(spans, vec![(0..3, 0), (3..4, 0)]);
        let blocks = parse("a ~~word~~ \n");
        let last = blocks[0].spans.last().unwrap();
        assert_eq!((last.range.clone(), last.flags), (10..11, 0));
    }

    #[test]
    fn style_runs_give_the_delimiters() {
        let src = "x ***ab*** ~~c~~ `d` y";
        let runs: Vec<_> = style_runs(src, 0..src.len())
            .iter()
            .map(|r| (r.range.clone(), r.inner()))
            .collect();
        assert!(runs.contains(&(11..16, 13..14)), "{runs:?}");
        assert!(runs.contains(&(17..20, 18..19)), "{runs:?}");
        assert!(
            runs.iter().any(|(r, i)| *r == (2..10) && i.len() < 8),
            "{runs:?}"
        );
    }

    #[test]
    fn strike_and_nested_emphasis() {
        let src = "~~gone~~ and *it*\n";
        let blocks = parse(src);
        assert_eq!(blocks[0].spans[0].flags, flags::STRIKE);
        assert_eq!(blocks[0].spans[2].flags, flags::ITALIC);
    }
}
