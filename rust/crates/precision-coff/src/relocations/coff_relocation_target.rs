use object::SectionIndex;

use crate::CoffSectionOffset;

/// Evaluated destination of one original relocation, expressed in the object's own coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffRelocationTarget {
    /// A location inside a section, at the section-relative offset the field designates.
    SectionOffset {
        /// Original one-based section that holds the destination.
        section: SectionIndex,
        /// Section-relative offset, the primary value plus the stored field modulo 2^32.
        offset: CoffSectionOffset,
    },
    /// The section number a section relocation writes, when its stored field is zero.
    SectionNumber {
        /// Original one-based section named by the primary symbol.
        section: SectionIndex,
    },
    /// The section number a section relocation names, kept apart with its nonzero stored field.
    SectionNumberWithField {
        /// Original one-based section named by the primary symbol.
        section: SectionIndex,
        /// Original unsigned field bits, within the sixteen bits of a section field.
        field: u32,
    },
    /// Architectural padding that writes nothing and names no target.
    NoWrite,
    /// A raw type whose field width and equation are not modelled, so no address is produced.
    Unsupported {
        /// Original raw machine.
        machine: object::pe::Machine,
        /// Original raw relocation type.
        typ: object::pe::RelocationType,
    },
}
