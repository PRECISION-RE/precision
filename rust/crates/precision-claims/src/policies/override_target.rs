use serde::{Deserialize, Serialize};

use crate::facts::{FactKey, FactKind};

/// What a policy override applies to.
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
    precision_wire_model_derive::WireModel,
)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = OverrideTargetView)]
pub enum OverrideTarget {
    /// Every fact of one kind in the project.
    Kind {
        /// Kind the override applies to.
        kind: FactKind,
    },
    /// One fact slot: one kind of fact about one element.
    Fact {
        /// Slot the override applies to.
        fact: FactKey,
    },
}

impl OverrideTarget {
    /// Kind of fact the override concerns.
    #[must_use]
    pub const fn kind(&self) -> FactKind {
        match self {
            Self::Kind { kind } => *kind,
            Self::Fact { fact } => fact.kind(),
        }
    }

    /// Whether the override applies to `fact`.
    #[must_use]
    pub fn covers(&self, fact: &FactKey) -> bool {
        match self {
            Self::Kind { kind } => *kind == fact.kind(),
            Self::Fact { fact: target } => target == fact,
        }
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};

    use super::OverrideTarget;
    use crate::facts::{Element, FactKey, FactKind};

    fn fact(address: u64, kind: FactKind) -> FactKey {
        FactKey::builder()
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(address)),
            ))
            .kind(kind)
            .build()
    }

    #[test]
    fn a_kind_target_covers_every_fact_of_that_kind() {
        let target = OverrideTarget::Kind {
            kind: FactKind::Name,
        };
        assert!(target.covers(&fact(1, FactKind::Name)));
        assert!(target.covers(&fact(2, FactKind::Name)));
        assert!(!target.covers(&fact(1, FactKind::Comment)));
    }

    #[test]
    fn a_fact_target_covers_that_slot_only() {
        let target = OverrideTarget::Fact {
            fact: fact(1, FactKind::Name),
        };
        assert!(target.covers(&fact(1, FactKind::Name)));
        assert!(!target.covers(&fact(2, FactKind::Name)));
        assert_eq!(target.kind(), FactKind::Name);
    }
}
