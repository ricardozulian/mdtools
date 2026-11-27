//! Copy semantics. A copy produces a [`Clip`] with three forms of the
//! selection:
//!
//! - `plain` goes to the OS clipboard: what the view shows (clean display
//!   text in the formatted view, the source in the markup view). A code
//!   block copy has no fences and no final newline, so a shell does not run
//!   it on paste.
//! - `markdown` is what a paste into the same editor inserts, so the
//!   formatting survives a copy and paste inside the app.
//! - `html` is the rendered selection for rich-text targets (formatted
//!   view only).

use std::ops::Range;

use super::{Editor, ViewMode};
use crate::md::parse::{self, Block, BlockKind, Span, SpanText, flags};

/// The three forms of a copied selection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clip {
    /// Text for the OS clipboard, as the view shows it.
    pub plain: String,
    /// Markdown that a paste into the same editor inserts.
    pub markdown: String,
    /// Rendered HTML for rich-text targets; `None` in the markup view.
    pub html: Option<String>,
}

impl Clip {
    /// A clip whose three forms are the same text (markup view).
    pub fn text(text: String) -> Self {
        Clip {
            markdown: text.clone(),
            plain: text,
            html: None,
        }
    }
}

impl Editor {
    /// The plain text of the selection as the user sees it: raw source in
    /// the markup view, clean display text in the formatted view.
    pub fn selection_text(&mut self, sel: &Range<usize>) -> String {
        match self.view {
            ViewMode::Markup => self.buffer.text()[sel.clone()].to_string(),
            ViewMode::Formatted => self.clean_text(sel),
        }
    }

    /// The clipboard forms of the selection for the active view.
    pub fn selection_clip(&mut self, sel: &Range<usize>) -> Clip {
        if self.view == ViewMode::Markup {
            return Clip::text(self.buffer.text()[sel.clone()].to_string());
        }
        let blocks = self.blocks();
        let src = self.buffer.text();
        let plain = clean_of(src, &blocks, sel);
        match markdown_of(src, &blocks, sel, &plain) {
            Markdown::Source(md) => Clip {
                html: Some(html_of(&md)),
                markdown: md,
                plain,
            },
            Markdown::CodeFragment => Clip {
                html: Some(html_of(&fenced("", &plain))),
                markdown: plain.clone(),
                plain,
            },
            Markdown::None => Clip::text(plain),
        }
    }

    /// Clean display text of `sel`: concealed syntax removed, list markers
    /// and checkboxes as shown, selected table cells tab-separated.
    pub fn clean_text(&mut self, sel: &Range<usize>) -> String {
        let blocks = self.blocks();
        clean_of(self.buffer.text(), &blocks, sel)
    }

    /// The clip of a whole code block: the code without fences or final
    /// newline, and the fenced block for a paste into the editor.
    pub(super) fn code_block_clip(&self, block: &Block) -> Clip {
        let src = self.buffer.text();
        let mut code = String::new();
        for span in &block.spans {
            if span.text == SpanText::Verbatim {
                code.push_str(&src[span.range.clone()]);
            }
        }
        let info = open_fence_line(src, block)
            .map(|l| l.trim().trim_start_matches(['`', '~']).trim().to_string())
            .unwrap_or_default();
        let markdown = fenced(&info, &code);
        let plain = code.strip_suffix('\n').unwrap_or(&code).to_string();
        Clip {
            html: Some(html_of(&markdown)),
            markdown,
            plain,
        }
    }
}

fn touches(b: &Block, sel: &Range<usize>) -> bool {
    b.range.start < sel.end && sel.start < b.range.end
}

/// Clean display text of `sel` over the given blocks of `src`.
pub(crate) fn clean_of(src: &str, blocks: &[Block], sel: &Range<usize>) -> String {
    let mut out = String::new();
    let mut first = true;
    let mut last_raw = false;
    for b in blocks.iter().filter(|b| touches(b, sel)) {
        if !first {
            out.push('\n');
        }
        first = false;
        last_raw = matches!(
            b.kind,
            BlockKind::CodeBlock | BlockKind::Html | BlockKind::Metadata
        );
        if let Some(l) = &b.list
            && l.first
            && sel.start <= b.range.start
        {
            out.push_str(&l.display_marker());
        }
        if let BlockKind::Table { head, rows, .. } = &b.kind {
            // only the selected portion of each cell; unselected cells
            // and rows drop out entirely — copy what you see selected
            let cell_in_sel = |cell: &[Span]| -> String {
                let mut text = String::new();
                for span in cell {
                    match &span.text {
                        SpanText::Verbatim => {
                            let s0 = span.range.start.max(sel.start);
                            let e0 = span.range.end.min(sel.end);
                            if s0 < e0 {
                                text.push_str(&src[s0..e0]);
                            }
                        }
                        SpanText::Synthetic(t) => {
                            if sel.contains(&span.range.start) {
                                text.push_str(t);
                            }
                        }
                        SpanText::LineBreak => {}
                    }
                }
                text
            };
            let mut lines: Vec<String> = Vec::new();
            for row in std::iter::once(head).chain(rows.iter()) {
                let cells: Vec<String> = row
                    .iter()
                    .map(|c| cell_in_sel(c))
                    .filter(|c| !c.is_empty())
                    .collect();
                if !cells.is_empty() {
                    lines.push(cells.join("\t"));
                }
            }
            out.push_str(&lines.join("\n"));
            continue;
        }
        for span in &b.spans {
            match &span.text {
                SpanText::Verbatim => {
                    let start = span.range.start.max(sel.start);
                    let end = span.range.end.min(sel.end);
                    if start < end {
                        out.push_str(&src[start..end]);
                    }
                }
                SpanText::Synthetic(s) => {
                    if sel.contains(&span.range.start) {
                        out.push_str(s);
                    }
                }
                SpanText::LineBreak => {
                    if sel.contains(&span.range.start) {
                        out.push('\n');
                    }
                }
            }
        }
    }
    // a copied command must not end with Enter: a shell without bracketed
    // paste would run it at once
    if last_raw && out.ends_with('\n') {
        out.pop();
    }
    out
}

/// The Markdown form of a formatted-view selection.
enum Markdown {
    /// Balanced Markdown source.
    Source(String),
    /// The selection is a part of one code block: the code itself.
    CodeFragment,
    /// No faithful Markdown; a paste uses the plain text.
    None,
}

/// The source offset of the first visible character of `b`.
fn visible_start(b: &Block) -> usize {
    b.spans.first().map_or(b.range.start, |s| s.range.start)
}

/// The source offset after the last visible character of `b`.
fn visible_end(src: &str, b: &Block) -> usize {
    match b.spans.last() {
        Some(s) if s.text == SpanText::Verbatim && src[s.range.clone()].ends_with('\n') => {
            s.range.end - 1
        }
        Some(s) => s.range.end,
        None => b.range.end,
    }
}

/// The start of the source line of `b`, when only container syntax (indent,
/// quote marks, list marker) comes before the block on that line.
fn line_start(src: &str, b: &Block) -> usize {
    let ls = src[..b.range.start].rfind('\n').map_or(0, |i| i + 1);
    let prefix_only = src[ls..b.range.start]
        .chars()
        .all(|c| " \t>-*+.)[]xX".contains(c) || c.is_ascii_digit());
    if prefix_only { ls } else { b.range.start }
}

/// The opening fence line of a fenced code block, with its newline.
fn open_fence_line<'a>(src: &'a str, b: &Block) -> Option<&'a str> {
    let rest = &src[b.range.start..b.range.end];
    let line = &rest[..rest.find('\n').map_or(rest.len(), |i| i + 1)];
    let t = line.trim_start();
    (t.starts_with("```") || t.starts_with("~~~")).then_some(line)
}

/// Opening delimiters for the inline flags `f`, outermost first.
fn openers(f: u8) -> String {
    let mut s = String::new();
    for (flag, d) in [
        (flags::STRIKE, "~~"),
        (flags::BOLD, "**"),
        (flags::ITALIC, "*"),
        (flags::CODE, "`"),
    ] {
        if f & flag != 0 {
            s.push_str(d);
        }
    }
    s
}

/// Closing delimiters for inline flags, innermost first.
fn closers(f: u8) -> String {
    openers(f).chars().rev().collect()
}

/// Balanced Markdown for `sel`: whole blocks keep their syntax (heading
/// marks, list markers, fences); an edge inside inline formatting gets the
/// missing delimiters. An edge in concealed syntax (between a word and its
/// delimiters) tries the edge as it is, then the nearest visible text. The
/// first result that shows the same clean text as `plain` wins; without
/// one there is no faithful Markdown.
fn markdown_of(src: &str, blocks: &[Block], sel: &Range<usize>, plain: &str) -> Markdown {
    let hits: Vec<&Block> = blocks.iter().filter(|b| touches(b, sel)).collect();
    let (Some(&first), Some(&last)) = (hits.first(), hits.last()) else {
        return Markdown::Source(src[sel.clone()].to_string());
    };
    let multi = hits.len() > 1;
    let whole_start = sel.start <= visible_start(first);
    let whole_end = sel.end >= visible_end(src, last);

    // a part of one code block is code, not Markdown
    if !multi && first.kind == BlockKind::CodeBlock && !(whole_start && whole_end) {
        return Markdown::CodeFragment;
    }

    // (offset, text to put before the slice)
    let mut starts: Vec<(usize, String)> = Vec::new();
    let start = sel.start;
    if whole_start {
        starts.push((start.min(line_start(src, first)), String::new()));
    } else {
        match first.kind {
            BlockKind::CodeBlock => {
                if let Some(line) = open_fence_line(src, first) {
                    starts.push((start, line.trim_start().to_string()));
                }
            }
            BlockKind::Paragraph | BlockKind::Heading(_) => {
                match first
                    .spans
                    .iter()
                    .find(|s| s.range.start <= start && start < s.range.end)
                {
                    Some(s) => {
                        let o = openers(s.flags);
                        if s.flags & flags::LINK == 0 {
                            starts.push((start, o));
                        } else {
                            // inside a link text: open the link again
                            starts.push((start, format!("[{o}")));
                            starts.push((start, format!("{o}[")));
                        }
                    }
                    None => {
                        starts.push((start, String::new()));
                        if let Some(n) = first.spans.iter().find(|s| s.range.start > start)
                            && n.flags & flags::LINK == 0
                        {
                            starts.push((n.range.start, openers(n.flags)));
                        }
                        // nothing visible left in this block: start at the next
                        if multi {
                            starts.push((line_start(src, hits[1]), String::new()));
                        }
                    }
                }
            }
            BlockKind::Html if !multi => starts.push((start, String::new())),
            _ => {}
        }
    }

    // (offset, text to put after the slice)
    let mut ends: Vec<(usize, String)> = Vec::new();
    let end = sel.end;
    if whole_end {
        let mut e = end.max(last.range.end);
        while e > end && src[..e].ends_with('\n') {
            e -= 1;
        }
        ends.push((e, String::new()));
    } else {
        match last.kind {
            BlockKind::CodeBlock => {
                if let Some(line) = open_fence_line(src, last) {
                    let t = line.trim_start();
                    let ch = t.as_bytes()[0] as char;
                    let fence: String = t.chars().take_while(|&c| c == ch).collect();
                    let nl = if src[..end].ends_with('\n') { "" } else { "\n" };
                    ends.push((end, format!("{nl}{fence}")));
                }
            }
            BlockKind::Paragraph | BlockKind::Heading(_) => {
                match last
                    .spans
                    .iter()
                    .find(|s| s.range.start < end && end <= s.range.end)
                {
                    Some(s) => {
                        let c = closers(s.flags);
                        if s.flags & flags::LINK == 0 {
                            ends.push((end, c));
                        } else if let Some(tail) = link_tail(src, s.range.end, last.range.end) {
                            // inside or at the end of a link text: close the link
                            ends.push((end, format!("{c}{tail}")));
                            ends.push((end, format!("{tail}{c}")));
                        }
                    }
                    None => {
                        ends.push((end, String::new()));
                        if let Some(p) = last.spans.iter().rev().find(|s| s.range.end < end)
                            && p.flags & flags::LINK == 0
                        {
                            ends.push((p.range.end, closers(p.flags)));
                        }
                        // nothing visible yet in this block: end at the previous
                        if multi {
                            let mut e = hits[hits.len() - 2].range.end;
                            while src[..e].ends_with('\n') {
                                e -= 1;
                            }
                            ends.push((e, String::new()));
                        }
                    }
                }
            }
            BlockKind::Html if !multi => ends.push((end, String::new())),
            _ => {}
        }
    }

    // Markdown drops the spaces at block edges, so compare the words only:
    // the check is about balanced syntax, the spaces come from the source
    let want = words(plain);
    for (s, prefix) in &starts {
        for (e, suffix) in &ends {
            if s >= e {
                continue;
            }
            let md = format!("{prefix}{}{suffix}", &src[*s..*e]);
            let blocks = parse::parse(&md);
            if words(&clean_of(&md, &blocks, &(0..md.len()))) == want {
                return Markdown::Source(md);
            }
        }
    }
    Markdown::None
}

/// The link syntax after a link text that ends at `from`: `](dest)`,
/// `][ref]` or `]`, before `limit`. Only emphasis delimiters can come
/// between the text and the `]`.
fn link_tail(src: &str, from: usize, limit: usize) -> Option<&str> {
    let limit = limit.min(src.len());
    let open = from + src.get(from..limit)?.find(']')?;
    if !src[from..open]
        .chars()
        .all(|c| matches!(c, '*' | '_' | '~' | '`'))
    {
        return None;
    }
    let b = src.as_bytes();
    let mut i = open + 1;
    match b.get(i) {
        Some(b'(') => {
            let mut depth = 0usize;
            while i < limit {
                match b[i] {
                    b'\\' => i += 1,
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(&src[open..=i]);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            None
        }
        Some(b'[') => src[i..limit].find(']').map(|j| &src[open..i + j + 1]),
        _ => Some(&src[open..i]),
    }
}

fn words(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

/// A fenced code block around `code`, with a fence longer than any
/// backtick run inside it.
fn fenced(info: &str, code: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in code.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat((longest + 1).max(3));
    let nl = if code.is_empty() || code.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{fence}{info}\n{code}{nl}{fence}")
}

/// Markdown rendered as an HTML fragment.
pub fn html_of(md: &str) -> String {
    let mut out = String::new();
    pulldown_cmark::html::push_html(
        &mut out,
        pulldown_cmark::Parser::new_ext(md, parse::options()),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::EditCmd;
    use crate::geometry::cells::CellView;

    fn fmt(src: &str) -> (Editor, CellView) {
        let mut ed = Editor::from_text(src);
        ed.view = ViewMode::Formatted;
        let mut v = CellView::new();
        v.width = 80;
        v.page_rows = 10;
        (ed, v)
    }

    fn copy(src: &str, sel: Range<usize>) -> Clip {
        let (mut ed, mut v) = fmt(src);
        ed.anchor = Some(sel.start);
        ed.cursor = sel.end;
        ed.exec(EditCmd::Copy, &mut v).clipboard.expect("a clip")
    }

    #[test]
    fn whole_code_block_copies_code_without_fences_or_final_newline() {
        let src = "Run this:\n\n```sh\nls -la\n```\n";
        let start = src.find("ls").unwrap();
        let end = start + "ls -la".len();
        let clip = copy(src, start..end);
        assert_eq!(clip.plain, "ls -la");
        assert_eq!(clip.markdown, "```sh\nls -la\n```");
        assert!(
            clip.html
                .unwrap()
                .contains("<pre><code class=\"language-sh\">ls -la")
        );
    }

    #[test]
    fn selection_across_paragraph_and_code_ends_without_newline() {
        let src = "Run this:\n\n```\nls\n```\n";
        let clip = copy(src, 0..src.find("ls").unwrap() + 2);
        assert_eq!(clip.plain, "Run this:\nls");
        assert_eq!(clip.markdown, "Run this:\n\n```\nls\n```");
    }

    #[test]
    fn part_of_a_code_line_is_code() {
        let src = "```\nls -la *.md\n```\n";
        let start = src.find("-la").unwrap();
        let clip = copy(src, start..start + 3);
        assert_eq!(clip.plain, "-la");
        assert_eq!(clip.markdown, "-la");
        assert!(clip.html.unwrap().starts_with("<pre><code>-la"));
    }

    #[test]
    fn edges_inside_bold_get_their_delimiters() {
        let src = "a **bold** b\n";
        let o = src.find("ol").unwrap();
        let clip = copy(src, o..o + 2);
        assert_eq!(clip.plain, "ol");
        assert_eq!(clip.markdown, "**ol**");
        assert!(clip.html.unwrap().contains("<strong>ol</strong>"));

        let clip = copy(src, o..src.len() - 1);
        assert_eq!(clip.plain, "old b");
        assert_eq!(clip.markdown, "**old** b");
    }

    #[test]
    fn whole_blocks_keep_heading_and_list_syntax() {
        let src = "# Title\n\n- one\n- **two**\n";
        let clip = copy(src, 2..src.len() - 1);
        assert_eq!(clip.plain, "Title\n• one\n• two");
        assert_eq!(clip.markdown, "# Title\n\n- one\n- **two**");
    }

    #[test]
    fn part_of_a_link_keeps_the_link() {
        let src = "see [the docs](http://x.y) now\n";
        let o = src.find("docs").unwrap();
        let clip = copy(src, o..o + 4);
        assert_eq!(clip.plain, "docs");
        assert_eq!(clip.markdown, "[docs](http://x.y)");
        assert!(
            clip.html
                .unwrap()
                .contains("<a href=\"http://x.y\">docs</a>")
        );

        let clip = copy(src, o..src.len() - 1);
        assert_eq!(clip.markdown, "[docs](http://x.y) now");
    }

    /// The Omarchy case: a selection that stops after the link text,
    /// before the full stop.
    #[test]
    fn a_selection_that_ends_after_a_link_text_keeps_all_formatting() {
        let src = "Some **bold** and a [link](https://example.com).\n";
        let clip = copy(src, 0..src.find("](").unwrap());
        assert_eq!(clip.plain, "Some bold and a link");
        assert_eq!(
            clip.markdown,
            "Some **bold** and a [link](https://example.com)"
        );
        assert!(clip.html.is_some());

        let src = "a **[bold link](u)** b\n";
        let o = src.find("link").unwrap();
        assert_eq!(copy(src, o..o + 4).markdown, "[**link**](u)");
        let src = "a [**bold link**](u) b\n";
        let o = src.find("link").unwrap();
        assert_eq!(copy(src, 2..o + 4).markdown, "[**bold link**](u)");
    }

    #[test]
    fn markup_view_copies_the_source_without_html() {
        let src = "a **bold** b\n";
        let (mut ed, mut v) = fmt(src);
        ed.view = ViewMode::Markup;
        ed.anchor = Some(0);
        ed.cursor = src.len() - 1;
        let clip = ed.exec(EditCmd::Copy, &mut v).clipboard.unwrap();
        assert_eq!(clip, Clip::text("a **bold** b".into()));
    }

    #[test]
    fn paste_of_own_copy_inserts_markdown_other_text_as_is() {
        let src = "a **bold** b\n\n";
        let (mut ed, mut v) = fmt(src);
        let o = src.find("bold").unwrap();
        ed.anchor = Some(o);
        ed.cursor = o + 4;
        let clip = ed.exec(EditCmd::Copy, &mut v).clipboard.unwrap();
        assert_eq!(clip.plain, "bold");
        ed.view = ViewMode::Markup;
        ed.anchor = None;
        ed.cursor = src.len();
        ed.exec(EditCmd::Paste("bold".into()), &mut v);
        assert_eq!(ed.buffer.text(), "a **bold** b\n\n**bold**");
        ed.exec(EditCmd::Paste(" x*y".into()), &mut v);
        assert_eq!(ed.buffer.text(), "a **bold** b\n\n**bold** x*y");
    }

    #[test]
    fn paste_of_own_copy_into_code_stays_plain() {
        let src = "a **bold** b\n\n```\n\n```\n";
        let (mut ed, mut v) = fmt(src);
        ed.view = ViewMode::Markup;
        let o = src.find("**bold**").unwrap();
        ed.anchor = Some(o);
        ed.cursor = o + 8;
        ed.view = ViewMode::Formatted;
        ed.exec(EditCmd::Copy, &mut v);
        ed.view = ViewMode::Markup;
        ed.anchor = None;
        ed.cursor = src.find("```\n").unwrap() + 4;
        ed.exec(EditCmd::Paste("bold".into()), &mut v);
        assert_eq!(ed.buffer.text(), "a **bold** b\n\n```\nbold\n```\n");
    }

    fn paste_html(src: &str, at: usize, text: &str, html: &str) -> String {
        let (mut ed, mut v) = fmt(src);
        ed.view = ViewMode::Markup;
        ed.cursor = at;
        let cmd = EditCmd::PasteHtml {
            text: text.into(),
            html: html.into(),
        };
        ed.exec(cmd, &mut v);
        ed.buffer.text().to_string()
    }

    #[test]
    fn pasted_html_with_structure_comes_in_as_markdown() {
        let html = "<h1>Title</h1><p>some <b>bold</b></p>";
        assert_eq!(
            paste_html("x\n\n", 3, "Title\nsome bold", html),
            "x\n\n# Title\n\nsome **bold**"
        );
        // in the middle of a line: blank lines keep the blocks apart
        assert_eq!(
            paste_html("ab\n", 1, "Title\nsome bold", html),
            "a\n\n# Title\n\nsome **bold**\n\nb\n"
        );
        // one inline piece stays inline
        assert_eq!(paste_html("ab\n", 1, "bold", "<b>bold</b>"), "a**bold**b\n");
    }

    #[test]
    fn pasted_html_without_structure_is_the_plain_text() {
        let html = r#"<div style="white-space:pre"><span style="color:red">ls *.md</span></div>"#;
        assert_eq!(paste_html("\n", 0, "ls *.md", html), "ls *.md\n");
    }

    #[test]
    fn paste_into_code_and_plain_paste_take_the_text() {
        let src = "```\n\n```\n";
        assert_eq!(
            paste_html(src, 4, "bold", "<b>bold</b>"),
            "```\nbold\n```\n"
        );

        let (mut ed, mut v) = fmt("a **b** c\n\n");
        ed.anchor = Some(4);
        ed.cursor = 5;
        ed.exec(EditCmd::Copy, &mut v); // plain "b", Markdown "**b**"
        ed.view = ViewMode::Markup;
        ed.anchor = None;
        ed.cursor = ed.buffer.len();
        ed.exec(EditCmd::PastePlain("b".into()), &mut v);
        assert_eq!(ed.buffer.text(), "a **b** c\n\nb");
    }

    #[test]
    fn copy_code_block_at_the_caret() {
        let src = "text\n\n```bash\necho hi\necho there\n```\n";
        let (mut ed, mut v) = fmt(src);
        ed.cursor = src.find("there").unwrap();
        let clip = ed.exec(EditCmd::CopyCodeBlock, &mut v).clipboard.unwrap();
        assert_eq!(clip.plain, "echo hi\necho there");
        assert_eq!(clip.markdown, "```bash\necho hi\necho there\n```");
        assert!(clip.html.unwrap().contains("language-bash"));

        ed.cursor = 1;
        let out = ed.exec(EditCmd::CopyCodeBlock, &mut v);
        assert_eq!(out.clipboard, None);
        assert_eq!(out.notice, Some(crate::editor::Notice::NotInCodeBlock));
    }

    #[test]
    fn indented_top_level_item_shows_its_bullet() {
        let src = "text\n\n  - item\n";
        let (mut ed, _) = fmt(src);
        assert_eq!(ed.clean_text(&(6..src.len())), "• item");
    }

    #[test]
    fn code_with_backticks_gets_a_longer_fence() {
        assert_eq!(fenced("", "a ``` b\n"), "````\na ``` b\n````");
    }

    #[test]
    fn html_of_renders_markdown() {
        assert!(html_of("**x**").contains("<strong>x</strong>"));
    }

    /// Every selection between visible positions gives Markdown that shows
    /// the same clean text, or no Markdown at all.
    #[test]
    fn fuzz_markdown_shows_the_same_clean_text() {
        let src = "# Head *it* here\n\n\
                   Text with **bold**, *italic*, ~~gone~~ and `code` and a \
                   [link](http://a.b) end.\nSecond line.\n\n\
                   - item one\n- item **two**\n  - nested `x`\n\n\
                   > quoted **q**\n> more\n\n\
                   ```sh\nls -la\necho `date`\n```\n\n\
                   | a | b |\n|---|---|\n| 1 | **2** |\n\n\
                   ***bi*** tail\n";
        let blocks = parse::parse(src);
        let mut stops: Vec<usize> = Vec::new();
        for b in &blocks {
            stops.push(b.range.start);
            for s in &b.spans {
                if s.text == SpanText::Verbatim {
                    stops.extend(s.range.clone());
                    stops.push(s.range.end);
                }
            }
        }
        stops.sort_unstable();
        stops.dedup();
        let mut seed = 0x2545_f491_u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut fallbacks = 0;
        for _ in 0..4000 {
            let a = stops[next(stops.len())];
            let b = stops[next(stops.len())];
            if a == b {
                continue;
            }
            let sel = a.min(b)..a.max(b);
            let plain = clean_of(src, &blocks, &sel);
            match markdown_of(src, &blocks, &sel, &plain) {
                Markdown::Source(md) => {
                    let again = clean_of(&md, &parse::parse(&md), &(0..md.len()));
                    assert_eq!(words(&again), words(&plain), "sel {sel:?} -> md {md:?}");
                }
                Markdown::CodeFragment => {}
                Markdown::None => {
                    fallbacks += 1;
                }
            }
        }
        // the rest: parts of the link, or selections of syntax only
        assert!(fallbacks < 300, "{fallbacks} plain-text fallbacks");
    }
}
