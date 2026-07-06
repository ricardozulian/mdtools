//! Lightweight line-based YAML highlighting — enough for front matter and
//! config-style documents without pulling in a YAML parser dependency.

use std::ops::Range;

use crate::md::highlight::Hl;

/// Highlight ranges for YAML content between `range.start` and `range.end`.
pub fn yaml_highlights(src: &str, range: Range<usize>) -> Vec<(Range<usize>, Hl)> {
    let mut out = Vec::new();
    let mut pos = range.start;
    for line in src[range.clone()].split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        highlight_line(content, pos, &mut out);
        pos += line.len();
    }
    out
}

fn highlight_line(line: &str, base: usize, out: &mut Vec<(Range<usize>, Hl)>) {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();

    if trimmed.is_empty() {
        return;
    }
    if trimmed == "---" || trimmed == "..." {
        out.push((base..base + line.len(), Hl::Meta));
        return;
    }
    if trimmed.starts_with('#') {
        out.push((base + indent..base + line.len(), Hl::YamlComment));
        return;
    }

    let mut cursor = indent;
    // list dash(es): "- - key: v" is rare but legal
    let mut rest = trimmed;
    while let Some(r) = rest.strip_prefix("- ") {
        out.push((base + cursor..base + cursor + 1, Hl::ListMarker));
        cursor += 2;
        rest = r;
    }

    // "key:" up to an unquoted colon followed by space/EOL
    if let Some(ci) = find_key_colon(rest) {
        out.push((base + cursor..base + cursor + ci + 1, Hl::YamlKey));
        cursor += ci + 1;
        rest = &rest[ci + 1..];
    }

    // trailing comment on the value part (outside quotes)
    if let Some(hi) = find_unquoted_hash(rest) {
        out.push((base + cursor + hi..base + line.len(), Hl::YamlComment));
    }
}

/// Byte index of the colon ending a `key:` prefix, honoring quotes.
fn find_key_colon(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '"') | (None, '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, ':') => {
                let next = s[i + 1..].chars().next();
                if next.is_none() || next == Some(' ') || next == Some('\t') {
                    return Some(i);
                }
            }
            (None, '#') => return None, // comment before any colon
            _ => {}
        }
    }
    None
}

fn find_unquoted_hash(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut prev_space = true;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '"') | (None, '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '#') if prev_space => return Some(i),
            _ => {}
        }
        prev_space = c.is_whitespace();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds_at(src: &str) -> Vec<(String, Hl)> {
        yaml_highlights(src, 0..src.len())
            .into_iter()
            .map(|(r, h)| (src[r].to_string(), h))
            .collect()
    }

    #[test]
    fn keys_comments_and_delimiters() {
        let src = "---\ntitle: My Doc # working title\n# full-line comment\ntags:\n  - one\n---\n";
        let hls = kinds_at(src);
        assert!(hls.contains(&("---".into(), Hl::Meta)));
        assert!(hls.contains(&("title:".into(), Hl::YamlKey)));
        assert!(hls.contains(&("# working title".into(), Hl::YamlComment)));
        assert!(hls.contains(&("# full-line comment".into(), Hl::YamlComment)));
        assert!(hls.contains(&("tags:".into(), Hl::YamlKey)));
        assert!(hls.contains(&("-".into(), Hl::ListMarker)));
    }

    #[test]
    fn quoted_colons_and_hashes_are_not_special() {
        let src = "url: \"http://x#y\"\n'a: b': v\n";
        let hls = kinds_at(src);
        assert!(hls.contains(&("url:".into(), Hl::YamlKey)));
        assert!(
            !hls.iter()
                .any(|(t, h)| *h == Hl::YamlComment && t.contains("#y"))
        );
        // the quoted key's colon is inside quotes; the outer colon ends the key
        assert!(hls.contains(&("'a: b':".into(), Hl::YamlKey)));
    }
}
