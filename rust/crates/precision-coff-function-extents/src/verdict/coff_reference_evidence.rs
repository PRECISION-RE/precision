use object::SectionIndex;
use precision_coff::CoffSectionOffset;

/// An address reference into the declaring section, with whether a walk reaches its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoffReferenceEvidence {
    /// Original one-based section that holds the reference field.
    pub source: SectionIndex,
    /// Physical ordinal of the reference relocation.
    pub ordinal: usize,
    /// Section offset that the reference names in the declaring section.
    pub target: CoffSectionOffset,
    /// Whether the declared entry or a walk reaches the target.
    pub reached: bool,
}
