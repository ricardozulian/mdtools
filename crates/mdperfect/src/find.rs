//! Plain-text search, case-sensitive or ASCII-case-insensitive, with wrap.

use std::ops::Range;

fn matches_at(hay: &str, at: usize, needle: &str, match_case: bool) -> bool {
    let Some(slice) = hay.get(at..) else {
        return false;
    };
    if match_case {
        return slice.starts_with(needle);
    }
    let mut h = slice.chars();
    for nc in needle.chars() {
        match h.next() {
            Some(hc) if hc == nc || hc.to_lowercase().eq(nc.to_lowercase()) => {}
            _ => return false,
        }
    }
    true
}

fn needle_len_at(hay: &str, at: usize, needle: &str) -> usize {
    // matched region has the same char count as the needle
    hay[at..]
        .char_indices()
        .nth(needle.chars().count())
        .map(|(i, _)| i)
        .unwrap_or(hay.len() - at)
}

/// First match at or after `from`, wrapping around to the start.
pub fn find_next(hay: &str, needle: &str, from: usize, match_case: bool) -> Option<Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    let starts = |range: Range<usize>| {
        hay[range.clone()]
            .char_indices()
            .map(move |(i, _)| range.start + i)
    };
    for at in starts(from.min(hay.len())..hay.len()).chain(starts(0..from.min(hay.len()))) {
        if matches_at(hay, at, needle, match_case) {
            return Some(at..at + needle_len_at(hay, at, needle));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_forward_and_wraps() {
        let hay = "abc ABC abc";
        assert_eq!(find_next(hay, "abc", 0, true), Some(0..3));
        assert_eq!(find_next(hay, "abc", 1, true), Some(8..11));
        assert_eq!(find_next(hay, "abc", 9, true), Some(0..3)); // wrap
        assert_eq!(find_next(hay, "ABC", 5, false), Some(8..11).map(|_| 8..11));
        assert_eq!(find_next(hay, "abc", 1, false), Some(4..7)); // case-insensitive
        assert_eq!(find_next(hay, "zzz", 0, true), None);
        assert_eq!(find_next(hay, "", 0, true), None);
    }

    #[test]
    fn multibyte_needles() {
        let hay = "x é y é";
        assert_eq!(find_next(hay, "é", 0, true), Some(2..4));
        assert_eq!(find_next(hay, "É", 0, false), Some(2..4));
    }
}
