use super::ControlFlowEdge;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Contiguous decoded instructions, split at entry, branch targets and transfers.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
pub struct BasicBlock {
    /// First instruction.
    pub start: VirtualAddress,
    /// Address after the final instruction.
    pub end_exclusive: VirtualAddress,
    /// Transfers from the final instruction.
    pub successors: Vec<ControlFlowEdge>,
}
