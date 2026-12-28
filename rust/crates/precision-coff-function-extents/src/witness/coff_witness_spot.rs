use object::SectionIndex;
use precision_coff::CoffSectionOffset;

/// A location that a witness relation names: inside the walked section, or in another original section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffWitnessSpot {
    /// A location of the walked section, as its signed distance from the root entry.
    FromEntry(i64),
    /// A location of another original section, at its section-relative offset.
    InSection {
        /// Original one-based section that holds the location.
        section: SectionIndex,
        /// Section-relative offset of the location.
        offset: CoffSectionOffset,
    },
}
