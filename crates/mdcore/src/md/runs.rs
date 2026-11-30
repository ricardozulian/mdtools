//! Display runs of a block, without wrapping: the text a formatted view
//! shows for one block, split into styled runs that each map back to the
//! source. Pixel front ends feed these runs to their own text layout (which
//! wraps); the whitespace rules match the cell layout in [`super::layout`].

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::md::layout::SourceMap;
use crate::md::parse::{Block, BlockKind, Span, SpanText};

/// What a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunKind {
    /// Source text (Linear map).
    Text,
    /// Generated text: soft-break space, image placeholder (Anchor map).
    Synthetic,
    /// Hard line break inside the block; text is `"\n"` (Anchor map).
    Break,
}

/// One styled piece of display text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// Display text. For [`RunKind::Text`] it has exactly as many chars as
    /// the mapped source slice (tabs become spaces one for one).
    pub text: String,
    /// Inline formatting flags from [`crate::md::parse::flags`].
    pub flags: u8,
    /// Source mapping (absolute byte offsets).
    pub map: SourceMap,
    /// Kind of run.
    pub kind: RunKind,
}

fn sanitize(s: &str) -> String {
    if s.contains('\t') {
        s.replace('\t', " ")
    } else {
        s.to_string()
    }
}

/// Appends a Linear run, merging with a contiguous previous one of the same style.
fn push_linear(runs: &mut Vec<Run>, src: &str, range: Range<usize>, flags: u8) {
    if let Some(last) = runs.last_mut()
        && last.kind == RunKind::Text
        && last.flags == flags
        && matches!(&last.map, SourceMap::Linear(r) if r.end == range.start)
    {
        last.text.push_str(&sanitize(&src[range.clone()]));
        if let SourceMap::Linear(r) = &mut last.map {
            r.end = range.end;
        }
        return;
    }
    runs.push(Run {
        text: sanitize(&src[range.clone()]),
        flags,
        map: SourceMap::Linear(range),
        kind: RunKind::Text,
    });
}

/// Runs for flowing inline content (paragraphs, headings, table cells).
/// Whitespace collapses to one space mapped to its first grapheme; leading
/// whitespace is concealed, and trailing whitespace shows as one space.
pub fn flow_runs(src: &str, spans: &[Span], empty_at: usize) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut has_content = false;
    let mut pending: Option<(usize, usize, u8)> = None; // (start, len, flags)

    let flush_space = |runs: &mut Vec<Run>, pending: &mut Option<(usize, usize, u8)>| {
        if let Some((s, len, fl)) = pending.take() {
            push_linear(runs, src, s..s + len, fl);
        }
    };

    for span in spans {
        match &span.text {
            SpanText::Verbatim => {
                let text = &src[span.range.clone()];
                let mut chunk_start = 0;
                let mut is_ws: Option<bool> = None;
                let emit = |runs: &mut Vec<Run>,
                            pending: &mut Option<(usize, usize, u8)>,
                            has_content: &mut bool,
                            r: Range<usize>,
                            ws: bool| {
                    if ws {
                        if *has_content {
                            let head = src[r.clone()]
                                .graphemes(true)
                                .next()
                                .map(|g| g.len())
                                .unwrap_or(r.len());
                            *pending = Some((r.start, head, span.flags));
                        }
                    } else {
                        flush_space(runs, pending);
                        push_linear(runs, src, r, span.flags);
                        *has_content = true;
                    }
                };
                for (i, c) in text.char_indices() {
                    let ws = c.is_whitespace();
                    if is_ws != Some(ws) {
                        if let Some(prev) = is_ws
                            && chunk_start < i
                        {
                            let r = span.range.start + chunk_start..span.range.start + i;
                            emit(&mut runs, &mut pending, &mut has_content, r, prev);
                        }
                        chunk_start = i;
                        is_ws = Some(ws);
                    }
                }
                if let Some(prev) = is_ws
                    && chunk_start < text.len()
                {
                    let r = span.range.start + chunk_start..span.range.end;
                    emit(&mut runs, &mut pending, &mut has_content, r, prev);
                }
            }
            SpanText::Synthetic(text) => {
                flush_space(&mut runs, &mut pending);
                runs.push(Run {
                    text: text.to_string(),
                    flags: span.flags,
                    map: SourceMap::Anchor(span.range.start),
                    kind: RunKind::Synthetic,
                });
                has_content = true;
            }
            SpanText::LineBreak => {
                pending = None;
                runs.push(Run {
                    text: "\n".into(),
                    flags: 0,
                    map: SourceMap::Anchor(span.range.start),
                    kind: RunKind::Break,
                });
                has_content = false;
            }
        }
    }
    // a space typed at the end of the block shows, so the caret can sit
    // after it (the parse makes it a span: see `trailing_spaces`)
    flush_space(&mut runs, &mut pending);
    if runs.is_empty() {
        // empty block: a zero-width run gives the caret a place to sit
        runs.push(Run {
            text: String::new(),
            flags: 0,
            map: SourceMap::Linear(empty_at..empty_at),
            kind: RunKind::Text,
        });
    }
    runs
}

/// Runs for verbatim blocks (code, HTML, front matter): the source lines
/// joined by their real newlines, the closing newline dropped.
pub fn raw_runs(src: &str, block: &Block) -> Vec<Run> {
    let mut runs = Vec::new();
    let verbatim: Vec<&Span> = block
        .spans
        .iter()
        .filter(|s| s.text == SpanText::Verbatim)
        .collect();
    for (i, span) in verbatim.iter().enumerate() {
        let mut r = span.range.clone();
        if i + 1 == verbatim.len() && src[r.clone()].ends_with('\n') {
            r.end -= 1;
        }
        if r.start < r.end {
            push_linear(&mut runs, src, r, span.flags);
        }
    }
    if runs.is_empty() {
        let at = verbatim
            .first()
            .map(|s| s.range.start)
            .unwrap_or(block.range.start);
        runs.push(Run {
            text: String::new(),
            flags: 0,
            map: SourceMap::Linear(at..at),
            kind: RunKind::Text,
        });
    }
    runs
}

/// Display runs of `block`. Tables and rules have no runs (their cells and
/// lines are laid out separately; see [`flow_runs`] for cells).
pub fn block_runs(src: &str, block: &Block) -> Vec<Run> {
    match &block.kind {
        BlockKind::Paragraph | BlockKind::Heading(_) => {
            flow_runs(src, &block.spans, block.range.start)
        }
        BlockKind::CodeBlock | BlockKind::Html | BlockKind::Metadata => raw_runs(src, block),
        BlockKind::Table { .. } | BlockKind::Rule => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::layout::layout;
    use crate::md::parse::parse;

    fn texts(src: &str, b: &Block) -> String {
        block_runs(src, b).iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn conceals_syntax_and_collapses_spaces() {
        let src = "Some **bold**   text\n";
        let b = &parse(src)[0];
        assert_eq!(texts(src, b), "Some bold text");
        let runs = block_runs(src, b);
        // the collapsed space maps to its first source space only
        let space = runs
            .iter()
            .find(|r| matches!(&r.map, SourceMap::Linear(x) if &src[x.clone()] == " "))
            .unwrap();
        assert_eq!(space.text, " ");
    }

    #[test]
    fn text_runs_match_source_char_counts() {
        let src = "a\tb **é日** [link](u) `code`\n";
        for b in parse(src) {
            for r in block_runs(src, &b) {
                if let (RunKind::Text, SourceMap::Linear(range)) = (r.kind, &r.map) {
                    assert_eq!(r.text.chars().count(), src[range.clone()].chars().count());
                }
            }
        }
    }

    #[test]
    fn code_block_keeps_inner_newlines() {
        let src = "```\nlet x = 1;\nlet y = 2;\n```\n";
        let b = &parse(src)[0];
        assert_eq!(texts(src, b), "let x = 1;\nlet y = 2;");
    }

    #[test]
    fn soft_and_hard_breaks() {
        let src = "one\ntwo  \nthree\n";
        let b = &parse(src)[0];
        let runs = block_runs(src, b);
        assert!(
            runs.iter()
                .any(|r| r.kind == RunKind::Synthetic && r.text == " ")
        );
        assert!(runs.iter().any(|r| r.kind == RunKind::Break));
    }

    #[test]
    fn empty_list_item_has_an_empty_caret_run() {
        let src = "- a\n- \n";
        let blocks = parse(src);
        let runs = block_runs(src, &blocks[1]);
        assert_eq!(runs.len(), 1);
        assert!(matches!(runs[0].map, SourceMap::Linear(ref r) if r.is_empty()));
    }

    #[test]
    fn parity_with_the_cell_layout_text() {
        // with no wrapping, the Linear text of runs equals the Linear text
        // of the cell layout's segments, block by block
        let src = "# Title\n\nSome **bold** and *it* `code` [link](http://x) end\n\n- one\n- two  words\n\n> quote here\n";
        let blocks = parse(src);
        let l = layout(src, &blocks, 400);
        for (bi, b) in blocks.iter().enumerate() {
            let cells: String = l
                .lines
                .iter()
                .filter(|line| line.block == bi)
                .flat_map(|line| &line.segments)
                .filter(|s| matches!(s.source, SourceMap::Linear(_)))
                .map(|s| s.text.as_str())
                .collect();
            let runs: String = block_runs(src, b)
                .iter()
                .filter(|r| r.kind == RunKind::Text)
                .map(|r| r.text.as_str())
                .collect();
            assert_eq!(runs, cells, "block {bi}");
        }
    }
}
