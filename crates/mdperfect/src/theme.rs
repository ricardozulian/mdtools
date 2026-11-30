//! Complete color and attribute palettes used by the renderer.

use crossterm::style::Color;

use crate::term::screen::{Style, attr};

/// A named set of style slots for every UI element.
#[derive(Clone, Copy)]
pub struct Theme {
    /// Stable display and configuration name.
    pub name: &'static str,
    /// Normal editor text.
    pub text: Style,
    /// Selected document text.
    pub selection: Style,
    /// Menu-bar background and labels.
    pub menubar: Style,
    /// Menu-bar accelerator letters.
    pub menubar_hotkey: Style,
    /// Selected dropdown item.
    pub menu_sel: Style,
    /// Accelerator letter in the selected dropdown item.
    pub menu_sel_hotkey: Style,
    /// Status-line background and text.
    pub status: Style,
    /// Shortcut labels in the status line.
    pub status_key: Style,
    /// Dialog interior text.
    pub dialog: Style,
    /// Dialog frame and title.
    pub dialog_border: Style,
    /// Unfocused dialog button.
    pub dialog_button: Style,
    /// Focused dialog button.
    pub dialog_button_focus: Style,
    /// Editable dialog field.
    pub input: Style,
    /// Dialog drop shadow.
    pub shadow: Style,
    /// Markdown-specific styles shared by both views.
    pub md: MdStyles,
}

/// Styles for markdown elements, used by both views.
#[derive(Clone, Copy)]
pub struct MdStyles {
    /// H1, H2, H3+ get progressively lighter treatment.
    pub heading1: Style,
    /// Second-level heading.
    pub heading2: Style,
    /// Third-level and deeper heading.
    pub heading3: Style,
    /// Strong emphasis.
    pub bold: Style,
    /// Emphasis.
    pub italic: Style,
    /// Strikethrough text.
    pub strike: Style,
    /// Inline code.
    pub code: Style,
    /// Fenced or indented code blocks.
    pub code_block: Style,
    /// Link text and destinations.
    pub link: Style,
    /// Markdown delimiter and list-marker syntax.
    pub marker: Style,
    /// Block quotes.
    pub quote: Style,
    /// Tables and table borders.
    pub table: Style,
    /// Horizontal rules.
    pub rule: Style,
    /// Raw HTML.
    pub html: Style,
    /// YAML metadata delimiters and values.
    pub meta: Style,
    /// YAML keys.
    pub yaml_key: Style,
    /// YAML comments.
    pub yaml_comment: Style,
}

/// Classic MS-DOS Edit look: grey on blue, grey chrome, red hotkeys.
pub const DOS_BLUE: Theme = Theme {
    name: "DOS Blue",
    text: Style::new(Color::Grey, Color::DarkBlue),
    selection: Style::new(Color::DarkBlue, Color::Grey),
    menubar: Style::new(Color::Black, Color::Grey),
    menubar_hotkey: Style::new(Color::DarkRed, Color::Grey),
    menu_sel: Style::new(Color::Grey, Color::Black),
    menu_sel_hotkey: Style::new(Color::Red, Color::Black),
    status: Style::new(Color::Black, Color::Grey),
    status_key: Style::new(Color::DarkRed, Color::Grey),
    dialog: Style::new(Color::Black, Color::Grey),
    dialog_border: Style::new(Color::Black, Color::Grey),
    dialog_button: Style::new(Color::Black, Color::Cyan),
    dialog_button_focus: Style::new(Color::White, Color::DarkGreen),
    input: Style::new(Color::White, Color::DarkBlue),
    shadow: Style::new(Color::Grey, Color::Black),
    md: MdStyles {
        heading1: Style::new(Color::White, Color::DarkBlue).with(attr::BOLD | attr::UNDERLINE),
        heading2: Style::new(Color::Yellow, Color::DarkBlue).with(attr::BOLD),
        heading3: Style::new(Color::Cyan, Color::DarkBlue).with(attr::BOLD),
        bold: Style::new(Color::White, Color::DarkBlue).with(attr::BOLD),
        // distinct color: conhost and some fonts cannot render italics
        italic: Style::new(
            Color::Rgb {
                r: 255,
                g: 210,
                b: 60,
            },
            Color::DarkBlue,
        )
        .with(attr::ITALIC),
        strike: Style::new(Color::DarkGrey, Color::DarkBlue).with(attr::STRIKE),
        code: Style::new(Color::Yellow, Color::DarkBlue),
        code_block: Style::new(Color::Yellow, Color::DarkBlue),
        link: Style::new(Color::Cyan, Color::DarkBlue).with(attr::UNDERLINE),
        marker: Style::new(Color::Yellow, Color::DarkBlue).with(attr::BOLD),
        quote: Style::new(Color::Cyan, Color::DarkBlue),
        table: Style::new(Color::Cyan, Color::DarkBlue),
        rule: Style::new(Color::DarkGrey, Color::DarkBlue),
        html: Style::new(Color::DarkGrey, Color::DarkBlue),
        meta: Style::new(Color::Green, Color::DarkBlue),
        yaml_key: Style::new(Color::Cyan, Color::DarkBlue).with(attr::BOLD),
        yaml_comment: Style::new(Color::DarkGrey, Color::DarkBlue).with(attr::ITALIC),
    },
};

/// Blends with the user's terminal colors; emphasis via attributes.
pub const TERMINAL_NATIVE: Theme = Theme {
    name: "Terminal",
    text: Style::new(Color::Reset, Color::Reset),
    selection: Style::new(Color::Reset, Color::Reset).with(attr::REVERSE),
    menubar: Style::new(Color::Reset, Color::Reset).with(attr::REVERSE),
    menubar_hotkey: Style::new(Color::Reset, Color::Reset).with(attr::REVERSE | attr::BOLD),
    menu_sel: Style::new(Color::Reset, Color::Reset),
    menu_sel_hotkey: Style::new(Color::Reset, Color::Reset).with(attr::BOLD),
    status: Style::new(Color::Reset, Color::Reset).with(attr::REVERSE),
    status_key: Style::new(Color::Reset, Color::Reset).with(attr::REVERSE | attr::BOLD),
    dialog: Style::new(Color::Reset, Color::Reset).with(attr::REVERSE),
    dialog_border: Style::new(Color::Reset, Color::Reset).with(attr::REVERSE),
    dialog_button: Style::new(Color::Reset, Color::Reset),
    dialog_button_focus: Style::new(Color::Reset, Color::Reset).with(attr::BOLD | attr::UNDERLINE),
    input: Style::new(Color::Reset, Color::Reset),
    shadow: Style::new(Color::Reset, Color::Reset).with(attr::DIM),
    md: MdStyles {
        heading1: Style::new(Color::Reset, Color::Reset).with(attr::BOLD | attr::UNDERLINE),
        heading2: Style::new(Color::Yellow, Color::Reset).with(attr::BOLD),
        heading3: Style::new(Color::Cyan, Color::Reset).with(attr::BOLD),
        bold: Style::new(Color::Reset, Color::Reset).with(attr::BOLD),
        // distinct color: not every terminal/font renders italics
        italic: Style::new(Color::Magenta, Color::Reset).with(attr::ITALIC),
        strike: Style::new(Color::DarkGrey, Color::Reset).with(attr::STRIKE),
        code: Style::new(Color::Yellow, Color::Reset),
        code_block: Style::new(Color::Yellow, Color::Reset),
        link: Style::new(Color::Cyan, Color::Reset).with(attr::UNDERLINE),
        marker: Style::new(Color::Yellow, Color::Reset).with(attr::BOLD),
        quote: Style::new(Color::Cyan, Color::Reset),
        table: Style::new(Color::Cyan, Color::Reset),
        rule: Style::new(Color::Reset, Color::Reset).with(attr::DIM),
        html: Style::new(Color::Reset, Color::Reset).with(attr::DIM),
        meta: Style::new(Color::Green, Color::Reset),
        yaml_key: Style::new(Color::Cyan, Color::Reset).with(attr::BOLD),
        yaml_comment: Style::new(Color::Reset, Color::Reset).with(attr::DIM | attr::ITALIC),
    },
};

/// Resolves a persisted theme name, defaulting to [`dos_blue`].
pub fn by_name(name: &str) -> &'static Theme {
    match name {
        "Terminal" => &TERMINAL_NATIVE,
        _ => dos_blue(),
    }
}

/// [`DOS_BLUE`] with fixed colors. The 16 named colors come from the
/// terminal's palette, and a terminal theme can change them: on a light
/// theme "grey" is often a dark color, and the text became dark on blue.
/// True-color terminals get the VGA colors as RGB; the others get the
/// nearest colors of the 256-color cube, which themes leave unchanged.
pub fn dos_blue() -> &'static Theme {
    static FIXED: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
    FIXED.get_or_init(|| {
        let truecolor = cfg!(windows)
            || std::env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit");
        fixed(&DOS_BLUE, truecolor)
    })
}

fn fixed(t: &Theme, truecolor: bool) -> Theme {
    let s = |s: Style| Style {
        fg: fixed_color(s.fg, truecolor),
        bg: fixed_color(s.bg, truecolor),
        attrs: s.attrs,
    };
    let m = &t.md;
    Theme {
        name: t.name,
        text: s(t.text),
        selection: s(t.selection),
        menubar: s(t.menubar),
        menubar_hotkey: s(t.menubar_hotkey),
        menu_sel: s(t.menu_sel),
        menu_sel_hotkey: s(t.menu_sel_hotkey),
        status: s(t.status),
        status_key: s(t.status_key),
        dialog: s(t.dialog),
        dialog_border: s(t.dialog_border),
        dialog_button: s(t.dialog_button),
        dialog_button_focus: s(t.dialog_button_focus),
        input: s(t.input),
        shadow: s(t.shadow),
        md: MdStyles {
            heading1: s(m.heading1),
            heading2: s(m.heading2),
            heading3: s(m.heading3),
            bold: s(m.bold),
            italic: s(m.italic),
            strike: s(m.strike),
            code: s(m.code),
            code_block: s(m.code_block),
            link: s(m.link),
            marker: s(m.marker),
            quote: s(m.quote),
            table: s(m.table),
            rule: s(m.rule),
            html: s(m.html),
            meta: s(m.meta),
            yaml_key: s(m.yaml_key),
            yaml_comment: s(m.yaml_comment),
        },
    }
}

/// A named color as its VGA value: RGB, or the 256-color cube index.
fn fixed_color(c: Color, truecolor: bool) -> Color {
    // VGA levels: 0, 85, 170, 255 (cube levels 0, 1, 3, 5)
    let (r, g, b) = match c {
        Color::Black => (0, 0, 0),
        Color::DarkBlue => (0, 0, 170),
        Color::DarkGreen => (0, 170, 0),
        Color::DarkCyan => (0, 170, 170),
        Color::DarkRed => (170, 0, 0),
        Color::DarkMagenta => (170, 0, 170),
        Color::DarkYellow => (170, 85, 0),
        Color::Grey => (170, 170, 170),
        Color::DarkGrey => (85, 85, 85),
        Color::Blue => (85, 85, 255),
        Color::Green => (85, 255, 85),
        Color::Cyan => (85, 255, 255),
        Color::Red => (255, 85, 85),
        Color::Magenta => (255, 85, 255),
        Color::Yellow => (255, 255, 85),
        Color::White => (255, 255, 255),
        Color::Rgb { r, g, b } => (r, g, b),
        other => return other,
    };
    if truecolor {
        return Color::Rgb { r, g, b };
    }
    // nearest level of the cube: 0, 95, 135, 175, 215, 255
    let level = |v: u8| -> u8 {
        const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
        (0..6u8)
            .min_by_key(|&i| (LEVELS[i as usize] as i16 - v as i16).abs())
            .unwrap_or(0)
    };
    Color::AnsiValue(16 + 36 * level(r) + 6 * level(g) + level(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dos_blue_uses_no_palette_color() {
        for truecolor in [true, false] {
            let t = fixed(&DOS_BLUE, truecolor);
            for st in [t.text, t.menubar, t.status, t.md.italic, t.md.table] {
                for c in [st.fg, st.bg] {
                    let ok = if truecolor {
                        matches!(c, Color::Rgb { .. })
                    } else {
                        matches!(c, Color::AnsiValue(16..=231))
                    };
                    assert!(ok, "{c:?} (truecolor {truecolor})");
                }
            }
        }
        // grey text on dark blue, in the cube
        let t = fixed(&DOS_BLUE, false);
        assert_eq!(t.text.fg, Color::AnsiValue(145));
        assert_eq!(t.text.bg, Color::AnsiValue(19));
    }
}
