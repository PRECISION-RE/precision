use super::CallGraphEdge;
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Candidate function multigraph with unresolved and external call evidence retained.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallGraph {
    /// Every candidate entry, including isolated functions, in address order.
    pub functions: Vec<VirtualAddress>,
    /// Per-candidate call associations, preserving shared caller hypotheses.
    pub edges: Vec<CallGraphEdge>,
}
