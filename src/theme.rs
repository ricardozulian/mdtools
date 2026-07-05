use crossterm::style::Color;

use crate::term::screen::{attr, Style};

/// A named set of style slots for every UI element.
#[derive(Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    pub text: Style,
    pub selection: Style,
    pub menubar: Style,
    pub menubar_hotkey: Style,
    pub menu_sel: Style,
    pub menu_sel_hotkey: Style,
    pub status: Style,
    pub status_key: Style,
    pub dialog: Style,
    pub dialog_border: Style,
    pub dialog_button: Style,
    pub dialog_button_focus: Style,
    pub input: Style,
    pub shadow: Style,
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
};

pub fn by_name(name: &str) -> &'static Theme {
    match name {
        "Terminal" => &TERMINAL_NATIVE,
        _ => &DOS_BLUE,
    }
}
