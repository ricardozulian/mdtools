//! Platform-neutral editor actions translated from terminal input events.

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
/// Logical caret motions independent of terminal key codes.
pub enum Motion {
    /// Move one visible grapheme left.
    Left,
    /// Move one visible grapheme right.
    Right,
    /// Move one visual line up.
    Up,
    /// Move one visual line down.
    Down,
    /// Move to the previous word boundary.
    WordLeft,
    /// Move to the next word boundary.
    WordRight,
    /// Move to the beginning of the logical or visual line.
    Home,
    /// Move to the end of the logical or visual line.
    End,
    /// Move one viewport upward.
    PageUp,
    /// Move one viewport downward.
    PageDown,
    /// Move to the beginning of the document.
    DocHome,
    /// Move to the end of the document.
    DocEnd,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
/// Semantic input consumed by the editor state machine.
pub enum Action {
    /// Ignore an event that has no editor meaning.
    None,
    /// Insert one Unicode scalar value.
    Insert(char),
    /// Activate or insert a line/paragraph break.
    Enter,
    /// Move focus or insert a tab according to context.
    Tab,
    /// Remove content before the caret.
    Backspace,
    /// Remove content after the caret.
    Delete,
    /// Move the caret, optionally extending the selection.
    Move {
        /// Requested logical motion.
        motion: Motion,
        /// Whether the existing anchor should extend the selection.
        select: bool,
    },
    /// Undo the latest edit group.
    Undo,
    /// Redo the latest reverted edit group.
    Redo,
    /// Select the complete document.
    SelectAll,
    /// Cut the current selection.
    Cut,
    /// Copy the current selection.
    Copy,
    /// Paste clipboard text.
    Paste,
    /// Open the menu bar; `None` means F10 and `Some` carries an Alt hotkey.
    Menu(Option<char>),
    /// Switch between markup and formatted views.
    ToggleView,
    /// Save to the current path.
    Save,
    /// Request application exit.
    Quit,
    /// Cancel the current mode, dialog, menu, or selection.
    Escape,
    /// Resize the terminal viewport to `(width, height)` cells.
    Resize(u16, u16),
    /// Open the Find dialog.
    Find,
    /// Open the Replace dialog.
    ReplaceDlg,
    /// Repeat the most recent search.
    FindNext,
    /// Toggle bold formatting.
    Bold,
    /// Toggle italic formatting.
    Italic,
    /// Handle a left-button press; Shift extends the selection.
    Click {
        /// Terminal column.
        x: u16,
        /// Terminal row.
        y: u16,
        /// Whether to extend the current selection.
        select: bool,
    },
    /// Extend a mouse selection to a terminal cell.
    Drag {
        /// Terminal column.
        x: u16,
        /// Terminal row.
        y: u16,
    },
    /// Scroll by rows; positive values scroll down.
    Wheel(i16),
}

/// Converts a crossterm event into one semantic editor action.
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
