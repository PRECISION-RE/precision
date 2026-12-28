use precision_disassembly::InstructionLine;

use super::{CodeBlock, CodeName, CodeReference};
use crate::query::AddressComment;

/// One instruction of a code view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeLine {
    /// The instruction.
    pub instruction: InstructionLine,
    /// Present on the first instruction of a block.
    pub block: Option<CodeBlock>,
    /// Names the effective facts give the addresses the line covers, in address order.
    ///
    /// A line covers its own bytes and those after it that no block holds, up to the next line.
    pub names: Vec<CodeName>,
    /// Comments the effective facts give the addresses the line covers, in address order.
    pub comments: Vec<AddressComment>,
    /// What the instruction refers to, in destination order.
    pub references: Vec<CodeReference>,
}
