//! What the editor widget needs from a view (markup or formatted).

use std::ops::Range;

use eframe::egui::{Painter, Pos2, Rect, Vec2};
use mdcore::buffer::TextBuffer;
use mdcore::geometry::Geometry;
use mdcore::md::model::DocBlocks;

use crate::theme::PadTheme;

/// A scrollable, virtualized page of items (lines or blocks) that is also
/// the caret geometry of its view. Coordinates are "content" coordinates:
/// x from the text column's left edge, y from the document top.
pub trait PageView: Geometry {
    /// Changes the inputs that affect every item's layout.
    fn configure(&mut self, text_width: f32, theme: &PadTheme, yaml: bool, font_size: f32);
    /// Drops all the cached layout (the fonts changed).
    fn reset_layout(&mut self);
    /// The cached galleys (tests: they must match the current fonts).
    #[cfg(test)]
    fn cached_galleys(&self) -> Vec<std::sync::Arc<eframe::egui::Galley>>;
    /// Brings the item index up to date with the buffer.
    fn refresh(&mut self, buffer: &TextBuffer, doc: &DocBlocks);
    /// Height of one body text row.
    fn row_height(&self) -> f32;
    /// Sets the rows in one page (PageUp/PageDown).
    fn set_page_rows(&mut self, rows: usize);
    /// Total content height.
    fn total_height(&mut self) -> f32;
    /// Number of items.
    fn item_count(&self) -> usize;
    /// Top y of item `i`.
    fn item_top(&mut self, i: usize) -> f32;
    /// Item at content y.
    fn item_at_y(&mut self, y: f32) -> usize;
    /// Paints item `i` with the text column origin at `origin` (screen).
    fn paint_item(
        &mut self,
        buffer: &TextBuffer,
        i: usize,
        painter: &Painter,
        origin: Pos2,
        sel: Option<&Range<usize>>,
    );
    /// Caret rectangle of `offset` in content coordinates.
    fn caret_rect(&mut self, buffer: &TextBuffer, offset: usize) -> Rect;
    /// Source offset under a content point.
    fn offset_at_point(&mut self, buffer: &TextBuffer, p: Vec2) -> usize;
}
