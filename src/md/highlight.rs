//! Markup-view syntax highlighting: one pass over the same pulldown-cmark
//! offset events used by the parser — no second grammar. Ranges include the
//! delimiter syntax (`**`, `#`, backticks) because the markup view shows it.

use std::ops::Range;

use pulldown_cmark::{Event, Parser, Tag};

use crate::md::parse::options;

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
pub fn highlights(src: &str) -> Vec<(Range<usize>, Hl)> {
    let mut out = Vec::new();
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
