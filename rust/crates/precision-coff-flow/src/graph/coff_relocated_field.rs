use object::SectionIndex;
use precision_coff::{CoffRelocationRecord, CoffSectionOffset};

use super::CoffFieldDestination;

/// One relocated field that the rooted walk evaluated, with its raw type, stored addend and destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoffRelocatedField {
    /// Original one-based section that holds the field.
    pub section: SectionIndex,
    /// Section-relative offset at which the field starts.
    pub offset: CoffSectionOffset,
    /// Raw relocation type of the field.
    pub relocation_type: object::pe::RelocationType,
    /// Stored addend bits that the object keeps in the field, or `None` when the record writes no encoded field.
    pub stored: Option<u32>,
    /// Destination that the relocation evaluates to.
    pub destination: CoffFieldDestination,
}

impl CoffRelocatedField {
    /// The field of an evaluated relocation record.
    pub(crate) fn of(record: &CoffRelocationRecord<'_>, destination: CoffFieldDestination) -> Self {
        Self {
            section: record.section,
            offset: record.field_offset(),
            relocation_type: record.relocation_type(),
            stored: record.encoded_addend(),
            destination,
        }
    }
}
