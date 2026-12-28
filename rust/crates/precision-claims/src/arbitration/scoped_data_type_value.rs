use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_types::{FieldIndex, FieldNameKind, ScopedIntegerValue};

use super::scoped_text::ScopedText;
use crate::DataTypeAssertion;

/// Assertion storage retaining variable payload ownership.
pub(super) enum ScopedDataTypeValue<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    Fixed(DataTypeAssertion),
    Integer {
        index: Option<FieldIndex>,
        value: ScopedIntegerValue<MemoryReservation<'memory, 'resources, A>>,
    },
    Name {
        index: FieldIndex,
        value: ScopedText<'memory, 'resources, A, FieldNameKind>,
    },
}
