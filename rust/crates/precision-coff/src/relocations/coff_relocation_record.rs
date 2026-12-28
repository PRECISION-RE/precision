use bon::Builder;
use object::LittleEndian;
use precision_binary_model::FileOffset;

use super::CoffRelocationField;
use super::symbol_index::relocation_symbol;
use crate::CoffSectionOffset;

/// One original relocation with physical provenance and complete field backing.
#[derive(Debug, Clone, Copy, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffRelocationRecord<'data> {
    /// Original one-based owning section.
    pub section: object::SectionIndex,
    /// Physical table ordinal, counting an overflow metadata record when present.
    pub ordinal: usize,
    /// Exact relocation record position in the original object.
    pub file_offset: FileOffset,
    /// Complete original raw relocation fields.
    pub raw: &'data object::pe::ImageRelocation,
    /// Exact full-width source field, no-write status or unqualified semantics.
    pub field: CoffRelocationField<'data>,
}

impl CoffRelocationRecord<'_> {
    /// Section-relative offset at which the relocated field starts.
    #[must_use]
    pub fn field_offset(&self) -> CoffSectionOffset {
        CoffSectionOffset::new(self.raw.virtual_address.get(LittleEndian))
    }

    /// Index of the primary symbol that the relocation names in the symbol table.
    #[must_use]
    pub fn symbol_index(&self) -> object::SymbolIndex {
        relocation_symbol(self.raw)
    }

    /// Raw relocation type of the record.
    #[must_use]
    pub fn relocation_type(&self) -> object::pe::RelocationType {
        self.raw.typ.get(LittleEndian)
    }

    /// Stored addend bits of the field, or `None` when the record writes no encoded field.
    #[must_use]
    pub fn encoded_addend(&self) -> Option<u32> {
        match self.field {
            CoffRelocationField::Encoded { bits, .. } => Some(bits),
            CoffRelocationField::NoWrite | CoffRelocationField::Unsupported { .. } => None,
        }
    }
}
