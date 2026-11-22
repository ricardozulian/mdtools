//! Format and Insert commands: style-aware inline toggles, headings,
//! paragraph snippets, links and the selection-to-tree converter.

use std::ops::Range;

use super::{Editor, Notice};
use crate::geometry::Geometry;
use crate::md::parse::{Block, SpanText, flags as f};

/// The box-drawing character palette (Insert → Box Characters).
pub const BOX_PALETTE: &[&[&str]] = &[
    &["─", "│", "┌", "┬", "┐", "├", "┼", "┤", "└", "┴", "┘"],
    &["═", "║", "╔", "╦", "╗", "╠", "╬", "╣", "╚", "╩", "╝"],
    &["╭", "╮", "╰", "╯", "▲", "▼", "◄", "►", "•", "·", "█"],
];

/// The directory-tree example inserted by Insert → Directory Tree.
pub const TREE_TEMPLATE: &str = "```text
project/
├── src/
│   ├── main.rs
│   └── util.rs
├── docs/
│   └── notes.md
└── README.md
```";

/// A GFM table skeleton with `cols` columns and `rows` empty body rows.
pub fn table_snippet(cols: usize, rows: usize) -> String {
    let header: Vec<String> = (1..=cols).map(|i| format!(" Col {i} ")).collect();
    let mut s = format!("|{}|\n", header.join("|"));
    s.push_str(&format!("|{}|\n", vec![" --- "; cols].join("|")));
    for _ in 0..rows {
        s.push_str(&format!("|{}|\n", vec!["     "; cols].join("|")));
    }
    s.trim_end().to_string()
}

/// All verbatim inline spans of the document, in source order.
/// (Table cells are excluded — tables are formatted in markup view.)
fn flat_inline_spans(blocks: &[Block]) -> Vec<(Range<usize>, u8)> {
    let mut v = Vec::new();
    for b in blocks {
        for s in &b.spans {
            if s.text == SpanText::Verbatim {
                v.push((s.range.clone(), s.flags));
            }
        }
    }
    v
}

/// Remove `delim` occurrences so a larger wrap doesn't nest the same style.
/// Lone `*` removal is position-aware to leave `**` (bold) intact.
fn strip_delim(text: &str, delim: &str) -> String {
    if delim == "*" {
        let b = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        for (i, c) in text.char_indices() {
            if c == '*' {
                let prev_star = i > 0 && b[i - 1] == b'*';
                let next_star = b.get(i + 1) == Some(&b'*');
                if !prev_star && !next_star {
                    continue;
                }
            }
            out.push(c);
        }
        out
    } else {
        text.replace(delim, "")
    }
}

impl Editor {
    /// Style-aware toggle: a selection that is exactly (or inside) a styled
    /// run turns plain — splitting the run when needed; a selection larger
    /// than the run absorbs it, restyling the whole selection. With no
    /// selection, insert the delimiter pair and leave the caret inside.
    pub(super) fn toggle_inline(&mut self, delim: &str, geo: &mut dyn Geometry) {
        if self.fmt_edit_blocked(geo) {
            return;
        }
        let flag = match delim {
            "*" => f::ITALIC,
            "**" => f::BOLD,
            "***" => f::BOLD | f::ITALIC,
            "~~" => f::STRIKE,
            "`" => f::CODE,
            _ => 0,
        };
        let dl = delim.len();
        let Some(sel) = self.sel_range() else {
            let at = self.cursor;
            self.history.break_group();
            self.apply_edit(at..at, &format!("{delim}{delim}"));
            self.cursor = at + dl;
            return;
        };

        let text = self.buffer.text().to_string();
        // styling whitespace edges breaks emphasis parsing — shrink first
        let raw = &text[sel.clone()];
        let s = sel.start + (raw.len() - raw.trim_start().len());
        let e = s + raw.trim().len();
        if s >= e {
            return;
        }

        let blocks = self.blocks();
        let spans = flat_inline_spans(&blocks);
        let first = spans.iter().position(|(r, _)| r.end > s && r.start < e);
        let last = spans.iter().rposition(|(r, _)| r.end > s && r.start < e);
        let covered = match (first, last) {
            (Some(a), Some(b)) => spans[a..=b].iter().all(|(_, fl)| fl & flag == flag),
            _ => false,
        };

        if covered {
            // extend to the whole styled run (byte gaps are concealed
            // delimiters; a newline gap means a different block/line)
            let (mut a, mut b) = (first.unwrap(), last.unwrap());
            while a > 0
                && spans[a - 1].1 & flag == flag
                && !text[spans[a - 1].0.end..spans[a].0.start].contains('\n')
            {
                a -= 1;
            }
            while b + 1 < spans.len()
                && spans[b + 1].1 & flag == flag
                && !text[spans[b].0.end..spans[b + 1].0.start].contains('\n')
            {
                b += 1;
            }
            let c_start = spans[a].0.start;
            let c_end = spans[b].0.end;
            let delims_present = c_start >= dl
                && &text[c_start - dl..c_start] == delim
                && text.len() >= c_end + dl
                && &text[c_end..c_end + dl] == delim;
            if delims_present {
                let s2 = s.max(c_start);
                let e2 = e.min(c_end);
                let (left, mid, right) = (&text[c_start..s2], &text[s2..e2], &text[e2..c_end]);
                let mut new = String::new();
                let lt = left.trim_end();
                if !lt.is_empty() {
                    new.push_str(delim);
                    new.push_str(lt);
                    new.push_str(delim);
                }
                new.push_str(&left[lt.len()..]); // whitespace stays outside
                let mid_pos = new.len();
                new.push_str(mid);
                let rt = right.trim_start();
                new.push_str(&right[..right.len() - rt.len()]);
                if !rt.is_empty() {
                    new.push_str(delim);
                    new.push_str(rt);
                    new.push_str(delim);
                }
                let region_start = c_start - dl;
                self.history.break_group();
                self.apply_edit(region_start..c_end + dl, &new);
                self.anchor = Some(region_start + mid_pos);
                self.cursor = region_start + mid_pos + mid.len();
                return;
            }
            // unrecognized delimiter style (e.g. "__"): fall through to apply
        }

        // apply/expand: absorb runs the selection edges cut through
        let mut u_start = s;
        let mut u_end = e;
        if let Some(a) = first
            && spans[a].1 & flag == flag
        {
            let mut i = a;
            while i > 0
                && spans[i - 1].1 & flag == flag
                && !text[spans[i - 1].0.end..spans[i].0.start].contains('\n')
            {
                i -= 1;
            }
            let c = spans[i].0.start;
            if c < u_start && c >= dl && &text[c - dl..c] == delim {
                u_start = c - dl;
            }
        }
        if let Some(b) = last
            && spans[b].1 & flag == flag
        {
            let mut i = b;
            while i + 1 < spans.len()
                && spans[i + 1].1 & flag == flag
                && !text[spans[i].0.end..spans[i + 1].0.start].contains('\n')
            {
                i += 1;
            }
            let c = spans[i].0.end;
            if c > u_end && text.len() >= c + dl && &text[c..c + dl] == delim {
                u_end = c + dl;
            }
        }
        let cleaned = strip_delim(&text[u_start..u_end], delim);
        let cleaned = cleaned.trim().to_string();
        self.history.break_group();
        self.apply_edit(u_start..u_end, &format!("{delim}{cleaned}{delim}"));
        self.anchor = Some(u_start + dl);
        self.cursor = u_start + dl + cleaned.len();
    }

    /// Set the current line's heading level (0 removes the heading).
    pub(super) fn set_heading(&mut self, level: u8, geo: &mut dyn Geometry) {
        if self.fmt_edit_blocked(geo) {
            return;
        }
        let line = self.buffer.line_of(self.cursor);
        let range = self.buffer.line_range(line);
        let text = self.buffer.line(line).to_string();
        let hashes = text.bytes().take_while(|b| *b == b'#').count().min(6);
        let mut prefix_len = hashes;
        if hashes > 0 && text.as_bytes().get(hashes) == Some(&b' ') {
            prefix_len += 1;
        }
        let new_prefix = if level == 0 {
            String::new()
        } else {
            format!("{} ", "#".repeat(level as usize))
        };
        if text[..prefix_len] == new_prefix {
            return;
        }
        self.history.break_group();
        let start = range.start;
        self.apply_edit(start..start + prefix_len, &new_prefix);
    }

    /// Insert `snippet` as its own paragraph after the current line,
    /// then move the caret `cursor_back` bytes to land inside it.
    pub(super) fn insert_paragraph(
        &mut self,
        snippet: &str,
        cursor_back: usize,
        geo: &mut dyn Geometry,
    ) {
        if self.fmt_edit_blocked(geo) {
            return;
        }
        let line = self.buffer.line_of(self.cursor);
        let at = self.buffer.line_range(line).end;
        self.history.break_group();
        self.apply_edit(at..at, &format!("\n\n{snippet}"));
        self.cursor = self.cursor.saturating_sub(cursor_back);
    }

    /// Wrap the selection as `[sel](url)` with "url" selected, or insert
    /// `[text](url)` with "text" selected.
    pub(super) fn insert_link(&mut self, geo: &mut dyn Geometry) {
        if self.fmt_edit_blocked(geo) {
            return;
        }
        self.history.break_group();
        match self.sel_range() {
            Some(sel) => {
                let text = self.buffer.text()[sel.clone()].to_string();
                let rep = format!("[{text}](url)");
                self.apply_edit(sel.clone(), &rep);
                // select the "url" placeholder
                let ustart = sel.start + text.len() + 3;
                self.anchor = Some(ustart);
                self.cursor = ustart + 3;
            }
            None => {
                let at = self.cursor;
                self.apply_edit(at..at, "[text](url)");
                // select the "text" placeholder
                self.anchor = Some(at + 1);
                self.cursor = at + 5;
            }
        }
    }

    /// Convert selected indented lines into a box-drawing tree inside a
    /// fenced code block.
    pub(super) fn selection_to_tree(&mut self, geo: &mut dyn Geometry) {
        let Some(sel) = self.sel_range() else {
            self.notice = Some(Notice::SelectIndentedLines);
            return;
        };
        if self.fmt_edit_blocked(geo) {
            return;
        }
        let first = self.buffer.line_of(sel.start);
        let last = self
            .buffer
            .line_of(sel.end.saturating_sub(1).max(sel.start));
        let start = self.buffer.line_start(first);
        let end = self.buffer.line_range(last).end;
        let block = self.buffer.text()[start..end].to_string();
        let lines: Vec<(usize, String)> = block
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| (l.len() - l.trim_start().len(), l.trim().to_string()))
            .collect();
        if lines.is_empty() {
            self.notice = Some(Notice::NoContentLines);
            return;
        }
        let unit = lines
            .iter()
            .map(|(i, _)| *i)
            .filter(|i| *i > 0)
            .min()
            .unwrap_or(2)
            .max(1);
        let depths: Vec<usize> = lines.iter().map(|(i, _)| i / unit).collect();
        let mut out = Vec::new();
        for (i, (_, text)) in lines.iter().enumerate() {
            let d = depths[i];
            let mut prefix = String::new();
            for level in 1..d {
                // draw a bar while the ancestor at `level` has later siblings
                let more = depths[i + 1..]
                    .iter()
                    .take_while(|dd| **dd >= level)
                    .any(|dd| *dd == level);
                prefix.push_str(if more { "│   " } else { "    " });
            }
            if d > 0 {
                let more = depths[i + 1..]
                    .iter()
                    .take_while(|dd| **dd >= d)
                    .any(|dd| *dd == d);
                prefix.push_str(if more { "├── " } else { "└── " });
            }
            out.push(format!("{prefix}{text}"));
        }
        let result = format!("```text\n{}\n```", out.join("\n"));
        self.history.break_group();
        self.apply_edit(start..end, &result);
    }
}
