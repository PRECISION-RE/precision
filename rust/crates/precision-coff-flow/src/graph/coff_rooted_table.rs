use precision_coff::CoffSectionOffset;

use super::{CoffRelocatedField, CoffTableBound};
use crate::{CoffFlowIssue, CoffTableSegment};

/// Dispatch table reached by a walked dispatch jump, with the reasons it conflicts with the walk.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffRootedTable {
    /// Actual source instruction start of the dispatch jump.
    pub from: CoffSectionOffset,
    /// Relocated displacement field of the dispatch jump, which names the table.
    pub displacement: CoffRelocatedField,
    /// Table segment that the dispatch addresses, bounded before the walk.
    pub segment: CoffTableSegment,
    /// Relocated field of every table entry, in slot order.
    pub slots: Vec<CoffRelocatedField>,
    /// Conflicts found at the walk fixpoint, such as a reached instruction inside the table.
    pub conflicts: Vec<CoffFlowIssue>,
    /// Index reach of the dispatch, derived over its predecessor path at the walk fixpoint.
    pub bound: CoffTableBound,
}
