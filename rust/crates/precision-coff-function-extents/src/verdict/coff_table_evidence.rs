use object::SectionIndex;
use precision_coff::CoffSectionOffset;

/// A dispatch table that a walk resolved, with the entries the walk followed through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoffTableEvidence {
    /// Original one-based section that holds the table, which may be another section than the declaring one.
    pub section: SectionIndex,
    /// Section offset of the first entry of the table.
    pub start: CoffSectionOffset,
    /// Byte length of the table span, the entries in order.
    pub length: u64,
    /// Number of entries that the walk followed.
    pub entries: u64,
}
