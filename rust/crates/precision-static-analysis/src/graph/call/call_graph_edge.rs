use crate::ControlFlowEdge;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Call association within one candidate body; terminal calls remain caller scoped.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallGraphEdge {
    /// Candidate whose block supplies the transfer.
    pub caller: VirtualAddress,
    /// Exact candidate entry matching the encoded target, when one exists.
    pub callee: Option<VirtualAddress>,
    /// Original kind, encoded destination, pointer slot and independent resolution evidence.
    pub transfer: ControlFlowEdge,
}
