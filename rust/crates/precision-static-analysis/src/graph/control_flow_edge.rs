use super::EdgeKind;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Transfer from an instruction; a pointer slot is never a resolved destination.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
pub struct ControlFlowEdge {
    /// Source instruction.
    pub source: VirtualAddress,
    /// Encoded destination, ordinary continuation or indexed-table candidate by kind.
    pub target: Option<VirtualAddress>,
    /// Absolute pointer slot for an indirect transfer.
    pub pointer_slot: Option<VirtualAddress>,
    /// Architectural kind.
    pub kind: EdgeKind,
    /// Destination evidence through unconditional jumps, independent of the encoded target.
    pub resolution: Option<super::TransferResolution>,
}
