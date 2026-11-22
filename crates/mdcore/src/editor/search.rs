//! Find, replace and the Find dialog seed.

use super::{Editor, Notice};
use crate::find;

impl Editor {
    /// Initial values for a Find/Replace dialog: the selection (when it is
    /// a short single line) or the remembered query, plus the remembered
    /// case setting and replacement. Returns `(query, match_case, replacement)`.
    pub fn find_seed(&self) -> (String, bool, String) {
        let sel_text = self
            .sel_range()
            .map(|s| self.buffer.text()[s].to_string())
            .filter(|t| !t.is_empty() && !t.contains('\n') && t.chars().count() <= 100);
        let remembered_case = self.last_search.as_ref().map(|(_, c)| *c).unwrap_or(false);
        let (query, case) = match sel_text {
            Some(t) => (t, remembered_case),
            None => self.last_search.clone().unwrap_or_default(),
        };
        (query, case, self.last_replace.clone())
    }

    /// Select the next match after the caret/selection; true when found.
    pub(super) fn do_find(&mut self, query: &str, match_case: bool) -> bool {
        let from = match self.sel_range() {
            Some(s) => self.buffer.next_grapheme(s.start),
            None => self.cursor,
        };
        match find::find_next(self.buffer.text(), query, from, match_case) {
            Some(r) => {
                self.anchor = Some(r.start);
                self.cursor = r.end;
                self.history.break_group();
                true
            }
            None => {
                self.notice = Some(Notice::NotFound(query.to_string()));
                false
            }
        }
    }

    fn selection_matches(&self, query: &str, match_case: bool) -> bool {
        let Some(sel) = self.sel_range() else {
            return false;
        };
        let text = &self.buffer.text()[sel];
        if match_case {
            text == query
        } else {
            text.chars().count() == query.chars().count()
                && text
                    .chars()
                    .zip(query.chars())
                    .all(|(a, b)| a == b || a.to_lowercase().eq(b.to_lowercase()))
        }
    }

    fn remember(&mut self, query: &str, replacement: &str, match_case: bool) {
        self.last_search = Some((query.to_string(), match_case));
        self.last_replace = replacement.to_string();
    }

    /// Replace the selection if it matches the query, then select the next match.
    pub(super) fn replace_one(&mut self, query: &str, replacement: &str, match_case: bool) {
        self.remember(query, replacement, match_case);
        if self.selection_matches(query, match_case) {
            let sel = self.sel_range().unwrap();
            self.history.break_group();
            self.apply_edit(sel, replacement);
        }
        self.do_find(query, match_case);
    }

    /// Replace every match, one undo step per replacement.
    pub(super) fn replace_all(&mut self, query: &str, replacement: &str, match_case: bool) {
        self.remember(query, replacement, match_case);
        let mut count = 0usize;
        let mut pos = 0usize;
        while let Some(r) = find::find_next(self.buffer.text(), query, pos, match_case) {
            if r.start < pos {
                break; // wrapped around
            }
            self.history.break_group();
            self.apply_edit(r.clone(), replacement);
            pos = r.start + replacement.len();
            count += 1;
        }
        self.notice = Some(Notice::Replaced(count));
    }
}
