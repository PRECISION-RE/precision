use precision_coff::CoffSectionOffset;

use super::CoffFlowEdgeKind;

/// Intra-section transfer that reaches a caller-supplied stop offset, recorded instead of walked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffCrossRootEntry {
    /// Actual source instruction start.
    pub from: CoffSectionOffset,
    /// Stop offset that another root's walk takes over.
    pub target: CoffSectionOffset,
    /// Kind of the transfer that reached the stop offset.
    pub kind: CoffFlowEdgeKind,
}
