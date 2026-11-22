//! Double-buffered terminal screen with Unicode-width-aware cell handling.
//!
//! Wide graphemes occupy a leading cell plus continuation cells. Overwriting
//! either half clears the complete previous grapheme to avoid display debris.

use std::io::{self, Write};

use crossterm::{
    cursor, queue,
    style::{Attribute, Color, Print, SetAttribute, SetBackgroundColor, SetForegroundColor},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Bit flags for terminal text attributes.
pub mod attr {
    /// Bold or increased-intensity text.
    pub const BOLD: u8 = 1;
    /// Italic text where supported.
    pub const ITALIC: u8 = 1 << 1;
    /// Underlined text.
    pub const UNDERLINE: u8 = 1 << 2;
    /// Swapped foreground and background colors.
    pub const REVERSE: u8 = 1 << 3;
    /// Dim or decreased-intensity text.
    pub const DIM: u8 = 1 << 4;
    /// Struck-through text where supported.
    pub const STRIKE: u8 = 1 << 5;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
/// Foreground, background, and text attributes for a terminal cell.
pub struct Style {
    /// Foreground color.
    pub fg: Color,
    /// Background color.
    pub bg: Color,
    /// Combined [`attr`] flags.
    pub attrs: u8,
}

impl Style {
    /// Creates an attribute-free style with the supplied colors.
    pub const fn new(fg: Color, bg: Color) -> Self {
        Style { fg, bg, attrs: 0 }
    }

    /// Returns the style with additional attribute flags enabled.
    pub const fn with(self, attrs: u8) -> Self {
        Style {
            fg: self.fg,
            bg: self.bg,
            attrs: self.attrs | attrs,
        }
    }
}

/// One terminal cell. `sym` is a full grapheme cluster; an empty `sym`
/// marks the continuation half of a double-width grapheme.
#[derive(Clone, PartialEq)]
struct Cell {
    sym: String,
    style: Style,
}

impl Cell {
    fn blank(style: Style) -> Self {
        Cell {
            sym: " ".into(),
            style,
        }
    }

    fn is_continuation(&self) -> bool {
        self.sym.is_empty()
    }
}

/// Double-buffered cell grid: draw into the back buffer, `flush` diffs
/// against what is on the terminal and emits minimal updates.
/// This is the only type in the program that writes to stdout.
pub struct Screen {
    w: u16,
    h: u16,
    cells: Vec<Cell>,
    prev: Vec<Cell>,
    prev_valid: bool,
    cursor: Option<(u16, u16)>,
}

impl Screen {
    /// Creates blank front and back buffers for a terminal of `w` by `h` cells.
    pub fn new(w: u16, h: u16) -> Self {
        let blank = Cell::blank(Style::new(Color::Reset, Color::Reset));
        let n = w as usize * h as usize;
        Screen {
            w,
            h,
            cells: vec![blank.clone(); n],
            prev: vec![blank; n],
            prev_valid: false,
            cursor: None,
        }
    }

    /// Returns the current terminal dimensions in cells.
    pub fn size(&self) -> (u16, u16) {
        (self.w, self.h)
    }

    /// Recreates the buffers for a new terminal size.
    pub fn resize(&mut self, w: u16, h: u16) {
        *self = Screen::new(w, h);
    }

    /// Sets the hardware cursor target, or hides it with `None`.
    pub fn set_cursor(&mut self, pos: Option<(u16, u16)>) {
        self.cursor = pos;
    }

    fn idx(&self, x: u16, y: u16) -> usize {
        y as usize * self.w as usize + x as usize
    }

    /// Put a single grapheme at (x, y), keeping wide-char halves consistent.
    pub fn put(&mut self, x: u16, y: u16, sym: &str, style: Style) {
        if x >= self.w || y >= self.h {
            return;
        }
        let i = self.idx(x, y);
        // overwriting the right half of a wide grapheme damages its left half
        if self.cells[i].is_continuation() && x > 0 {
            self.cells[i - 1] = Cell::blank(self.cells[i - 1].style);
        }
        // overwriting the left half damages the right half
        if self.cells[i].sym.width() == 2 && x + 1 < self.w {
            let right = self.idx(x + 1, y);
            self.cells[right] = Cell::blank(self.cells[right].style);
        }
        let gw = sym.width().max(1) as u16;
        if gw == 2 {
            if x + 1 >= self.w {
                self.cells[i] = Cell::blank(style);
                return;
            }
            let right = self.idx(x + 1, y);
            if self.cells[right].sym.width() == 2 && x + 2 < self.w {
                let after = self.idx(x + 2, y);
                self.cells[after] = Cell::blank(self.cells[after].style);
            }
            self.cells[right] = Cell {
                sym: String::new(),
                style,
            };
        }
        self.cells[i] = Cell {
            sym: sym.to_string(),
            style,
        };
    }

    /// Print a string starting at (x, y), clipped to the row. Returns the
    /// column after the last cell written. Caller expands tabs beforehand.
    pub fn print(&mut self, x: u16, y: u16, s: &str, style: Style) -> u16 {
        let mut cx = x;
        for g in s.graphemes(true) {
            if cx >= self.w {
                break;
            }
            let gw = g.width().max(1) as u16;
            self.put(cx, y, g, style);
            cx += gw;
        }
        cx
    }

    /// Fills the half-open horizontal range `x0..x1` with one grapheme.
    pub fn fill(&mut self, x0: u16, y: u16, x1: u16, sym: &str, style: Style) {
        for x in x0..x1.min(self.w) {
            self.put(x, y, sym, style);
        }
    }

    /// Recolor a cell without changing its grapheme (DOS-style drop shadows).
    pub fn shade(&mut self, x: u16, y: u16, style: Style) {
        if x >= self.w || y >= self.h {
            return;
        }
        let i = self.idx(x, y);
        self.cells[i].style = style;
    }

    /// Flushes changed cells and the requested cursor state to `out`.
    pub fn flush(&mut self, out: &mut impl Write) -> io::Result<()> {
        queue!(out, cursor::Hide)?;
        let mut cur_style: Option<Style> = None;
        let mut cur_pos: Option<(u16, u16)> = None;
        for y in 0..self.h {
            let mut x = 0;
            while x < self.w {
                let i = self.idx(x, y);
                let cell = &self.cells[i];
                if cell.is_continuation() || (self.prev_valid && *cell == self.prev[i]) {
                    x += 1;
                    continue;
                }
                if cur_pos != Some((x, y)) {
                    queue!(out, cursor::MoveTo(x, y))?;
                }
                if cur_style != Some(cell.style) {
                    queue_style(out, cell.style)?;
                    cur_style = Some(cell.style);
                }
                queue!(out, Print(&cell.sym))?;
                let gw = cell.sym.width().max(1) as u16;
                x += gw;
                cur_pos = Some((x, y));
            }
        }
        self.prev.clone_from(&self.cells);
        self.prev_valid = true;
        if let Some((x, y)) = self.cursor {
            queue!(out, cursor::MoveTo(x, y), cursor::Show)?;
        }
        out.flush()
    }

    /// Test helper: the grapheme at a cell (continuations show as "").
    #[cfg(test)]
    pub fn sym_at(&self, x: u16, y: u16) -> &str {
        &self.cells[y as usize * self.w as usize + x as usize].sym
    }

    /// Test helper: a row's visible text.
    #[cfg(test)]
    pub fn row_text(&self, y: u16) -> String {
        (0..self.w).map(|x| self.sym_at(x, y).to_string()).collect()
    }
}

fn queue_style(out: &mut impl Write, st: Style) -> io::Result<()> {
    queue!(
        out,
        SetAttribute(Attribute::Reset),
        SetForegroundColor(st.fg),
        SetBackgroundColor(st.bg)
    )?;
    let map = [
        (attr::BOLD, Attribute::Bold),
        (attr::ITALIC, Attribute::Italic),
        (attr::UNDERLINE, Attribute::Underlined),
        (attr::REVERSE, Attribute::Reverse),
        (attr::DIM, Attribute::Dim),
        (attr::STRIKE, Attribute::CrossedOut),
    ];
    for (bit, a) in map {
        if st.attrs & bit != 0 {
            queue!(out, SetAttribute(a))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ST: Style = Style::new(Color::Reset, Color::Reset);

    #[test]
    fn print_clips_at_width() {
        let mut s = Screen::new(5, 2);
        let end = s.print(3, 0, "abcdef", ST);
        assert_eq!(end, 5);
        assert_eq!(s.sym_at(3, 0), "a");
        assert_eq!(s.sym_at(4, 0), "b");
        assert_eq!(s.row_text(0), "   ab");
    }

    #[test]
    fn wide_grapheme_takes_two_cells() {
        let mut s = Screen::new(6, 1);
        s.print(0, 0, "a日b", ST);
        assert_eq!(s.sym_at(0, 0), "a");
        assert_eq!(s.sym_at(1, 0), "日");
        assert_eq!(s.sym_at(2, 0), ""); // continuation
        assert_eq!(s.sym_at(3, 0), "b");
    }

    #[test]
    fn overwriting_half_of_wide_char_blanks_other_half() {
        let mut s = Screen::new(6, 1);
        s.print(0, 0, "日", ST);
        s.put(1, 0, "x", ST);
        assert_eq!(s.sym_at(0, 0), " ");
        assert_eq!(s.sym_at(1, 0), "x");
        s.print(0, 0, "日", ST);
        s.put(0, 0, "y", ST);
        assert_eq!(s.sym_at(0, 0), "y");
        assert_eq!(s.sym_at(1, 0), " ");
    }

    #[test]
    fn wide_char_clipped_at_right_edge_becomes_space() {
        let mut s = Screen::new(3, 1);
        s.print(2, 0, "日", ST);
        assert_eq!(s.sym_at(2, 0), " ");
    }
}
