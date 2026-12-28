use serde::{Deserialize, Serialize};

/// Cause of a conflict.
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
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = ConflictCategoryView)]
pub enum ConflictCategory {
    /// An automatic claim contradicts a pinned human decision, which stands.
    DecisionContested,
    /// Pinned human decisions propose incompatible values and nothing separates them.
    HumanDecisionsDisagree,
    /// Claims disagree and either the policy chose or the evidence could not.
    EvidenceDisagreement,
    /// An observed execution or byte-derived proof refutes an automatic assertion.
    Refutation,
    /// Effective facts violate a cross-fact consistency constraint.
    ConstraintViolation,
}

impl ConflictCategory {
    /// Snake-case name of the category, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::DecisionContested => "decision_contested",
            Self::HumanDecisionsDisagree => "human_decisions_disagree",
            Self::EvidenceDisagreement => "evidence_disagreement",
            Self::Refutation => "refutation",
            Self::ConstraintViolation => "constraint_violation",
        }
    }

    /// Whether the conflict interrupts the user by default; the others are listed without interruption.
    #[must_use]
    pub const fn interrupts_by_default(self) -> bool {
        match self {
            Self::DecisionContested | Self::HumanDecisionsDisagree | Self::ConstraintViolation => {
                true
            }
            Self::EvidenceDisagreement | Self::Refutation => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ConflictCategory;

    #[test]
    fn the_name_of_each_category_matches_its_serialised_form() {
        for category in [
            ConflictCategory::DecisionContested,
            ConflictCategory::HumanDecisionsDisagree,
            ConflictCategory::EvidenceDisagreement,
            ConflictCategory::Refutation,
            ConflictCategory::ConstraintViolation,
        ] {
            assert_eq!(
                serde_json::to_string(&category).unwrap(),
                format!("\"{}\"", category.name())
            );
        }
    }

    #[test]
    fn human_decision_conflicts_and_constraint_violations_interrupt_by_default() {
        assert!(ConflictCategory::DecisionContested.interrupts_by_default());
        assert!(ConflictCategory::HumanDecisionsDisagree.interrupts_by_default());
        assert!(!ConflictCategory::EvidenceDisagreement.interrupts_by_default());
        assert!(!ConflictCategory::Refutation.interrupts_by_default());
        assert!(ConflictCategory::ConstraintViolation.interrupts_by_default());
    }
}
