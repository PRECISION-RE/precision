use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// How firmly a claim binds to the bytes it describes, within its source class; strongest first.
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
#[wire(view = EvidenceClassView)]
#[wire_source(error = EvidenceClassSourceError, constructed, buffered_error = EvidenceClassBufferedSourceError)]
pub enum EvidenceClass {
    /// The claim is bound to the bytes of its element by an exact match.
    Exact,
    /// The claim was bound again to the bytes after its first binding failed.
    Reanchored,
    /// The claim carries no binding to the bytes of its element.
    Unanchored,
}

impl EvidenceClass {
    /// Snake-case name of the class, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Reanchored => "reanchored",
            Self::Unanchored => "unanchored",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::EvidenceClass;

    #[test]
    fn stronger_evidence_orders_first() {
        assert!(EvidenceClass::Exact < EvidenceClass::Reanchored);
        assert!(EvidenceClass::Reanchored < EvidenceClass::Unanchored);
    }

    #[test]
    fn the_name_of_each_class_matches_its_serialised_form() {
        for class in [
            EvidenceClass::Exact,
            EvidenceClass::Reanchored,
            EvidenceClass::Unanchored,
        ] {
            assert_eq!(
                serde_json::to_string(&class).unwrap(),
                format!("\"{}\"", class.name())
            );
        }
    }
}
