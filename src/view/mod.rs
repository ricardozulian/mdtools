pub mod formatted;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    Markup,
    Formatted,
}
