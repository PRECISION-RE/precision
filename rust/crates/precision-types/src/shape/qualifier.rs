use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// One type qualifier; multiple qualifiers compose through referenced type nodes.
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
#[wire(view = QualifierView)]
#[wire_source(error = QualifierSourceError, constructed, buffered_error = QualifierBufferedSourceError)]
pub enum Qualifier {
    /// Immutable through this qualified type.
    Const,
    /// Observable accesses cannot be elided.
    Volatile,
    /// Restricted pointer aliasing.
    Restrict,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qualifiers_keep_distinct_semantics() {
        for value in [Qualifier::Const, Qualifier::Volatile, Qualifier::Restrict] {
            assert_eq!(
                serde_json::from_str::<Qualifier>(&serde_json::to_string(&value).unwrap()).unwrap(),
                value
            );
        }
    }
}
