//! View geometry: how a front end lays the document out and where the caret
//! can go. The editing rules in [`crate::editor`] ask a geometry these
//! questions; each front end (terminal cells, GUI pixels) answers them with
//! its own layout.

use std::ops::Range;

use crate::buffer::TextBuffer;
use crate::md::model::DocBlocks;

/// Terminal-cell geometries (formatted and markup) and column helpers.
pub mod cells;

/// View-dependent caret geometry for one view of the document.
///
/// Contract: [`crate::editor::Editor::exec`] calls [`Geometry::sync`] once at
/// the start of every command and asks its questions only *before* the
/// command's single buffer mutation, so the geometry always describes the
/// buffer state it was synced to.
///
/// The horizontal unit of `caret_x`/`goal_x` belongs to the geometry
/// (terminal cells, logical pixels); the editor only stores and returns it.
pub trait Geometry {
    /// Brings the geometry up to date with this buffer and its parsed blocks
    /// (doc.splice says which blocks changed since the previous version).
    fn sync(&mut self, buffer: &TextBuffer, doc: &DocBlocks);
    /// Canonical reachable caret position for `offset` (concealed syntax
    /// resolves by the boundary rule). Identity in markup geometries.
    fn snap(&mut self, buffer: &TextBuffer, offset: usize) -> usize;
    /// Next reachable caret position right of `offset` (or `offset`).
    fn next_caret(&mut self, buffer: &TextBuffer, offset: usize) -> usize;
    /// Previous reachable caret position left of `offset` (or `offset`).
    fn prev_caret(&mut self, buffer: &TextBuffer, offset: usize) -> usize;
    /// Source bytes of the visible grapheme that ends at the caret on its
    /// visual row — what Backspace removes.
    fn grapheme_before(&mut self, buffer: &TextBuffer, caret: usize) -> Option<Range<usize>>;
    /// Source bytes of the visible grapheme that starts at the caret on its
    /// visual row — what Delete removes.
    fn grapheme_after(&mut self, buffer: &TextBuffer, caret: usize) -> Option<Range<usize>>;
    /// Start of the caret's visual row (Home).
    fn row_start(&mut self, buffer: &TextBuffer, caret: usize) -> usize;
    /// End of the caret's visual row (End).
    fn row_end(&mut self, buffer: &TextBuffer, caret: usize) -> usize;
    /// Horizontal caret position, used as the goal for vertical moves.
    fn caret_x(&mut self, buffer: &TextBuffer, caret: usize) -> f32;
    /// Caret position `rows` visual rows up (negative) or down (positive),
    /// as close to `goal_x` as possible; skips rows the caret cannot enter.
    fn vertical(&mut self, buffer: &TextBuffer, caret: usize, goal_x: f32, rows: isize) -> usize;
    /// Rows in one page (PageUp/PageDown).
    fn page_rows(&self) -> usize;
}
