use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Source-scoped field identity within one record type.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(transparent)]
#[wire(view = FieldIndexView)]
#[wire_source(error = FieldIndexSourceError, constructed, buffered_error = FieldIndexBufferedSourceError)]
pub struct FieldIndex(u32);
impl FieldIndex {
    /// Source-local field index, independent of its display order or bit offset.
    #[must_use]
    pub const fn new(index: u32) -> Self {
        Self(index)
    }
    /// Source-local field index.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_indices_keep_the_full_source_domain() {
        for index in [0, 1, u32::MAX] {
            let field = FieldIndex::new(index);
            assert_eq!(field.get(), index);
            assert_eq!(
                serde_json::from_str::<FieldIndex>(&serde_json::to_string(&field).unwrap())
                    .unwrap(),
                field
            );
        }
        for invalid in ["-1", "4294967296"] {
            assert!(serde_json::from_str::<FieldIndex>(invalid).is_err());
        }
    }
}
