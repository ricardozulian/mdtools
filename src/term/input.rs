use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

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
    Move {
        motion: Motion,
        select: bool,
    },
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
    Find,
    ReplaceDlg,
    FindNext,
    Bold,
    Italic,
    /// Left button press; select extends the selection (Shift+click)
    Click {
        x: u16,
        y: u16,
        select: bool,
    },
    Drag {
        x: u16,
        y: u16,
    },
    /// Positive scrolls down
    Wheel(i16),
}

pub fn translate(ev: &Event) -> Action {
    match ev {
        Event::Resize(w, h) => Action::Resize(*w, *h),
        Event::Key(k) if k.kind != KeyEventKind::Release => translate_key(k),
        Event::Mouse(m) => translate_mouse(m),
        _ => Action::None,
    }
}

fn translate_mouse(m: &MouseEvent) -> Action {
    match m.kind {
        MouseEventKind::Down(MouseButton::Left) => Action::Click {
            x: m.column,
            y: m.row,
            select: m.modifiers.contains(KeyModifiers::SHIFT),
        },
        MouseEventKind::Drag(MouseButton::Left) => Action::Drag {
            x: m.column,
            y: m.row,
        },
        MouseEventKind::ScrollUp => Action::Wheel(-3),
        MouseEventKind::ScrollDown => Action::Wheel(3),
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
        KeyCode::F(3) => Action::FindNext,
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
        // Ctrl+I and Tab share a byte on legacy terminals; when the
        // terminal reports the modifier (Windows console, kitty protocol)
        // treat it as italic
        KeyCode::Tab if ctrl => Action::Italic,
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
            'f' => Action::Find,
            'r' => Action::ReplaceDlg,
            'l' => Action::FindNext, // Borland/WordStar "search again"
            'b' => Action::Bold,
            'i' => Action::Italic,
            _ => Action::None,
        },
        KeyCode::Char(c) => Action::Insert(c),
        _ => Action::None,
    }
}
