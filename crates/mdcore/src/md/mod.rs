//! Markdown parsing, source highlighting, formatted layout, and YAML support.

/// Source-view Markdown syntax highlighting.
pub mod highlight;
/// Clipboard HTML to Markdown, for a paste.
pub mod html;
/// Formatted-view visual layout and bidirectional source mapping.
pub mod layout;
/// Incremental block model (re-parses only around edits).
pub mod model;
/// CommonMark/GFM parser model used by formatted layout.
pub mod parse;
/// Unwrapped display runs of a block, for pixel front ends.
pub mod runs;
/// Lightweight YAML/front-matter syntax highlighting.
pub mod yaml;
