use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Semantic relation represented by a cross reference.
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
#[wire(view = CrossReferenceKindView)]
#[wire_source(error = CrossReferenceKindSourceError, constructed, buffered_error = CrossReferenceKindBufferedSourceError)]
pub enum CrossReferenceKind {
    /// A call transfers control to the destination.
    Call,
    /// A branch transfers control to the destination.
    Jump,
    /// An instruction refers to data at the destination.
    Data,
}

impl CrossReferenceKind {
    /// Every supported relation kind.
    pub const ALL: [Self; 3] = [Self::Call, Self::Jump, Self::Data];

    /// Stable relation name used by canonical identifiers.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Call => "call",
            Self::Jump => "jump",
            Self::Data => "data",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relation_names_match_the_stored_forms() {
        for kind in CrossReferenceKind::ALL {
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(json, format!("\"{}\"", kind.name()));
            assert_eq!(
                serde_json::from_str::<CrossReferenceKind>(&json).unwrap(),
                kind
            );
        }
    }
}
