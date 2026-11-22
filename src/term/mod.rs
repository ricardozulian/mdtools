//! Terminal event translation and double-buffered screen output.

/// Converts crossterm events into editor actions.
pub mod input;
/// Maintains and flushes a styled terminal cell grid.
pub mod screen;
