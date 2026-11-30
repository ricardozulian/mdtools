//! Editing rules of the formatted (word-processor) view: concealed syntax,
//! list and quote continuation, marker removal and read-only regions.

use std::ops::Range;

use super::{Editor, Notice, ViewMode};
use crate::geometry::Geometry;
use crate::md::parse::{Block, BlockKind, StyleRun, style_runs};

/// `at` moved past the closing delimiters that start at `at` (the caret
/// at the end of a styled word is inside them).
fn past_closers(runs: &[StyleRun], mut at: usize) -> usize {
    while let Some(r) = runs.iter().find(|r| r.inner().end == at) {
        at = r.range.end;
    }
    at
}

/// `at` moved before the opening delimiters that end at `at`.
fn before_openers(runs: &[StyleRun], mut at: usize) -> usize {
    while let Some(r) = runs.iter().find(|r| r.inner().start == at) {
        at = r.range.start;
    }
    at
}

impl Editor {
    /// Last block whose range contains `off` (inclusive end).
    pub(super) fn block_containing(&self, off: usize) -> Option<&Block> {
        self.cur
            .iter()
            .rev()
            .find(|b| b.range.start <= off && off <= b.range.end)
    }

    /// Kind info for the block containing `off`: (read_only, is_code).
    pub(super) fn fmt_block_kind(&self, off: usize) -> (bool, bool) {
        match self.block_containing(off).map(|b| &b.kind) {
            Some(BlockKind::Table { .. }) | Some(BlockKind::Html) => (true, false),
            Some(BlockKind::CodeBlock) => (false, true),
            _ => (false, false),
        }
    }

    /// False when `sel` touches a table or HTML block.
    pub(super) fn fmt_sel_editable(&self, sel: &Range<usize>) -> bool {
        !self.cur.iter().any(|b| {
            b.range.start < sel.end
                && sel.start < b.range.end
                && matches!(b.kind, BlockKind::Table { .. } | BlockKind::Html)
        })
    }

    /// True when a formatted-view read-only region blocks editing here;
    /// also canonicalizes the caret in the formatted view.
    pub(super) fn fmt_edit_blocked(&mut self, geo: &mut dyn Geometry) -> bool {
        if self.view != ViewMode::Formatted {
            return false;
        }
        match self.sel_range() {
            Some(sel) => {
                if !self.fmt_sel_editable(&sel) {
                    self.notice = Some(Notice::ReadOnlyHere);
                    return true;
                }
            }
            None => {
                let at = geo.snap(&self.buffer, self.cursor);
                let (read_only, _) = self.fmt_block_kind(at);
                if read_only {
                    self.notice = Some(Notice::ReadOnlyHere);
                    return true;
                }
                self.cursor = at;
            }
        }
        false
    }

    /// The inline styles of the paragraph or heading around `at`.
    fn style_runs_at(&self, at: usize) -> Vec<StyleRun> {
        let Some(b) = self.block_containing(at) else {
            return Vec::new();
        };
        if !matches!(b.kind, BlockKind::Paragraph | BlockKind::Heading(_)) {
            return Vec::new();
        }
        let start = self.buffer.line_start(self.buffer.line_of(b.range.start));
        style_runs(self.buffer.text(), start..b.range.end)
    }

    /// True when a delimiter character is at `at`: only then can the
    /// caret be at the edge of a styled word.
    fn delimiter_at(&self, at: usize) -> bool {
        matches!(
            self.buffer.text().as_bytes().get(at),
            Some(b'*' | b'_' | b'~' | b'`')
        )
    }

    /// The edit for a paragraph break `insertion` at `at`. At the edge
    /// of a styled word, the break goes outside the word. Inside it, the
    /// styles close before the break and open again after it. Spaces
    /// next to the break go: a delimiter next to a space is not one.
    fn split_styles(&self, at: usize, insertion: String) -> (Range<usize>, String) {
        let src = self.buffer.text();
        let runs = if self.has_delimiters(at) {
            self.style_runs_at(at)
        } else {
            Vec::new()
        };
        let at = before_openers(&runs, past_closers(&runs, at));
        let mut open: Vec<&StyleRun> = runs
            .iter()
            .filter(|r| r.inner().start < at && at < r.inner().end)
            .collect();
        if open.is_empty() {
            return (at..at, insertion);
        }
        open.sort_by_key(|r| (r.range.start, std::cmp::Reverse(r.range.end)));
        let before = at - src[..at].trim_end_matches([' ', '\t']).len();
        let after = src[at..].len() - src[at..].trim_start_matches([' ', '\t']).len();
        let closers: String = open
            .iter()
            .rev()
            .map(|r| &src[r.inner().end..r.range.end])
            .collect();
        let openers: String = open
            .iter()
            .map(|r| &src[r.range.start..r.inner().start])
            .collect();
        (
            at - before..at + after,
            format!("{closers}{insertion}{openers}"),
        )
    }

    /// True when the block around `at` has a delimiter character (a
    /// quick test before the parse of its styles).
    fn has_delimiters(&self, at: usize) -> bool {
        self.block_containing(at)
            .is_some_and(|b| self.buffer.text()[b.range.clone()].contains(['*', '_', '~', '`']))
    }

    /// Replace the selection if it is editable; returns true when handled.
    fn fmt_replace_selection(&mut self, text: &str) -> bool {
        let Some(sel) = self.sel_range() else {
            return false;
        };
        if self.fmt_sel_editable(&sel) {
            self.history.break_group();
            self.apply_edit(sel, text);
        } else {
            self.notice = Some(Notice::ReadOnlyHere);
        }
        true
    }

    pub(super) fn formatted_insert(&mut self, text: &str, geo: &mut dyn Geometry) {
        if self.fmt_replace_selection(text) {
            return;
        }
        // canonicalize so typing at a styled-run seam follows the boundary
        // rule: inherit the style of the character to the left
        let at = geo.snap(&self.buffer, self.cursor);
        let (read_only, _) = self.fmt_block_kind(at);
        if read_only {
            self.notice = Some(Notice::ReadOnlyHere);
            return;
        }
        // a space at the end of a styled word goes after the closing
        // delimiter: GFM does not close a style after a space
        let at = if text.starts_with(char::is_whitespace) && self.delimiter_at(at) {
            past_closers(&self.style_runs_at(at), at)
        } else {
            at
        };
        self.apply_edit(at..at, text);
    }

    pub(super) fn formatted_tab(&mut self, geo: &mut dyn Geometry) {
        let at = geo.snap(&self.buffer, self.cursor);
        let (read_only, is_code) = self.fmt_block_kind(at);
        if read_only {
            self.notice = Some(Notice::ReadOnlyHere);
        } else if is_code {
            self.formatted_insert("    ", geo);
        } else {
            self.notice = Some(Notice::TabOnlyInCode);
        }
    }

    pub(super) fn formatted_enter(&mut self, geo: &mut dyn Geometry) {
        let at = match self.sel_range() {
            Some(s) => s.start,
            None => geo.snap(&self.buffer, self.cursor),
        };
        let block = self.block_containing(at).cloned();
        let in_code = block
            .as_ref()
            .is_some_and(|b| b.kind == BlockKind::CodeBlock);
        let insertion = match block
            .as_ref()
            .map(|b| (&b.kind, b.quote_depth, b.list.clone()))
        {
            Some((BlockKind::Table { .. } | BlockKind::Html, ..)) => {
                self.notice = Some(Notice::ReadOnlyHere);
                return;
            }
            Some((BlockKind::CodeBlock, ..)) => "\n".to_string(),
            Some((_, _, Some(list))) => {
                let empty_item = block.as_ref().is_some_and(|b| {
                    b.spans
                        .iter()
                        .all(|s| s.display(self.buffer.text()).trim().is_empty())
                });
                if empty_item {
                    self.exit_list(geo);
                    return;
                }
                // continue the list with the same literal marker (+ empty box)
                let item_line = self
                    .buffer
                    .line_of(block.as_ref().map(|b| b.range.start).unwrap_or(at));
                let line_text = self.buffer.line(item_line);
                let indent: String = line_text
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
                let mut s = format!("\n{indent}{}", list.marker);
                if list.task.is_some() {
                    s.push_str("[ ] ");
                }
                s
            }
            Some((_, depth, None)) if depth > 0 => format!("\n{}", "> ".repeat(depth)),
            _ => "\n\n".to_string(),
        };
        if self.fmt_replace_selection(&insertion) {
            return;
        }
        let (range, insertion) = if in_code {
            (at..at, insertion)
        } else {
            self.split_styles(at, insertion)
        };
        self.history.break_group();
        self.apply_edit(range, &insertion);
    }

    /// Enter on an empty list item: removes the item's line content and
    /// leaves the caret on an empty line below the list. An empty line is
    /// a blank line with a blank line on each side (the rule is in
    /// `md::parse::with_empty_lines`); a text line right under an item
    /// would continue that item.
    fn exit_list(&mut self, geo: &mut dyn Geometry) {
        let line = self.buffer.line_of(geo.snap(&self.buffer, self.cursor));
        let range = self.buffer.line_range(line);
        let blank = |l: usize| self.buffer.line(l).trim().is_empty();
        let above = (0..line).rev().take_while(|&l| blank(l)).count();
        let at_doc_start = above == line;
        let below = (line + 1..self.buffer.line_count())
            .take_while(|&l| blank(l))
            .count();
        let to_doc_end = line + 1 + below == self.buffer.line_count();
        // the caret line is line `above + prefix + 1` of its blank run: even
        // after a block, odd at the document start
        let odd = (above + 1) % 2 == 1;
        let prefix = if odd != at_doc_start { "\n" } else { "" };
        // between two blocks, a blank line must follow it
        let suffix = if below == 0 && !to_doc_end { "\n" } else { "" };
        self.history.break_group();
        self.apply_edit(range.clone(), &format!("{prefix}{suffix}"));
        self.cursor = range.start + prefix.len();
    }

    pub(super) fn formatted_backspace(&mut self, geo: &mut dyn Geometry) {
        if self.fmt_replace_selection("") {
            return;
        }
        let src_cursor = geo.snap(&self.buffer, self.cursor);
        if let Some(g) = geo.grapheme_before(&self.buffer, src_cursor) {
            let (read_only, _) = self.fmt_block_kind(g.start);
            if read_only {
                self.notice = Some(Notice::ReadOnlyHere);
            } else {
                self.history.break_group();
                self.apply_edit(g, "");
            }
            return;
        }
        // caret at the start of a visual line: block start or wrap seam
        let info = self.block_containing(src_cursor).map(|b| {
            (
                b.range.start,
                b.quote_depth,
                b.list.as_ref().is_some_and(|l| l.first),
                matches!(b.kind, BlockKind::Table { .. } | BlockKind::Html),
            )
        });
        if let Some((bstart, quote_depth, list_first, read_only)) = info {
            if read_only {
                self.notice = Some(Notice::ReadOnlyHere);
                return;
            }
            let at_block_start = src_cursor <= geo.snap(&self.buffer, bstart);
            if at_block_start {
                let line = self.buffer.line_of(src_cursor);
                let ls = self.buffer.line_start(line);
                if list_first && ls < src_cursor {
                    // remove the marker: the item's text becomes a paragraph
                    self.history.break_group();
                    self.apply_edit(ls..src_cursor, "");
                    return;
                }
                if quote_depth > 0 {
                    // strip the innermost "> " of this line
                    let prefix = &self.buffer.text()[ls..src_cursor];
                    if let Some(p) = prefix.rfind('>') {
                        let mut end = ls + p + 1;
                        if self.buffer.text()[end..].starts_with(' ') {
                            end += 1;
                        }
                        self.history.break_group();
                        self.apply_edit(ls + p..end, "");
                        return;
                    }
                }
            }
        }
        // join with the previous visible position (removes the separator
        // or wrap bytes; orphaned delimiters degrade to visible text)
        let prev = geo.prev_caret(&self.buffer, src_cursor);
        if prev < src_cursor {
            self.history.break_group();
            self.apply_edit(prev..src_cursor, "");
        }
    }

    pub(super) fn formatted_delete(&mut self, geo: &mut dyn Geometry) {
        if self.fmt_replace_selection("") {
            return;
        }
        let src_cursor = geo.snap(&self.buffer, self.cursor);
        if let Some(g) = geo.grapheme_after(&self.buffer, src_cursor) {
            let (read_only, _) = self.fmt_block_kind(g.start);
            if read_only {
                self.notice = Some(Notice::ReadOnlyHere);
            } else {
                self.history.break_group();
                let start = g.start;
                self.apply_edit(g, "");
                self.cursor = start;
            }
            return;
        }
        // end of a visual line: pull the next visible position up
        let next = geo.next_caret(&self.buffer, src_cursor);
        if next > src_cursor {
            let (read_only, _) = self.fmt_block_kind(next);
            if read_only {
                self.notice = Some(Notice::ReadOnlyHere);
                return;
            }
            self.history.break_group();
            self.apply_edit(src_cursor..next, "");
            self.cursor = src_cursor;
        }
    }
}
