//! View geometry: how a front end lays the document out and where the caret
//! can go. The editing rules ask a geometry these questions; each front end
//! (terminal cells, GUI pixels) answers them with its own layout.

/// Terminal-cell geometry of the formatted view.
pub mod cells;
