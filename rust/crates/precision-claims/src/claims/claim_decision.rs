use super::claim_decision_wire::ClaimDecisionWire;
use super::claim_validation::validate_decision_assertion;
use crate::value::MembershipEvidence;
use crate::{
    ClaimDecisionError, ClaimId, ConflictId, ConflictMember, ExaminedAnalysis, FactValue,
    SourceClass,
};
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

/// Explicit human supersession of examined assertions in one conflict scope.
#[derive(Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "ClaimDecisionWire")]
pub struct ClaimDecision {
    wire: ClaimDecisionWire,
}

impl std::fmt::Debug for ClaimDecision {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ClaimDecision")
            .field("conflict", &self.wire.conflict)
            .field("member", &self.wire.member)
            .field("predecessors", &self.wire.predecessors)
            .field("analysis", &self.wire.analysis)
            .finish()
    }
}

impl Serialize for ClaimDecision {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.wire.serialize(serializer)
    }
}

impl WireValue for ClaimDecision {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.wire, visitor)
    }
}

#[bon::bon]
impl ClaimDecision {
    /// Canonical nonempty predecessor set; attribution belongs to the containing human claim.
    ///
    /// # Errors
    /// [`ClaimDecisionError::EmptyPredecessors`] when no examined assertion is named.
    #[builder]
    pub fn new(
        conflict: ConflictId,
        member: Option<ConflictMember>,
        mut predecessors: Vec<ClaimId>,
        analysis: Option<ExaminedAnalysis>,
    ) -> Result<Self, ClaimDecisionError> {
        if let Some(examined) = &analysis {
            examined.validate()?;
        }
        predecessors.sort_unstable();
        predecessors.dedup();
        if predecessors.is_empty() {
            return Err(ClaimDecisionError::EmptyPredecessors);
        }
        Ok(Self {
            wire: ClaimDecisionWire {
                conflict,
                member,
                predecessors,
                analysis,
            },
        })
    }

    /// Conflict examined when the decision was made.
    #[must_use]
    pub const fn conflict(&self) -> ConflictId {
        self.wire.conflict
    }

    /// Exact disputed membership; absent for a whole fact component.
    #[must_use]
    pub const fn member(&self) -> Option<ConflictMember> {
        self.wire.member
    }

    /// Retained assertions explicitly superseded, in canonical identity order.
    #[must_use]
    pub fn predecessors(&self) -> &[ClaimId] {
        &self.wire.predecessors
    }

    /// Original coherent examined view and complete qualified owner witnesses.
    #[must_use]
    pub const fn analysis(&self) -> Option<&ExaminedAnalysis> {
        self.wire.analysis.as_ref()
    }

    /// Source and assertion admission before a decision can participate in arbitration.
    ///
    /// # Errors
    /// [`ClaimDecisionError`] for nonhuman sources, constraint-only values or unrelated member scopes.
    pub fn validate_for(
        &self,
        value: &FactValue,
        source: SourceClass,
    ) -> Result<(), ClaimDecisionError> {
        validate_decision_assertion(
            source,
            value.kind(),
            matches!(value, FactValue::DataType { assertion } if assertion.is_constraint_only()),
        )?;
        let Some(member) = self.wire.member else {
            return Ok(());
        };
        let assertion = match (member, value) {
            (ConflictMember::CallTarget { target }, FactValue::CallTargets { targets })
            | (ConflictMember::SwitchTarget { target }, FactValue::SwitchTargets { targets }) => {
                targets
                    .explicit_memberships()
                    .any(|(candidate, _)| *candidate == target)
                    || targets.implicit_membership(&target).is_some()
            }
            (
                ConflictMember::CrossReference { reference },
                FactValue::CrossReferences { assertion },
            ) => assertion.reference() == reference,
            _ => false,
        };
        super::claim_validation::validate_decision_member(value.kind(), member, assertion)
    }
}

impl TryFrom<ClaimDecisionWire> for ClaimDecision {
    type Error = ClaimDecisionError;
    fn try_from(wire: ClaimDecisionWire) -> Result<Self, Self::Error> {
        Self::builder()
            .conflict(wire.conflict)
            .maybe_member(wire.member)
            .predecessors(wire.predecessors)
            .maybe_analysis(wire.analysis)
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn conflict() -> ConflictId {
        "11".repeat(32).parse().unwrap()
    }
    #[test]
    fn predecessors_are_nonempty_canonical_and_strictly_decoded() {
        let first = ClaimId::from_digest([1; 32]);
        let second = ClaimId::from_digest([2; 32]);
        let decision = ClaimDecision::builder()
            .conflict(conflict())
            .predecessors(vec![second, first, second])
            .build()
            .unwrap();
        assert_eq!(decision.predecessors(), &[first, second]);
        assert_eq!(decision.conflict(), conflict());
        assert_eq!(decision.member(), None);
        let encoded = serde_json::to_value(&decision).unwrap();
        assert_eq!(
            encoded,
            serde_json::json!({
                "conflict": conflict().to_string(),
                "predecessors": [first.to_string(), second.to_string()],
            })
        );
        assert_eq!(
            format!("{decision:?}"),
            format!(
                "ClaimDecision {{ conflict: {:?}, member: None, predecessors: {:?}, analysis: None }}",
                conflict(),
                [first, second],
            )
        );
        let explicit_null = serde_json::json!({
            "conflict": conflict().to_string(),
            "predecessors": [second.to_string(), first.to_string(), second.to_string()],
            "member": null, "analysis": null,
        });
        assert_eq!(
            serde_json::from_value::<ClaimDecision>(explicit_null).unwrap(),
            decision
        );
        assert_eq!(
            serde_json::from_value::<ClaimDecision>(encoded.clone()).unwrap(),
            decision
        );
        let mut damaged = encoded;
        damaged["unexpected"] = serde_json::json!(true);
        assert!(serde_json::from_value::<ClaimDecision>(damaged).is_err());
        assert_eq!(
            ClaimDecision::builder()
                .conflict(conflict())
                .predecessors(Vec::new())
                .build(),
            Err(ClaimDecisionError::EmptyPredecessors)
        );
    }

    #[test]
    fn examined_decision_sources_round_trip_without_rewriting_legacy_records() {
        use std::error::Error;
        let predecessor = ClaimId::from_digest([1; 32]);
        let examined = crate::test_support::examined_analysis();
        let decision = ClaimDecision::builder()
            .conflict(conflict())
            .predecessors(vec![predecessor])
            .analysis(examined.clone())
            .build()
            .unwrap();
        assert_eq!(decision.analysis(), Some(&examined));
        let encoded = serde_json::to_value(&decision).unwrap();
        assert_eq!(
            serde_json::from_value::<ClaimDecision>(encoded.clone()).unwrap(),
            decision
        );
        let mut legacy = encoded;
        legacy.as_object_mut().unwrap().remove("analysis");
        let restored: ClaimDecision = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(restored.analysis(), None);
        assert_eq!(serde_json::to_value(&restored).unwrap(), legacy);
        let mut empty = examined;
        empty.namespaces.clear();
        let error = ClaimDecision::builder()
            .conflict(conflict())
            .predecessors(vec![predecessor])
            .analysis(empty)
            .build()
            .unwrap_err();
        assert_eq!(
            error
                .source()
                .unwrap()
                .downcast_ref::<crate::ExaminedAnalysisError>(),
            Some(&crate::ExaminedAnalysisError::EmptyNamespaces)
        );
    }
}
