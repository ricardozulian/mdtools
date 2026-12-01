//! Shared Markdown editing core for mdperfect (terminal) and mdpad (GUI).
//!
//! Nothing here depends on a terminal or a GUI toolkit. Document positions
//! are UTF-8 byte offsets into one LF-normalized buffer; each front end
//! derives its own screen coordinates from them.
#![warn(missing_docs)]

/// The document text buffer and its line index.
pub mod buffer;
/// Keeps the last copy on the clipboard after exit (Linux).
#[cfg(feature = "clipkeep")]
pub mod clipkeep;
/// The editing engine: commands, rules, copy semantics, find/replace.
pub mod editor;
/// Plain-text search with wrap-around.
pub mod find;
/// View geometry (caret placement and movement per front end).
pub mod geometry;
/// Undo/redo history with word-level coalescing.
pub mod history;
/// Markdown parsing, highlighting, cell layout and YAML support.
pub mod md;
/// Portable mode: the data next to the program (`portable.txt`).
pub mod portable;
/// Crash recovery: periodic snapshots of unsaved work.
pub mod recovery;
/// Geometry conformance suite for the editing rules (feature `testkit`).
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
