use object::SectionIndex;
use precision_coff::CoffSectionOffset;

use super::{CoffByteMapBound, CoffRelocatedField};
use crate::CoffFlowIssue;

/// Byte-index table read by a walked byte-index load, with the reasons it conflicts with its dispatch.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffRootedByteMap {
    /// Actual source instruction start of the byte-index load.
    pub from: CoffSectionOffset,
    /// Relocated displacement field of the byte-index load, which names the byte table.
    pub displacement: CoffRelocatedField,
    /// Original section that holds the byte table.
    pub section: SectionIndex,
    /// Section-relative offset of the first byte of the table.
    pub start: CoffSectionOffset,
    /// Extent of the table derived from the guard of its load.
    pub bound: CoffByteMapBound,
    /// Conflicts with the dispatch table that the byte values index.
    pub conflicts: Vec<CoffFlowIssue>,
}
