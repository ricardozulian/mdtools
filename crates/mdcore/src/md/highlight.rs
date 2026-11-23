//! Markup-view syntax highlighting: one pass over the same pulldown-cmark
//! offset events used by the parser — no second grammar. Ranges include the
//! delimiter syntax (`**`, `#`, backticks) because the markup view shows it.

use std::ops::Range;

use pulldown_cmark::{Event, Parser, Tag};

use crate::md::parse::{Block, front_matter, options};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
/// Semantic source-highlight category.
pub enum Hl {
    /// Heading block and marker.
    Heading,
    /// Strong-emphasis range.
    Bold,
    /// Emphasis range.
    Italic,
    /// Strikethrough range.
    Strike,
    /// Inline code range.
    CodeSpan,
    /// Fenced or indented code block.
    CodeBlock,
    /// Link or image range.
    Link,
    /// Unordered, ordered, or task-list marker.
    ListMarker,
    /// Block-quote prefix.
    QuoteMarker,
    /// GFM table.
    Table,
    /// Horizontal rule.
    Rule,
    /// Raw HTML.
    Html,
    /// YAML front matter or metadata delimiter.
    Meta,
    /// YAML key prefix.
    YamlKey,
    /// YAML comment.
    YamlComment,
}

/// Highlight ranges in event order; apply sequentially so inner (later)
/// spans refine outer ones.
pub fn highlights(full: &str) -> Vec<(Range<usize>, Hl)> {
    highlights_range(full, 0..full.len())
}

/// The byte range to highlight for a view of `start..end`: widened to the
/// nearest safe block boundaries (top-level blocks that follow a blank
/// line, see [`crate::md::model`]), so [`highlights_range`] over it gives
/// the same result as a whole-document pass. `blocks` must describe `full`.
pub fn safe_window(full: &str, blocks: &[Block], start: usize, end: usize) -> Range<usize> {
    let safe = |b: &Block| {
        b.quote_depth == 0
            && b.list.is_none()
            && (b.range.start == 0 || full[..b.range.start].ends_with("\n\n"))
    };
    let bi = blocks.partition_point(|b| b.range.start <= start);
    let start = blocks[..bi]
        .iter()
        .rev()
        .find(|b| safe(b))
        .map_or(0, |b| b.range.start);
    let bj = blocks.partition_point(|b| b.range.start <= end);
    let end = blocks[bj..]
        .iter()
        .find(|b| safe(b))
        .map_or(full.len(), |b| b.range.start);
    start..end
}

/// Highlights of `full[range]` parsed on its own (offsets into `full`).
/// Exact when `range` starts and ends at safe block boundaries (see
/// [`crate::md::model`]); front matter counts only when `range` starts at 0.
pub fn highlights_range(full: &str, range: Range<usize>) -> Vec<(Range<usize>, Hl)> {
    let mut out = Vec::new();
    let mut base = range.start;
    // front matter (document start only), then the body parsed on its own
    if range.start == 0
        && let Some((block, _)) = front_matter(&full[..range.end])
    {
        out.push((block.clone(), Hl::Meta));
        out.extend(crate::md::yaml::yaml_highlights(full, block.clone()));
        base = block.end;
    }
    let src = &full[base..range.end];
    let shift = |r: Range<usize>| r.start + base..r.end + base;
    let start = out.len();
    for (event, range) in Parser::new_ext(src, options()).into_offset_iter() {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { .. } => out.push((range, Hl::Heading)),
                Tag::Strong => out.push((range, Hl::Bold)),
                Tag::Emphasis => out.push((range, Hl::Italic)),
                Tag::Strikethrough => out.push((range, Hl::Strike)),
                Tag::CodeBlock(_) => out.push((range, Hl::CodeBlock)),
                Tag::Link { .. } | Tag::Image { .. } => out.push((range, Hl::Link)),
                Tag::Table(_) => out.push((range, Hl::Table)),
                Tag::MetadataBlock(_) => {
                    // flat meta base, then per-line YAML detail on top
                    out.push((range.clone(), Hl::Meta));
                    out.extend(crate::md::yaml::yaml_highlights(src, range));
                }
                Tag::HtmlBlock => out.push((range, Hl::Html)),
                Tag::Item => {
                    // just the literal marker ("- ", "12. "), not the content
                    let s = &src[range.clone()];
                    let end = s
                        .char_indices()
                        .find(|(_, c)| c.is_whitespace())
                        .map(|(i, _)| i)
                        .unwrap_or(s.len());
                    out.push((range.start..range.start + end, Hl::ListMarker));
                }
                Tag::BlockQuote(_) => {
                    // each line's leading '>' run inside the quote
                    let mut pos = range.start;
                    let text = &src[range.clone()];
                    for line in text.split_inclusive('\n') {
                        let trimmed = line.trim_start_matches([' ', '>']);
                        let lead = line.len() - trimmed.len();
                        if lead > 0 && line[..lead].contains('>') {
                            out.push((pos..pos + lead, Hl::QuoteMarker));
                        }
                        pos += line.len();
                    }
                }
                _ => {}
            },
            Event::Code(_) => out.push((range, Hl::CodeSpan)),
            Event::Rule => out.push((range, Hl::Rule)),
            Event::Html(_) | Event::InlineHtml(_) => out.push((range, Hl::Html)),
            Event::TaskListMarker(_) => out.push((range, Hl::ListMarker)),
            _ => {}
        }
    }
    for (r, _) in &mut out[start..] {
        *r = shift(r.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(hls: &[(Range<usize>, Hl)], kind: Hl) -> Vec<Range<usize>> {
        hls.iter()
            .filter(|(_, k)| *k == kind)
            .map(|(r, _)| r.clone())
            .collect()
    }

    #[test]
    fn ranges_cover_syntax() {
        let src = "# Head\n\nsome **bold** and `code`\n\n- item\n";
        let hls = highlights(src);
        let heading = find(&hls, Hl::Heading);
        assert_eq!(&src[heading[0].clone()], "# Head\n");
        let bold = find(&hls, Hl::Bold);
        assert_eq!(&src[bold[0].clone()], "**bold**");
        let code = find(&hls, Hl::CodeSpan);
        assert_eq!(&src[code[0].clone()], "`code`");
        let marker = find(&hls, Hl::ListMarker);
        assert_eq!(&src[marker[0].clone()], "-");
    }

    #[test]
    fn quote_markers_per_line() {
        let src = "> one\n> two\n";
        let hls = highlights(src);
        let quotes = find(&hls, Hl::QuoteMarker);
        assert_eq!(quotes.len(), 2);
        assert_eq!(&src[quotes[0].clone()], "> ");
    }
}
