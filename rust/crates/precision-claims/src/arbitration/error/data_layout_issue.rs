use precision_binary_model::BitCount;
use precision_types::FieldIndex;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Inconsistent effective field layout; every quantity retains its bit unit.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Error,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(tag = "issue", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = DataLayoutIssueView)]
pub enum DataLayoutIssue {
    /// Field end cannot be represented in the layout's bit-position domain.
    #[error("field {} extent overflows at bit offset {} with width {}", .field.get(), .offset.get(), .size.get())]
    FieldExtentOverflow {
        /// Source-local field identity.
        field: FieldIndex,
        /// Declared start bit.
        offset: BitCount,
        /// Declared width.
        size: BitCount,
    },
    /// Field extends beyond the declared complete type width.
    #[error("field {} ends at bit {}, beyond type width {}", .field.get(), .end.get(), .size.get())]
    FieldOutsideType {
        /// Source-local field identity.
        field: FieldIndex,
        /// Declared exclusive end bit.
        end: BitCount,
        /// Complete type width.
        size: BitCount,
    },
    /// Connected overlapping fields in a record whose shape forbids shared storage.
    #[error("non-union record fields share storage: {fields:?}")]
    OverlappingFields {
        /// Source-local fields in canonical index order; not every pair must overlap.
        fields: Vec<FieldIndex>,
    },
}
