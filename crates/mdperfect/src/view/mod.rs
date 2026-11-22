//! Editor view modes and formatted-view drawing.

/// Terminal drawing of the formatted view.
pub mod formatted;

/// Selects raw Markdown source or source-mapped formatted presentation.
pub use mdcore::editor::ViewMode;
