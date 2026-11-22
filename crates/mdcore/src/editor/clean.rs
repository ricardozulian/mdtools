//! Copy semantics: raw source in the markup view, clean display text
//! (what you see) in the formatted view.

use std::ops::Range;

use super::{Editor, ViewMode};
use crate::md::parse::{BlockKind, Span, SpanText};

impl Editor {
    /// The selection as the user sees it: raw source in markup view,
    /// clean display text in formatted view.
    pub fn selection_text(&mut self, sel: &Range<usize>) -> String {
        match self.view {
            ViewMode::Markup => self.buffer.text()[sel.clone()].to_string(),
            ViewMode::Formatted => self.clean_text(sel),
        }
    }

    /// Clean display text of `sel`: concealed syntax removed, list markers
    /// and checkboxes as shown, selected table cells tab-separated.
    pub fn clean_text(&mut self, sel: &Range<usize>) -> String {
        let blocks = self.blocks();
        let src = self.buffer.text();
        let mut out = String::new();
        let mut first = true;
        for b in blocks.iter() {
            let hits = b.range.start < sel.end && sel.start < b.range.end;
            if !hits {
                continue;
            }
            if !first {
                out.push('\n');
            }
            first = false;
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
        out
    }
}
