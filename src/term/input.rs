use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    Home,
    End,
    PageUp,
    PageDown,
    DocHome,
    DocEnd,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    None,
    Insert(char),
    Enter,
    Tab,
    Backspace,
    Delete,
    Move { motion: Motion, select: bool },
    Undo,
    Redo,
    SelectAll,
    Cut,
    Copy,
    Paste,
    /// F10 -> Menu(None); Alt+letter -> Menu(Some(letter))
    Menu(Option<char>),
    ToggleView,
    Save,
    Quit,
    Escape,
    Resize(u16, u16),
}

pub fn translate(ev: &Event) -> Action {
    match ev {
        Event::Resize(w, h) => Action::Resize(*w, *h),
        Event::Key(k) if k.kind != KeyEventKind::Release => translate_key(k),
        _ => Action::None,
    }
}

fn translate_key(k: &KeyEvent) -> Action {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let shift = k.modifiers.contains(KeyModifiers::SHIFT);

    let motion = |plain: Motion, with_ctrl: Motion| Action::Move {
        motion: if ctrl { with_ctrl } else { plain },
        select: shift,
    };

    match k.code {
        KeyCode::F(10) => Action::Menu(None),
        KeyCode::Char(c) if alt && !ctrl && c.is_ascii_alphabetic() => {
            Action::Menu(Some(c.to_ascii_lowercase()))
        }
        KeyCode::Left => motion(Motion::Left, Motion::WordLeft),
        KeyCode::Right => motion(Motion::Right, Motion::WordRight),
        KeyCode::Up => motion(Motion::Up, Motion::Up),
        KeyCode::Down => motion(Motion::Down, Motion::Down),
        KeyCode::Home => motion(Motion::Home, Motion::DocHome),
        KeyCode::End => motion(Motion::End, Motion::DocEnd),
        KeyCode::PageUp => motion(Motion::PageUp, Motion::PageUp),
        KeyCode::PageDown => motion(Motion::PageDown, Motion::PageDown),
        KeyCode::Enter => Action::Enter,
        KeyCode::Tab => Action::Tab,
        KeyCode::Backspace => Action::Backspace,
        KeyCode::Delete if shift => Action::Cut, // DOS classic
        KeyCode::Delete => Action::Delete,
        KeyCode::Insert if ctrl => Action::Copy, // DOS classic
        KeyCode::Insert if shift => Action::Paste, // DOS classic
        KeyCode::Esc => Action::Escape,
        KeyCode::Char(c) if ctrl => match c.to_ascii_lowercase() {
            'z' => Action::Undo,
            'y' => Action::Redo,
            'a' => Action::SelectAll,
            'x' => Action::Cut,
            'c' => Action::Copy,
            'v' => Action::Paste,
            's' => Action::Save,
            'q' => Action::Quit,
            'w' => Action::ToggleView,
            _ => Action::None,
        },
        KeyCode::Char(c) => Action::Insert(c),
        _ => Action::None,
    }
}
