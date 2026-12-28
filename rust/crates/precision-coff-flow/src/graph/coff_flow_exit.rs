use precision_coff::CoffSectionOffset;

use super::{CoffFlowEdgeKind, CoffFlowExitDestination};

/// Transfer that leaves the rooted walk: a relocated direct transfer, a section-end fallthrough or a table entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffFlowExit {
    /// Actual source instruction start.
    pub from: CoffSectionOffset,
    /// Physical ordinal of the relocation that names the transfer's destination; absent without a relocation.
    pub ordinal: Option<usize>,
    /// Kind of the transfer, as the instruction names it.
    pub kind: CoffFlowEdgeKind,
    /// Evaluated destination, or its absence.
    pub destination: CoffFlowExitDestination,
}
