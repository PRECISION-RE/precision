use super::CodeSource;
use crate::query::HoldingFunction;

/// What is true of the instructions from one line to the next block header.
///
/// A header starts at each block, at each gap between instructions, and where the holding functions or their
/// support change.
/// The return point of a call starts none unless a transfer reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlock {
    /// Functions holding the instructions, in entry order; several share them.
    ///
    /// Contested means that claims on the coverage of the entry disagree about these instructions.
    pub functions: Vec<HoldingFunction>,
    /// Transfers from those functions into the first instruction, in source order; calls are not listed.
    pub sources: Vec<CodeSource>,
}
