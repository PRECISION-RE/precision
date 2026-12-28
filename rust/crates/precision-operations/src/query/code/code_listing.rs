use super::{CodeFunction, CodeLine};

/// One page of a code view, in address order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeListing {
    /// The function shown; absent for a range.
    pub function: Option<CodeFunction>,
    /// The instructions of the page.
    pub lines: Vec<CodeLine>,
}
