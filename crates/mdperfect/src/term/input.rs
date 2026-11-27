//! Platform-neutral editor actions translated from terminal input events.

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

/// Logical caret motions, shared with the editing core.
pub use mdcore::editor::Motion;

#[derive(Clone, PartialEq, Eq, Debug)]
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
    /// Text the terminal pasted (bracketed paste: Ctrl+Shift+V, a right
    /// click, or a paste over SSH).
    PasteText(String),
    /// Copy the code block at the caret.
    CopyBlock,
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
        Event::Key(k) if k.kind != KeyEventKind::Release => {
            let action = translate_key(k);
            if matches!(action, Action::Cut | Action::Copy | Action::Paste)
                || k.code == KeyCode::Insert
            {
                crate::clipboard::trace(|| {
                    format!("key {:?} {:?} -> {action:?}", k.code, k.modifiers)
                });
            }
            action
        }
        Event::Mouse(m) => translate_mouse(m),
        Event::Paste(text) => {
            crate::clipboard::trace(|| {
                format!("terminal paste {}", crate::clipboard::preview(Some(text)))
            });
            Action::PasteText(text.clone())
        }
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
            'e' => Action::CopyBlock,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_paste_is_one_action() {
        let ev = Event::Paste("ls -la\ncd /tmp".into());
        assert_eq!(translate(&ev), Action::PasteText("ls -la\ncd /tmp".into()));
    }

    #[test]
    fn ctrl_e_copies_the_code_block() {
        let ev = Event::Key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL));
        assert_eq!(translate(&ev), Action::CopyBlock);
    }
}
