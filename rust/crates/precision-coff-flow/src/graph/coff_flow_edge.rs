use precision_coff::CoffSectionOffset;

use super::CoffFlowEdgeKind;

/// Original direct source relation, without loaded-image address interpretation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffFlowEdge {
    /// Actual source instruction start.
    pub from: CoffSectionOffset,
    /// Numerical source-section destination, preserving out-of-domain decoder output.
    pub target: u64,
    /// Source control-flow relationship.
    pub kind: CoffFlowEdgeKind,
}
