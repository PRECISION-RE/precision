use object::SectionIndex;
use precision_coff::CoffSectionOffset;

/// Destination that the evaluated relocation of a field names, as the walk resolved it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffFieldDestination {
    /// A location in an original section, at its section-relative offset.
    SectionOffset {
        /// Original one-based section that holds the destination.
        section: SectionIndex,
        /// Section-relative offset of the destination.
        offset: CoffSectionOffset,
    },
    /// The primary symbol is undefined in this object, so the linker resolves the destination outside it.
    External,
    /// The primary symbol or its field has no section-offset destination.
    Unresolved,
}
