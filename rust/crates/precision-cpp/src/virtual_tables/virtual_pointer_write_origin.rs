use serde::{Deserialize, Serialize};

/// Provenance qualifying an object-store instruction candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VirtualPointerWriteOrigin {
    /// Instruction reached through the recovered control-flow graph.
    ControlFlow,
    /// Decodable byte position with no established instruction boundary.
    ByteScan,
}
