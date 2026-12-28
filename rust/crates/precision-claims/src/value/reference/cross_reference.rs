use super::CrossReferenceKind;
use precision_binary_model::StageAddress;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Relation from a fact's source element to a destination in its input image.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    bon::Builder,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = CrossReferenceView)]
#[wire_source(error = CrossReferenceSourceError, constructed, buffered_error = CrossReferenceBufferedSourceError)]
pub struct CrossReference {
    target: StageAddress,
    kind: CrossReferenceKind,
}

impl CrossReference {
    /// Destination address and its image stage.
    #[must_use]
    pub const fn target(self) -> StageAddress {
        self.target
    }

    /// Semantic relation between the source and destination.
    #[must_use]
    pub const fn kind(self) -> CrossReferenceKind {
        self.kind
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::VirtualAddress;
    #[test]
    fn relation_kind_distinguishes_references_to_the_same_destination() {
        let target = StageAddress::RuntimeImage(VirtualAddress::new(7));
        let references = CrossReferenceKind::ALL
            .map(|kind| CrossReference::builder().target(target).kind(kind).build());
        assert_eq!(
            references
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            3
        );
        for reference in references {
            assert_eq!(reference.target(), target);
            assert_eq!(
                serde_json::from_str::<CrossReference>(&serde_json::to_string(&reference).unwrap())
                    .unwrap(),
                reference
            );
        }
        let mut encoded = serde_json::to_value(references[0]).unwrap();
        encoded["extra"] = true.into();
        assert!(serde_json::from_value::<CrossReference>(encoded).is_err());
    }
}
