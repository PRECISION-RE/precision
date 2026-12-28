use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// C++ reference category.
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
#[serde(rename_all = "snake_case")]
#[wire(view = ReferenceKindView)]
#[wire_source(error = ReferenceKindSourceError, constructed, buffered_error = ReferenceKindBufferedSourceError)]
pub enum ReferenceKind {
    /// Lvalue reference.
    Lvalue,
    /// Rvalue reference.
    Rvalue,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_categories_remain_distinct() {
        assert_ne!(ReferenceKind::Lvalue, ReferenceKind::Rvalue);
        for value in [ReferenceKind::Lvalue, ReferenceKind::Rvalue] {
            assert_eq!(
                serde_json::from_str::<ReferenceKind>(&serde_json::to_string(&value).unwrap())
                    .unwrap(),
                value
            );
        }
    }
}
