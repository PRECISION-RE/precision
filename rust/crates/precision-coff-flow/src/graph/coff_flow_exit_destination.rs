use object::SectionIndex;
use precision_coff::CoffSectionOffset;

/// Destination of a transfer that the rooted walk does not follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffFlowExitDestination {
    /// A location in another original section, at its section-relative offset.
    SectionOffset {
        /// Original one-based section that holds the destination.
        section: SectionIndex,
        /// Section-relative offset of the destination.
        offset: CoffSectionOffset,
    },
    /// The primary symbol is undefined in this object, so the linker resolves its destination outside it.
    External,
    /// The primary symbol or its field has no section-offset destination.
    Unresolved,
    /// The fallthrough of an instruction lies exactly at the section end, so the walk leaves the section there.
    SectionEnd,
}
