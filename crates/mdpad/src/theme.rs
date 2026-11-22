//! Light and dark palettes for the page, the chrome and Markdown styles.

use eframe::egui::{Color32, Visuals};
use mdcore::md::highlight::Hl;

/// One complete palette.
#[derive(Clone, Copy, PartialEq)]
pub struct PadTheme {
    /// Persisted name ("Light"/"Dark").
    pub name: &'static str,
    /// True for the dark palette.
    pub dark: bool,
    /// Area around the page.
    pub desk: Color32,
    /// The page itself.
    pub page: Color32,
    /// Body text.
    pub text: Color32,
    /// Secondary text (markers, placeholders, status bar).
    pub muted: Color32,
    /// Selection background.
    pub selection: Color32,
    /// Caret color.
    pub caret: Color32,
    /// Headings.
    pub heading: Color32,
    /// Links.
    pub link: Color32,
    /// Inline code and code block text.
    pub code: Color32,
    /// Code backgrounds.
    pub code_bg: Color32,
    /// List markers, quote markers, table pipes.
    pub marker: Color32,
    /// Quote bars and rules.
    pub rule: Color32,
    /// Front matter and YAML keys.
    pub meta: Color32,
    /// HTML and comments.
    pub html: Color32,
    /// Italic text color (italics also use the italic face).
    pub italic: Color32,
}

/// Default light palette.
pub const LIGHT: PadTheme = PadTheme {
    name: "Light",
    dark: false,
    desk: Color32::from_rgb(0xEC, 0xEE, 0xF1),
    page: Color32::WHITE,
    text: Color32::from_rgb(0x1F, 0x23, 0x28),
    muted: Color32::from_rgb(0x6A, 0x73, 0x7D),
    selection: Color32::from_rgb(0xC8, 0xDD, 0xFA),
    caret: Color32::from_rgb(0x09, 0x69, 0xDA),
    heading: Color32::from_rgb(0x0B, 0x1F, 0x3A),
    link: Color32::from_rgb(0x09, 0x69, 0xDA),
    code: Color32::from_rgb(0xA3, 0x3B, 0x1F),
    code_bg: Color32::from_rgb(0xF3, 0xF4, 0xF6),
    marker: Color32::from_rgb(0x8A, 0x63, 0xD2),
    rule: Color32::from_rgb(0xD0, 0xD7, 0xDE),
    meta: Color32::from_rgb(0x1A, 0x7F, 0x37),
    html: Color32::from_rgb(0x8C, 0x95, 0x9F),
    italic: Color32::from_rgb(0xB3, 0x4D, 0x00),
};

/// Dark palette.
pub const DARK: PadTheme = PadTheme {
    name: "Dark",
    dark: true,
    desk: Color32::from_rgb(0x16, 0x18, 0x1B),
    page: Color32::from_rgb(0x1F, 0x22, 0x26),
    text: Color32::from_rgb(0xE1, 0xE4, 0xE8),
    muted: Color32::from_rgb(0x8B, 0x94, 0x9E),
    selection: Color32::from_rgb(0x26, 0x4F, 0x78),
    caret: Color32::from_rgb(0x58, 0xA6, 0xFF),
    heading: Color32::from_rgb(0xF0, 0xF3, 0xF6),
    link: Color32::from_rgb(0x58, 0xA6, 0xFF),
    code: Color32::from_rgb(0xFF, 0xA6, 0x57),
    code_bg: Color32::from_rgb(0x2A, 0x2E, 0x34),
    marker: Color32::from_rgb(0xBC, 0x8C, 0xFF),
    rule: Color32::from_rgb(0x3D, 0x44, 0x4D),
    meta: Color32::from_rgb(0x7E, 0xE7, 0x87),
    html: Color32::from_rgb(0x6E, 0x76, 0x81),
    italic: Color32::from_rgb(0xFF, 0xC2, 0x6E),
};

impl PadTheme {
    /// Palette by persisted name (Light is the default).
    pub fn by_name(name: &str) -> &'static PadTheme {
        if name == DARK.name { &DARK } else { &LIGHT }
    }

    /// egui visuals for the chrome around the page.
    pub fn visuals(&self) -> Visuals {
        let mut v = if self.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        v.selection.bg_fill = self.selection;
        v.panel_fill = self.desk;
        v
    }
}

/// Markup-view style for a highlight class: (color, bold, italic, underline, strike).
pub fn hl_style(t: &PadTheme, hl: Hl) -> (Color32, bool, bool, bool, bool) {
    match hl {
        Hl::Heading => (t.heading, true, false, false, false),
        Hl::Bold => (t.text, true, false, false, false),
        Hl::Italic => (t.italic, false, true, false, false),
        Hl::Strike => (t.muted, false, false, false, true),
        Hl::CodeSpan | Hl::CodeBlock => (t.code, false, false, false, false),
        Hl::Link => (t.link, false, false, true, false),
        Hl::ListMarker | Hl::QuoteMarker | Hl::Table => (t.marker, false, false, false, false),
        Hl::Rule => (t.rule, false, false, false, false),
        Hl::Html | Hl::YamlComment => (t.html, false, true, false, false),
        Hl::Meta => (t.meta, false, false, false, false),
        Hl::YamlKey => (t.meta, true, false, false, false),
    }
}
