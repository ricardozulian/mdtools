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
        strike: Style::new(Color::Reset, Color::Reset).with(attr::STRIKE),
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

/// Resolves a persisted theme name, defaulting to [`DOS_BLUE`].
pub fn by_name(name: &str) -> &'static Theme {
    match name {
        "Terminal" => &TERMINAL_NATIVE,
        _ => &DOS_BLUE,
    }
}
