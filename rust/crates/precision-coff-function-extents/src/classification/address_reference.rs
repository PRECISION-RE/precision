use object::LittleEndian;
use precision_coff::{CoffRelocationField, CoffRelocationRecord};

use crate::constants::ADDRESS_REFERENCE_TYPES;

/// Whether a relocation writes an encoded absolute address field.
pub(crate) fn is_address_reference(record: &CoffRelocationRecord<'_>) -> bool {
    matches!(record.field, CoffRelocationField::Encoded { .. })
        && ADDRESS_REFERENCE_TYPES.contains(&record.raw.typ.get(LittleEndian))
}
