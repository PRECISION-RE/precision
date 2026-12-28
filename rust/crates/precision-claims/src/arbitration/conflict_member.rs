use crate::value::{CrossReference, CrossReferenceKind};
use precision_binary_model::StageAddress;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Complete identity of the disputed member within a set-valued fact.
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
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = ConflictMemberView)]
#[wire_source(error = ConflictMemberSourceError, constructed, buffered_error = ConflictMemberBufferedSourceError)]
pub enum ConflictMember {
    /// One destination in a call-target set.
    CallTarget {
        /// Disputed destination address.
        target: StageAddress,
    },
    /// One destination in a switch-target set.
    SwitchTarget {
        /// Disputed branch destination.
        target: StageAddress,
    },
    /// One typed edge in a cross-reference set.
    CrossReference {
        /// Destination and relation kind of the disputed edge.
        reference: CrossReference,
    },
}

impl ConflictMember {
    /// Destination address of the disputed member.
    #[must_use]
    pub const fn address(self) -> StageAddress {
        match self {
            Self::CallTarget { target } | Self::SwitchTarget { target } => target,
            Self::CrossReference { reference } => reference.target(),
        }
    }

    /// Relation kind for a cross-reference dispute, absent for target-set disputes.
    #[must_use]
    pub const fn reference_kind(self) -> Option<CrossReferenceKind> {
        match self {
            Self::CallTarget { .. } | Self::SwitchTarget { .. } => None,
            Self::CrossReference { reference } => Some(reference.kind()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::VirtualAddress;
    #[test]
    fn conflict_members_preserve_the_full_typed_relation_identity() {
        let target = StageAddress::RuntimeImage(VirtualAddress::new(7));
        let call = ConflictMember::CallTarget { target };
        assert_eq!(call.address(), target);
        assert_eq!(call.reference_kind(), None);
        let switch = ConflictMember::SwitchTarget { target };
        assert_eq!(switch.address(), target);
        assert_eq!(switch.reference_kind(), None);
        assert_ne!(switch, call);

        for kind in CrossReferenceKind::ALL {
            let reference = ConflictMember::CrossReference {
                reference: CrossReference::builder().target(target).kind(kind).build(),
            };
            assert_eq!(reference.address(), target);
            assert_eq!(reference.reference_kind(), Some(kind));
            assert_ne!(
                serde_json::to_value(call).unwrap(),
                serde_json::to_value(reference).unwrap()
            );
        }
    }
}
