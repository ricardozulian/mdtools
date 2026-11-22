//! Editor view modes and formatted-view state.

/// Cached formatted Markdown view.
pub mod formatted;

/// Selects raw Markdown source or source-mapped formatted presentation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    /// Raw Markdown with syntax highlighting.
    Markup,
    /// Rendered Markdown with supported edits mapped back to source.
    Formatted,
}
