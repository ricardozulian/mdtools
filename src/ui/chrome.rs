use crate::term::screen::Screen;
use crate::theme::Theme;
use crate::ui::menu::{MENUS, title_col};

pub fn draw_menubar(screen: &mut Screen, theme: &Theme, open: Option<usize>) {
    let (w, _) = screen.size();
    screen.fill(0, 0, w, " ", theme.menubar);
    for (i, def) in MENUS.iter().enumerate() {
        let x = title_col(i);
        let selected = open == Some(i);
        let (body, hot) = if selected {
            (theme.menu_sel, theme.menu_sel_hotkey)
        } else {
            (theme.menubar, theme.menubar_hotkey)
        };
        screen.put(x.saturating_sub(1), 0, " ", body);

        // Highlight the correct hotkey letter
        let mut current_x = x;
        let mut hot_done = false;
        for ch in def.title.chars() {
            let style = if !hot_done && ch.to_ascii_lowercase() == def.hotkey {
                hot_done = true;
                hot
            } else {
                body
            };
            current_x = screen.print(current_x, 0, &ch.to_string(), style);
        }
        screen.put(current_x, 0, " ", body);
    }
}

pub struct StatusInfo<'a> {
    pub message: Option<&'a str>,
    pub line: usize,
    pub col: usize,
    pub modified: bool,
    pub view_label: &'a str,
    pub eol_label: &'a str,
}

pub fn draw_status(screen: &mut Screen, theme: &Theme, info: &StatusInfo) {
    let (w, h) = screen.size();
    if h < 2 {
        return;
    }
    let y = h - 1;
    screen.fill(0, y, w, " ", theme.status);
    match info.message {
        Some(msg) => {
            screen.print(1, y, msg, theme.status);
        }
        None => {
            // key hints, DOS Edit style: highlighted key, plain caption
            let hints = [
                ("F10", "=Menu"),
                ("Ctrl+W", "=View"),
                ("Ctrl+F", "=Find"),
                ("Ctrl+S", "=Save"),
                ("Ctrl+Q", "=Quit"),
            ];
            let mut x = 1;
            for (key, caption) in hints {
                x = screen.print(x, y, key, theme.status_key);
                x = screen.print(x, y, caption, theme.status);
                x += 2;
            }
        }
    }
    let modified = if info.modified { "*" } else { " " };
    let right = format!(
        "{} │ {} │ {} │ Ln {}, Col {} ",
        modified, info.eol_label, info.view_label, info.line, info.col
    );
    let rw = right.chars().count() as u16;
    if rw < w {
        screen.print(w - rw, y, &right, theme.status);
    }
}
