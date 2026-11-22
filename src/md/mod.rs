//! Markdown parsing, source highlighting, formatted layout, and YAML support.

/// Source-view Markdown syntax highlighting.
pub mod highlight;
/// Formatted-view visual layout and bidirectional source mapping.
pub mod layout;
/// CommonMark/GFM parser model used by formatted layout.
pub mod parse;
/// Lightweight YAML/front-matter syntax highlighting.
pub mod yaml;
