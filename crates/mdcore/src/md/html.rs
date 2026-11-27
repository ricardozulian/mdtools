//! Clipboard HTML (a web page, Word, Google Docs, Excel, mail) to Markdown,
//! for a paste.
//!
//! A tolerant reader, not a full HTML parser: clipboard HTML is a fragment
//! and often not well formed. Unknown tags are ignored and their text kept.
//! [`html_to_markdown`] returns `None` when the HTML carries no structure
//! that plain text lacks (colored code from an editor or a terminal):
//! the plain-text form of the clipboard is then the better paste.

/// Markdown for clipboard HTML, or `None` when it has no Markdown
/// structure (no headings, emphasis, links, lists, quotes, code or tables).
pub fn html_to_markdown(html: &str) -> Option<String> {
    let mut c = Conv::default();
    for tok in Tokens::new(html) {
        c.token(tok);
    }
    c.finish()
}

// ------------------------------------------------------------ tokenizer

enum Tok<'a> {
    Open { name: String, attrs: &'a str },
    Close(String),
    Text(&'a str),
}

struct Tokens<'a> {
    src: &'a str,
    pos: usize,
    /// Inside a raw-text element (script, style): skip to its end tag.
    raw: Option<&'static str>,
}

impl<'a> Tokens<'a> {
    fn new(src: &'a str) -> Self {
        Tokens {
            src,
            pos: 0,
            raw: None,
        }
    }
}

/// True when `<` at the start of `s` begins markup (not a literal `<`).
fn starts_markup(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 1 && (b[1].is_ascii_alphabetic() || matches!(b[1], b'/' | b'!' | b'?'))
}

/// End of a tag starting at `s[0] == '<'`: the index after `>`, with
/// quoted attribute values skipped.
fn tag_end(s: &str) -> usize {
    let mut quote = None;
    for (i, c) in s.char_indices().skip(1) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return i + 1,
            _ => {}
        }
    }
    s.len()
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Tok<'a>;

    fn next(&mut self) -> Option<Tok<'a>> {
        loop {
            let rest = &self.src[self.pos..];
            if rest.is_empty() {
                return None;
            }
            if let Some(name) = self.raw {
                // skip to `</name`
                let lower = rest.to_ascii_lowercase();
                let end = lower.find(&format!("</{name}")).unwrap_or(rest.len());
                self.pos += end;
                self.raw = None;
                continue;
            }
            if let Some(comment) = rest.strip_prefix("<!--") {
                self.pos += comment.find("-->").map_or(rest.len(), |i| i + 7);
                continue;
            }
            if rest.starts_with('<') && starts_markup(rest) {
                let end = tag_end(rest);
                self.pos += end;
                let inner = rest[1..end].trim_end_matches('>').trim_end_matches('/');
                if inner.starts_with('!') || inner.starts_with('?') {
                    continue; // doctype, conditional comment, processing instruction
                }
                let (close, body) = match inner.strip_prefix('/') {
                    Some(b) => (true, b),
                    None => (false, inner),
                };
                let name_len = body
                    .find(|c: char| c.is_whitespace() || c == '/')
                    .unwrap_or(body.len());
                let name = body[..name_len].to_ascii_lowercase();
                if close {
                    return Some(Tok::Close(name));
                }
                if matches!(name.as_str(), "script" | "style" | "title" | "head") {
                    self.raw = Some(match name.as_str() {
                        "script" => "script",
                        "style" => "style",
                        "title" => "title",
                        _ => "head",
                    });
                    continue;
                }
                return Some(Tok::Open {
                    name,
                    attrs: &body[name_len..],
                });
            }
            // text up to the next markup `<`
            let mut end = rest.len();
            for (i, _) in rest
                .match_indices('<')
                .filter(|(i, _)| *i > 0 || !rest.starts_with('<'))
            {
                if starts_markup(&rest[i..]) {
                    end = i;
                    break;
                }
            }
            if rest.starts_with('<') && end == rest.len() {
                // a lone literal '<' followed by more text
                end = rest[1..].find('<').map_or(rest.len(), |i| i + 1);
            }
            self.pos += end;
            return Some(Tok::Text(&rest[..end]));
        }
    }
}

/// Value of attribute `name` in a tag's attribute text, entities decoded.
fn attr(attrs: &str, name: &str) -> Option<String> {
    let mut s = attrs;
    loop {
        s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if s.is_empty() {
            return None;
        }
        let key_len = s
            .find(|c: char| c.is_whitespace() || c == '=' || c == '/')
            .unwrap_or(s.len());
        let key = &s[..key_len];
        s = s[key_len..].trim_start();
        let mut value = "";
        if let Some(r) = s.strip_prefix('=') {
            let r = r.trim_start();
            let (v, rest) = match r.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let end = r[1..].find(q).map_or(r.len(), |i| i + 1);
                    (&r[1..end], r.get(end + 1..).unwrap_or(""))
                }
                _ => {
                    let end = r.find(char::is_whitespace).unwrap_or(r.len());
                    (&r[..end], &r[end..])
                }
            };
            value = v;
            s = rest;
        }
        if key.eq_ignore_ascii_case(name) {
            return Some(decode(value));
        }
    }
}

/// HTML entities decoded.
fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .map(|e| e + 1)
            .unwrap_or(rest.len());
        let name = &rest[1..end];
        let ch = if let Some(num) = name.strip_prefix('#') {
            let n = match num.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => num.parse().ok(),
            };
            n.and_then(char::from_u32)
        } else {
            named_entity(name)
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end..];
                rest = rest.strip_prefix(';').unwrap_or(rest);
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "bull" => '•',
        "middot" => '·',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "deg" => '°',
        "times" => '×',
        "euro" => '€',
        "shy" => '\u{ad}',
        _ => return None,
    })
}

// ------------------------------------------------------------ converter

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Bold,
    Italic,
    Strike,
    Code,
}

impl Style {
    fn delim(self) -> &'static str {
        match self {
            Style::Bold => "**",
            Style::Italic => "*",
            Style::Strike => "~~",
            Style::Code => "`",
        }
    }
}

/// An open inline element: what it started.
struct Inline {
    tag: String,
    /// (style, position of its opening delimiter in `para`); a style
    /// already active from an outer element is not opened again.
    styles: Vec<(Style, usize)>,
    /// Link: (position of `[` in `para`, href).
    link: Option<(usize, String)>,
    /// Word's list-bullet span (`mso-list:Ignore`).
    bullet: bool,
}

struct List {
    ordered: bool,
    next: u64,
}

#[derive(Default)]
struct Table {
    rows: Vec<Vec<String>>,
    depth: usize,
}

#[derive(Default)]
struct Conv {
    out: String,
    para: String,
    heading: u8,
    /// Open `div` elements, and the depth of a `div role="heading"`.
    divs: usize,
    heading_div: Option<usize>,
    quote: usize,
    lists: Vec<List>,
    /// The next block starts a list item: (marker, indent of the item).
    item: Option<(String, usize)>,
    /// Indent of the current list item's text (for its later blocks).
    item_indent: usize,
    pre: Option<(String, String)>,
    table: Option<Table>,
    in_cell: bool,
    inlines: Vec<Inline>,
    active: [u32; 4],
    /// Word list: the bullet text being read, and the list level.
    bullet: Option<String>,
    word_level: usize,
    /// The last block written was a list item / a quote (blocks join
    /// with a single newline then).
    last_list: bool,
    last_quote: usize,
    /// Some Markdown structure was produced.
    marked: bool,
}

fn style_index(s: Style) -> usize {
    match s {
        Style::Bold => 0,
        Style::Italic => 1,
        Style::Strike => 2,
        Style::Code => 3,
    }
}

/// Styles a `style="…"` attribute asks for.
fn css_styles(css: &str) -> Vec<Style> {
    let css = css.to_ascii_lowercase();
    let mut out = Vec::new();
    for decl in css.split(';') {
        let Some((k, v)) = decl.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "font-weight" if v.starts_with("bold") || v.parse::<u32>().is_ok_and(|w| w >= 600) => {
                out.push(Style::Bold)
            }
            "font-style" if v.starts_with("italic") || v.starts_with("oblique") => {
                out.push(Style::Italic)
            }
            "text-decoration" | "text-decoration-line" if v.contains("line-through") => {
                out.push(Style::Strike)
            }
            _ => {}
        }
    }
    out
}

/// Weight that turns a `<b>`/`<strong>` off (Google Docs wraps a whole
/// paste in `<b style="font-weight:normal">`).
fn css_not_bold(css: &str) -> bool {
    let css = css.to_ascii_lowercase().replace(' ', "");
    css.contains("font-weight:normal") || css.contains("font-weight:400")
}

impl Conv {
    fn token(&mut self, tok: Tok<'_>) {
        match tok {
            Tok::Text(t) => self.text(&decode(t)),
            Tok::Open { name, attrs } => self.open(&name, attrs),
            Tok::Close(name) => self.close(&name),
        }
    }

    // -------------------------------------------------------- text

    fn text(&mut self, t: &str) {
        if let Some(b) = &mut self.bullet {
            b.push_str(t);
            return;
        }
        if let Some((_, code)) = &mut self.pre {
            code.push_str(&t.replace('\u{a0}', " "));
            return;
        }
        let code = self.active[style_index(Style::Code)] > 0;
        for c in t.chars() {
            if c.is_whitespace() || c == '\u{a0}' {
                if !self.para.is_empty() && !self.para.ends_with([' ', '\n']) {
                    self.para.push(' ');
                }
                continue;
            }
            if c == '\u{ad}' {
                continue; // soft hyphen
            }
            if !code {
                let escape = match c {
                    '\\' | '*' | '`' | '<' => true,
                    '_' => !self
                        .para
                        .chars()
                        .next_back()
                        .is_some_and(char::is_alphanumeric),
                    '|' => self.in_cell,
                    _ => false,
                };
                if escape {
                    self.para.push('\\');
                }
            }
            self.para.push(c);
        }
    }

    // -------------------------------------------------------- tags

    fn open(&mut self, name: &str, attrs: &str) {
        if name == "div" {
            self.divs += 1;
            // a heading made of a div (web search pages, web apps)
            if self.pre.is_none()
                && self.table.is_none()
                && self.heading == 0
                && attr(attrs, "role").is_some_and(|r| r.eq_ignore_ascii_case("heading"))
            {
                self.flush();
                self.heading = attr(attrs, "aria-level")
                    .and_then(|l| l.trim().parse::<u8>().ok())
                    .unwrap_or(2)
                    .clamp(1, 6);
                self.heading_div = Some(self.divs);
                return;
            }
        }
        if self.pre.is_some() {
            match name {
                "br" => self.text("\n"),
                "code" => {
                    if let Some((lang, _)) = &mut self.pre
                        && lang.is_empty()
                    {
                        *lang = language(attrs);
                    }
                }
                _ => {}
            }
            return;
        }
        if self.table.is_some() && !matches!(name, "table" | "tr" | "td" | "th") && is_block(name) {
            // blocks inside a table cell: a space
            self.text(" ");
            return;
        }
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = name.as_bytes()[1] - b'0';
            }
            "blockquote" => {
                self.flush();
                self.quote += 1;
            }
            "ul" | "ol" => {
                self.flush();
                let start = attr(attrs, "start").and_then(|s| s.trim().parse().ok());
                self.lists.push(List {
                    ordered: name == "ol",
                    next: start.unwrap_or(1),
                });
            }
            "li" => {
                self.flush();
                let indent: usize = self.list_indent();
                let marker = match self.lists.last_mut() {
                    Some(l) if l.ordered => {
                        let m = format!("{}. ", l.next);
                        l.next += 1;
                        m
                    }
                    _ => "- ".to_string(),
                };
                self.item_indent = indent + marker.len();
                self.item = Some((marker, indent));
            }
            "input" => {
                if attr(attrs, "type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox"))
                    && let Some((m, _)) = &mut self.item
                {
                    let checked = attrs.to_ascii_lowercase().contains("checked");
                    m.push_str(if checked { "[x] " } else { "[ ] " });
                }
            }
            "pre" => {
                self.flush();
                self.pre = Some((language(attrs), String::new()));
            }
            "table" => {
                self.flush();
                match &mut self.table {
                    Some(t) => t.depth += 1,
                    None => self.table = Some(Table::default()),
                }
            }
            "tr" => {
                if let Some(t) = &mut self.table
                    && t.depth == 0
                {
                    t.rows.push(Vec::new());
                }
            }
            "td" | "th" => {
                if self.table.as_ref().is_some_and(|t| t.depth == 0) {
                    self.close_inlines_to(None);
                    self.para.clear();
                    self.in_cell = true;
                }
            }
            "hr" => {
                self.flush();
                self.block("---".into(), false);
                self.marked = true;
            }
            "br" => {
                if self.in_cell {
                    self.text(" ");
                } else if !self.para.trim().is_empty() {
                    while self.para.ends_with(' ') {
                        self.para.pop();
                    }
                    self.para.push_str("\\\n");
                }
            }
            "img" => {
                let alt = attr(attrs, "alt").unwrap_or_default();
                let src = attr(attrs, "src").unwrap_or_default();
                if src.is_empty() || src.starts_with("data:") {
                    self.text(&alt);
                } else {
                    let mut alt_md = String::new();
                    std::mem::swap(&mut alt_md, &mut self.para);
                    self.text(&alt);
                    std::mem::swap(&mut alt_md, &mut self.para);
                    self.para
                        .push_str(&format!("![{}]({})", alt_md.trim(), link_target(&src)));
                    self.marked = true;
                }
            }
            "p" => {
                self.flush();
                // Word list paragraphs: `style="mso-list:l0 level2 lfo1"`
                let style = attr(attrs, "style")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                self.word_level = style
                    .find("level")
                    .and_then(|i| style[i + 5..].chars().next())
                    .and_then(|c| c.to_digit(10))
                    .filter(|_| style.contains("mso-list"))
                    .unwrap_or(0) as usize;
            }
            _ if is_block(name) => self.flush(),
            _ => self.open_inline(name, attrs),
        }
    }

    fn open_inline(&mut self, name: &str, attrs: &str) {
        let css = attr(attrs, "style").unwrap_or_default();
        let mut styles: Vec<Style> = match name {
            "b" | "strong" if !css_not_bold(&css) => vec![Style::Bold],
            "i" | "em" | "cite" | "dfn" => vec![Style::Italic],
            "s" | "del" | "strike" => vec![Style::Strike],
            "code" | "kbd" | "samp" | "tt" => vec![Style::Code],
            _ => Vec::new(),
        };
        styles.extend(css_styles(&css));
        let bullet = css
            .to_ascii_lowercase()
            .replace(' ', "")
            .contains("mso-list:ignore");
        if bullet {
            self.bullet = Some(String::new());
        }
        let link = if name == "a" {
            attr(attrs, "href").map(|h| {
                let pos = self.para.len();
                self.para.push('[');
                (pos, h.trim().to_string())
            })
        } else {
            None
        };
        let mut opened = Vec::new();
        for s in styles {
            let i = style_index(s);
            if opened.iter().any(|(o, _)| *o == s) {
                continue;
            }
            self.active[i] += 1;
            if self.active[i] == 1 && (s == Style::Code || self.active[3] == 0) {
                opened.push((s, self.para.len()));
                self.para.push_str(s.delim());
            } else {
                opened.push((s, usize::MAX)); // counted, not written
            }
        }
        self.inlines.push(Inline {
            tag: name.to_string(),
            styles: opened,
            link,
            bullet,
        });
    }

    fn close(&mut self, name: &str) {
        if name == "div" {
            let depth = self.divs;
            self.divs = depth.saturating_sub(1);
            if self.heading_div == Some(depth) {
                self.flush();
                self.heading = 0;
                self.heading_div = None;
                return;
            }
        }
        if let Some((lang, code)) = &self.pre {
            if name == "pre" {
                let block = fenced(lang, code);
                self.pre = None;
                self.block(block, false);
                self.marked = true;
            }
            return;
        }
        if self.table.is_some() && !matches!(name, "table" | "tr" | "td" | "th") && is_block(name) {
            return;
        }
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = 0;
            }
            "blockquote" => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.pop();
                self.item = None;
                if self.lists.is_empty() {
                    self.last_list = false; // the next block is not in this list
                }
            }
            "li" => {
                self.flush();
                self.item = None;
            }
            "td" | "th" => {
                if self.in_cell {
                    self.close_inlines_to(None);
                    let cell = self.para.trim().to_string();
                    self.para.clear();
                    self.in_cell = false;
                    if let Some(row) = self.table.as_mut().and_then(|t| t.rows.last_mut()) {
                        row.push(cell);
                    }
                }
            }
            "table" => {
                if let Some(t) = &mut self.table {
                    if t.depth > 0 {
                        t.depth -= 1;
                        return;
                    }
                    let t = self.table.take().unwrap_or_default();
                    self.emit_table(&t.rows);
                }
            }
            "p" => {
                self.flush();
                self.word_level = 0;
            }
            _ if is_block(name) => self.flush(),
            _ => {
                if self.inlines.iter().any(|i| i.tag == name) {
                    self.close_inlines_to(Some(name));
                }
            }
        }
    }

    /// Closes open inline elements down to (and with) the last `tag`, or
    /// all of them.
    fn close_inlines_to(&mut self, tag: Option<&str>) {
        while let Some(il) = self.inlines.pop() {
            let last = tag.is_some_and(|t| il.tag == t);
            self.close_inline(il);
            if last {
                break;
            }
        }
    }

    fn close_inline(&mut self, il: Inline) {
        if il.bullet
            && let Some(b) = self.bullet.take()
        {
            let b = b.trim().replace('\u{a0}', "");
            let ordered =
                b.starts_with(|c: char| c.is_ascii_alphanumeric()) && b.ends_with(['.', ')']);
            let level = self.word_level.max(1) - 1;
            let marker = if ordered { "1. " } else { "- " };
            self.item_indent = level * 2 + marker.len();
            self.item = Some((marker.to_string(), level * 2));
        }
        for (s, pos) in il.styles.iter().rev() {
            let i = style_index(*s);
            self.active[i] = self.active[i].saturating_sub(1);
            // the opening delimiter must still be where it was written
            if *pos == usize::MAX
                || !self
                    .para
                    .get(*pos..)
                    .is_some_and(|r| r.starts_with(s.delim()))
            {
                continue;
            }
            let start = pos + s.delim().len();
            let content = self.para[start.min(self.para.len())..].to_string();
            if content.trim().is_empty() {
                self.para.truncate(*pos);
                self.para.push_str(&content);
                continue;
            }
            if *s == Style::Code {
                // the content is raw: choose a fence longer than its backticks
                let longest = content.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                let fence = "`".repeat(longest + 1);
                let pad = if content.starts_with('`') || content.ends_with('`') {
                    " "
                } else {
                    ""
                };
                self.para.truncate(*pos);
                self.para
                    .push_str(&format!("{fence}{pad}{}{pad}{fence}", content.trim()));
                if content.ends_with(' ') {
                    self.para.push(' ');
                }
            } else {
                // delimiters hug the text: spaces move outside
                let lead = content.len() - content.trim_start().len();
                let trail = content.len() - content.trim_end().len();
                self.para.truncate(*pos);
                self.para.push_str(&content[..lead]);
                self.para.push_str(s.delim());
                self.para.push_str(content.trim());
                self.para.push_str(s.delim());
                self.para.push_str(&content[content.len() - trail..]);
            }
            self.marked = true;
        }
        if let Some((pos, href)) = il.link
            && self.para.get(pos..).is_some_and(|r| r.starts_with('['))
        {
            let text = self.para[pos + 1..].to_string();
            let useless =
                href.is_empty() || href.starts_with('#') || href.starts_with("javascript:");
            if text.trim().is_empty() || useless {
                self.para.truncate(pos);
                self.para.push_str(&text);
            } else {
                let trail = text.len() - text.trim_end().len();
                self.para.truncate(pos);
                self.para
                    .push_str(&format!("[{}]({})", text.trim(), link_target(&href)));
                self.para.push_str(&text[text.len() - trail..]);
                self.marked = true;
            }
        }
    }

    // -------------------------------------------------------- blocks

    fn list_indent(&self) -> usize {
        // nested lists indent by the parent item's text column
        if self.lists.len() > 1 {
            self.item_indent
        } else {
            0
        }
    }

    /// Ends the current paragraph and writes it as a block.
    fn flush(&mut self) {
        if self.in_cell || self.bullet.is_some() {
            return;
        }
        self.close_inlines_to(None);
        let mut text = self.para.trim().to_string();
        self.para.clear();
        while let Some(t) = text.strip_suffix("\\\n") {
            text = t.trim_end().to_string();
        }
        if text.is_empty() {
            return;
        }
        let (first, rest, in_list) = match self.item.take() {
            Some((marker, indent)) => {
                self.marked = true;
                (
                    format!("{}{marker}", " ".repeat(indent)),
                    " ".repeat(self.item_indent),
                    true,
                )
            }
            None if !self.lists.is_empty() => {
                let pad = " ".repeat(self.item_indent);
                (pad.clone(), pad, true)
            }
            None => (String::new(), String::new(), false),
        };
        let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        if self.heading > 0 {
            self.marked = true;
            lines = vec![format!(
                "{} {}",
                "#".repeat(self.heading as usize),
                lines.join(" ").replace("\\ ", " ")
            )];
        } else if let Some(l) = lines.first_mut() {
            *l = escape_line_start(l);
        }
        let mut block = String::new();
        for (i, l) in lines.iter().enumerate() {
            if i > 0 {
                block.push('\n');
            }
            block.push_str(if i == 0 { &first } else { &rest });
            block.push_str(l);
        }
        self.block(block, in_list);
    }

    /// Writes a finished block, with the quote prefix of the context.
    fn block(&mut self, text: String, in_list: bool) {
        let q = "> ".repeat(self.quote);
        let quoted: String = text
            .split('\n')
            .map(|l| format!("{q}{l}").trim_end().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        if self.quote > 0 {
            self.marked = true;
        }
        if !self.out.is_empty() {
            if in_list && self.last_list && self.quote == self.last_quote {
                self.out.push('\n');
            } else if self.quote > 0 && self.quote == self.last_quote {
                self.out.push('\n');
                self.out.push_str(q.trim_end());
                self.out.push('\n');
            } else {
                self.out.push_str("\n\n");
            }
        }
        self.out.push_str(&quoted);
        self.last_list = in_list;
        self.last_quote = self.quote;
    }

    /// Writes a table; a single cell (one spreadsheet cell) is plain text.
    fn emit_table(&mut self, rows: &[Vec<String>]) {
        let cells: Vec<&String> = rows.iter().flatten().collect();
        if cells.len() == 1 {
            let cell = cells[0].replace("\\|", "|");
            self.block(cell, false);
            return;
        }
        if let Some(md) = table_md(rows) {
            self.block(md, false);
            self.marked = true;
        }
    }

    fn finish(mut self) -> Option<String> {
        if let Some((lang, code)) = self.pre.take() {
            self.block(fenced(&lang, &code), false);
            self.marked = true;
        }
        if let Some(t) = self.table.take() {
            self.in_cell = false;
            self.emit_table(&t.rows);
        }
        self.bullet = None;
        self.flush();
        let out = self.out.trim_end().to_string();
        (self.marked && !out.is_empty()).then_some(out)
    }
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "nav"
            | "aside"
            | "figure"
            | "figcaption"
            | "address"
            | "center"
            | "dl"
            | "dt"
            | "dd"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "li"
            | "blockquote"
            | "pre"
            | "table"
            | "tr"
            | "td"
            | "th"
            | "hr"
            | "body"
            | "html"
    )
}

/// `language-x` / `lang-x` from a `class` attribute.
fn language(attrs: &str) -> String {
    attr(attrs, "class")
        .unwrap_or_default()
        .split_whitespace()
        .find_map(|c| {
            c.strip_prefix("language-")
                .or_else(|| c.strip_prefix("lang-"))
                .map(str::to_string)
        })
        .unwrap_or_default()
}

/// A link or image target; `<…>` when it has spaces or parentheses.
fn link_target(href: &str) -> String {
    if href.contains([' ', '(', ')']) {
        format!("<{}>", href.replace('>', "%3E"))
    } else {
        href.to_string()
    }
}

/// A fenced code block for `code`, with a fence longer than any backtick
/// run inside it.
fn fenced(lang: &str, code: &str) -> String {
    let code = code.strip_prefix('\n').unwrap_or(code).trim_end();
    let longest = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}{lang}\n{code}\n{fence}")
}

/// A GFM table; the first row is the header.
fn table_md(rows: &[Vec<String>]) -> Option<String> {
    let rows: Vec<&Vec<String>> = rows.iter().filter(|r| !r.is_empty()).collect();
    let cols = rows.iter().map(|r| r.len()).max()?;
    let line = |r: &Vec<String>| {
        let mut s = String::from("|");
        for i in 0..cols {
            let cell = r.get(i).map(String::as_str).unwrap_or("");
            s.push(' ');
            s.push_str(&cell.replace('\n', " "));
            s.push_str(" |");
        }
        s
    };
    let mut out = vec![line(rows[0])];
    out.push(format!("|{}", "---|".repeat(cols)));
    out.extend(rows[1..].iter().map(|r| line(r)));
    Some(out.join("\n"))
}

/// Escapes what would start a block construct at the start of a line.
fn escape_line_start(l: &str) -> String {
    let t = l.trim_start();
    let only = |c: char| !t.is_empty() && t.chars().all(|x| x == c);
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if t.starts_with("# ")
        || t == "#"
        || t.starts_with('>')
        || t.starts_with("- ")
        || t.starts_with("+ ")
        || only('-')
        || only('=')
    {
        format!("\\{t}")
    } else if digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ")) {
        format!("{}\\{}", &t[..digits], &t[digits..])
    } else {
        t.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(html: &str) -> String {
        html_to_markdown(html).unwrap_or_else(|| "<none>".into())
    }

    #[test]
    fn plain_or_colored_text_gives_none() {
        assert_eq!(html_to_markdown("just text"), None);
        // VS Code / terminal style: colored spans in a pre-wrap div
        let vscode = r#"<div style="color: #d4d4d4;font-family: Consolas;white-space: pre;"><div><span style="color: #569cd6;">let</span> x = 1;</div></div>"#;
        assert_eq!(html_to_markdown(vscode), None);
        assert_eq!(html_to_markdown("<p>one</p><p>two</p>"), None);
        // Windows Terminal copies its screen as HTML too
        let terminal = r#"<DIV style="display:inline-block;white-space:pre;background-color:#0C0C0C;font-family:'Cascadia Mono',monospace;font-size:12pt;padding:4px;"><SPAN style="color:#CCCCCC;background-color:#0C0C0C;">PS C:\&gt; ls *.md</SPAN><BR></DIV>"#;
        assert_eq!(html_to_markdown(terminal), None);
        // one spreadsheet cell is a value, not a table
        assert_eq!(
            html_to_markdown("<table><tr><td>42</td></tr></table>"),
            None
        );
        assert_eq!(md("<table><tr><td><b>42</b></td></tr></table>"), "**42**");
    }

    #[test]
    fn inline_styles() {
        assert_eq!(
            md("<p>a <b>bold</b> and <i>it</i> and <s>gone</s></p>"),
            "a **bold** and *it* and ~~gone~~"
        );
        assert_eq!(md("<p>x<strong> spaced </strong>y</p>"), "x **spaced** y");
        assert_eq!(
            md("<p>use <code>ls -la</code> here</p>"),
            "use `ls -la` here"
        );
        assert_eq!(md("<p><code>a`b</code></p>"), "``a`b``");
        assert_eq!(
            md(r#"<p><span style="font-weight:700">heavy</span></p>"#),
            "**heavy**"
        );
        assert_eq!(md("<p><b></b>empty</p><h1>H</h1>"), "empty\n\n# H");
    }

    #[test]
    fn google_docs_wrapper_is_not_bold() {
        let h = r#"<meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-1"><p dir="ltr"><span style="font-weight:400">plain </span><span style="font-weight:700">bold</span></p></b>"#;
        assert_eq!(md(h), "plain **bold**");
    }

    #[test]
    fn links_and_images() {
        assert_eq!(
            md(r#"<p>see <a href="https://x.y/a">the docs</a>.</p>"#),
            "see [the docs](https://x.y/a)."
        );
        assert_eq!(
            md(r##"<p><a href="#top">top</a> <b>x</b></p>"##),
            "top **x**"
        );
        assert_eq!(
            md(r#"<p><img alt="logo" src="https://x.y/l.png"></p>"#),
            "![logo](https://x.y/l.png)"
        );
        assert_eq!(
            md(r#"<p><a href="https://x.y/a b">t</a></p>"#),
            "[t](<https://x.y/a b>)"
        );
    }

    #[test]
    fn a_div_with_the_heading_role_is_a_heading() {
        assert_eq!(
            md(
                r#"<div class="r"><div aria-level="3" role="heading"><span>Title</span></div><div>Some <b>bold</b></div></div>"#
            ),
            "### Title\n\nSome **bold**"
        );
        // no aria-level: level 2; nested divs inside the heading
        assert_eq!(
            md(r#"<div role="heading"><div>A</div></div><p>b</p>"#),
            "## A\n\nb"
        );
        assert_eq!(md(r#"<div role="note">a</div><h1>t</h1>"#), "a\n\n# t");
    }

    #[test]
    fn headings_lists_and_quotes() {
        let h = "<h2>Title</h2><ul><li>one</li><li>two<ul><li>deep</li></ul></li></ul><ol start=\"3\"><li>c</li><li>d</li></ol><blockquote><p>q1</p><p>q2</p></blockquote>";
        assert_eq!(
            md(h),
            "## Title\n\n- one\n- two\n  - deep\n\n3. c\n4. d\n\n> q1\n>\n> q2"
        );
    }

    #[test]
    fn task_list() {
        let h = r#"<ul><li><input type="checkbox" checked disabled> done</li><li><input type="checkbox"> todo</li></ul>"#;
        assert_eq!(md(h), "- [x] done\n- [ ] todo");
    }

    #[test]
    fn code_blocks() {
        let h = r#"<p>Run:</p><pre><code class="language-sh">ls -la
echo &quot;hi&quot; &amp;&amp; exit</code></pre>"#;
        assert_eq!(md(h), "Run:\n\n```sh\nls -la\necho \"hi\" && exit\n```");
    }

    #[test]
    fn tables() {
        let h = "<table><tr><th>a</th><th>b|c</th></tr><tr><td><p>1</p></td><td><b>2</b></td></tr></table>";
        assert_eq!(md(h), "| a | b\\|c |\n|---|---|\n| 1 | **2** |");
    }

    #[test]
    fn word_lists() {
        let h = r#"<p class=MsoListParagraphCxSpFirst style='text-indent:-18.0pt;mso-list:l0 level1 lfo1'><![if !supportLists]><span style='font-family:Symbol;mso-list:Ignore'>·<span style='font:7.0pt "Times New Roman"'>&nbsp;&nbsp; </span></span><![endif]>first<o:p></o:p></p>
<p class=MsoListParagraphCxSpLast style='mso-list:l0 level2 lfo1'><span style='mso-list:Ignore'>o<span>&nbsp; </span></span>second</p>"#;
        assert_eq!(md(h), "- first\n  - second");
    }

    #[test]
    fn text_that_looks_like_markdown_is_escaped() {
        assert_eq!(
            md("<p>2 * 3 = 6 and a_b and _x_</p><h1>t</h1>"),
            "2 \\* 3 = 6 and a_b and \\_x_\n\n# t"
        );
        assert_eq!(
            md("<p># not a heading</p><p>1. not a list</p><h1>t</h1>"),
            "\\# not a heading\n\n1\\. not a list\n\n# t"
        );
    }

    #[test]
    fn line_breaks_and_entities() {
        assert_eq!(
            md("<p><b>a</b><br>b&nbsp;&amp;&#233;&#x4E2D;</p>"),
            "**a**\\\nb &é中"
        );
    }

    #[test]
    fn scripts_styles_and_comments_are_skipped() {
        let h =
            "<style>p{color:red}</style><!-- c --><script>var x = '<b>';</script><p><b>ok</b></p>";
        assert_eq!(md(h), "**ok**");
    }

    #[test]
    fn malformed_html_never_panics() {
        let bits = [
            "<",
            ">",
            "<b>",
            "</b>",
            "<i>",
            "</i>",
            "<a href=\"u\">",
            "</a>",
            "<p>",
            "</p>",
            "<ul>",
            "<li>",
            "</ul>",
            "<table>",
            "<tr>",
            "<td>",
            "</td>",
            "</table>",
            "<pre>",
            "</pre>",
            "<code>",
            "</code>",
            "&",
            "&amp",
            "&#",
            "&#x;",
            "text",
            " ",
            "\n",
            "é",
            "<!--",
            "-->",
            "<br>",
            "<img src=x>",
            "<span style='mso-list:Ignore'>",
            "</span>",
            "<h1>",
            "</h1>",
            "<blockquote>",
            "</blockquote>",
            "\"",
            "'",
            "<!x",
            "<style>",
        ];
        let mut seed = 0x9e37_79b9_u64;
        for _ in 0..20_000 {
            let mut s = String::new();
            for _ in 0..20 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                s.push_str(bits[(seed % bits.len() as u64) as usize]);
            }
            let _ = html_to_markdown(&s);
        }
    }
}
