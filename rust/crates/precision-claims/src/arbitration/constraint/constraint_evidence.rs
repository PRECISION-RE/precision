use super::super::{
    conflict::Conflict, conflict_category::ConflictCategory, conflict_id::ConflictId,
    conflict_outcome::ConflictOutcome, scalar_value::ScalarValue, value_support::ValueSupport,
};
use crate::{ClaimId, ConstraintViolation, FactKey};
use std::collections::BTreeMap;

/// Contradictory applicable evidence and the selected scalar contenders it constrains.
pub(in crate::arbitration) struct ConstraintEvidence<T> {
    effective: Vec<ValueSupport<T>>,
    evidence: Vec<ValueSupport<T>>,
}

impl<T: Ord + Clone> ConstraintEvidence<T> {
    /// Collects only contradictions; eligibility belongs to the evidence-producing domain.
    pub(in crate::arbitration) fn collect<'a>(
        value: &ScalarValue<T>,
        assertions: impl IntoIterator<Item = (&'a T, ClaimId)>,
        contradicts: impl Fn(&T, &T) -> bool,
    ) -> Option<Self>
    where
        T: 'a,
    {
        let contenders = match value {
            ScalarValue::Absent => return None,
            ScalarValue::Resolved { support } => std::slice::from_ref(support),
            ScalarValue::Unresolved { candidates } => candidates.as_slice(),
        };
        let mut evidence_claims = BTreeMap::<&T, Vec<ClaimId>>::new();
        for (assertion, claim) in assertions {
            evidence_claims.entry(assertion).or_default().push(claim);
        }
        let effective: Vec<_> = contenders
            .iter()
            .filter(|support| {
                evidence_claims
                    .keys()
                    .any(|proof| contradicts(proof, support.value()))
            })
            .cloned()
            .collect();
        if effective.is_empty() {
            return None;
        }
        let evidence = evidence_claims
            .into_iter()
            .filter(|(proof, _)| {
                effective
                    .iter()
                    .any(|support| contradicts(proof, support.value()))
            })
            .map(|(proof, mut claims)| {
                claims.sort_unstable();
                claims.dedup();
                ValueSupport::builder()
                    .value(proof.clone())
                    .claims(claims)
                    .build()
            })
            .collect();
        Some(Self {
            effective,
            evidence,
        })
    }

    /// Preserves the scalar outcome and every participating identifier in one typed constraint.
    pub(in crate::arbitration) fn into_conflict(
        self,
        fact: FactKey,
        value: &ScalarValue<T>,
        constraint: impl FnOnce(Vec<ValueSupport<T>>, Vec<ValueSupport<T>>) -> ConstraintViolation,
    ) -> Conflict {
        self.into_conflict_with_context(fact, value, |effective, evidence| {
            (constraint(effective, evidence), Vec::new())
        })
    }

    /// Retains original constraint evidence, contextual definitions and final chosen support.
    pub(in crate::arbitration) fn into_conflict_with_context(
        self,
        fact: FactKey,
        value: &ScalarValue<T>,
        constraint: impl FnOnce(
            Vec<ValueSupport<T>>,
            Vec<ValueSupport<T>>,
        ) -> (ConstraintViolation, Vec<ClaimId>),
    ) -> Conflict {
        let Self {
            effective,
            evidence,
        } = self;
        let mut claims: Vec<_> = effective
            .iter()
            .chain(&evidence)
            .flat_map(ValueSupport::claims)
            .copied()
            .collect();
        let (constraint, contextual_claims) = constraint(effective, evidence);
        claims.extend(contextual_claims);
        let category = ConflictCategory::ConstraintViolation;
        let outcome = match value {
            ScalarValue::Resolved { support } => ConflictOutcome::Chosen {
                claims: support.claims().to_vec(),
            },
            ScalarValue::Unresolved { .. } | ScalarValue::Absent => ConflictOutcome::Unresolved,
        };
        if let ConflictOutcome::Chosen { claims: chosen } = &outcome {
            claims.extend(chosen);
        }
        claims.sort_unstable();
        claims.dedup();
        Conflict::builder()
            .id(ConflictId::derive(&fact, category, &claims))
            .fact(fact)
            .category(category)
            .outcome(outcome)
            .claims(claims)
            .constraint(constraint)
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn support(value: u32, claim: u8) -> ValueSupport<u32> {
        ValueSupport::builder()
            .value(value)
            .claims(vec![ClaimId::from_digest([claim; 32])])
            .build()
    }
    #[test]
    fn absent_or_agreeing_values_produce_no_constraint() {
        let assertion = 7;
        let evidence = [(&assertion, ClaimId::from_digest([2; 32]))];
        assert!(ConstraintEvidence::collect(&ScalarValue::Absent, evidence, u32::ne).is_none());
        let value = ScalarValue::Resolved {
            support: support(7, 1),
        };
        assert!(ConstraintEvidence::collect(&value, evidence, u32::ne).is_none());
    }
    #[test]
    fn contradiction_support_is_ordered_and_deduplicated_without_agreeing_evidence() {
        let value = ScalarValue::Resolved {
            support: support(7, 1),
        };
        let same = 7;
        let contrary = 9;
        let claim = ClaimId::from_digest([2; 32]);
        let selected = ConstraintEvidence::collect(
            &value,
            [
                (&same, ClaimId::from_digest([3; 32])),
                (&contrary, claim),
                (&contrary, claim),
            ],
            u32::ne,
        )
        .unwrap();
        assert_eq!(selected.effective, [support(7, 1)]);
        assert_eq!(selected.evidence, [support(9, 2)]);
    }
    #[test]
    fn a_constraint_retains_only_the_contradicted_unresolved_contenders() {
        let value = ScalarValue::Unresolved {
            candidates: vec![support(7, 1), support(9, 2)],
        };
        let evidence = 7;
        let selected = ConstraintEvidence::collect(
            &value,
            [(&evidence, ClaimId::from_digest([3; 32]))],
            u32::ne,
        )
        .unwrap();
        assert_eq!(selected.effective, [support(9, 2)]);
        assert_eq!(selected.evidence, [support(7, 3)]);
    }
    #[test]
    fn contextual_support_changes_conflict_identity_without_changing_the_winner() {
        let value = ScalarValue::Resolved {
            support: support(7, 1),
        };
        let assertion = 9;
        let evidence = [(&assertion, ClaimId::from_digest([2; 32]))];
        let fact = FactKey::builder()
            .element(crate::Element::Type {
                type_id: precision_types::TypeId::from_digest([1; 32]),
            })
            .kind(crate::FactKind::DataType)
            .build();
        let base = ConstraintEvidence::collect(&value, evidence, u32::ne)
            .unwrap()
            .into_conflict(fact, &value, |_, _| ConstraintViolation::FunctionOverlap {
                functions: Vec::new(),
            });
        let context = ClaimId::from_digest([3; 32]);
        let contextual = ConstraintEvidence::collect(&value, evidence, u32::ne)
            .unwrap()
            .into_conflict_with_context(fact, &value, |_, _| {
                (
                    ConstraintViolation::FunctionOverlap {
                        functions: Vec::new(),
                    },
                    vec![context, context],
                )
            });
        assert_ne!(base.id(), contextual.id());
        assert_eq!(contextual.outcome(), base.outcome());
        assert_eq!(
            contextual.claims(),
            [
                ClaimId::from_digest([1; 32]),
                ClaimId::from_digest([2; 32]),
                context
            ]
        );
    }

    #[test]
    fn final_support_and_context_join_original_evidence_without_duplicate_participants() {
        let original = ScalarValue::Resolved {
            support: support(7, 1),
        };
        let first = ClaimId::from_digest([3; 32]);
        let second = ClaimId::from_digest([4; 32]);
        let context = ClaimId::from_digest([5; 32]);
        let final_value = ScalarValue::Resolved {
            support: ValueSupport::builder()
                .value(11)
                .claims(vec![first, second])
                .build(),
        };
        let contrary = 9;
        let fact = FactKey::builder()
            .element(crate::Element::Type {
                type_id: precision_types::TypeId::from_digest([1; 32]),
            })
            .kind(crate::FactKind::DataType)
            .build();
        let conflict = ConstraintEvidence::collect(
            &original,
            [(&contrary, ClaimId::from_digest([2; 32]))],
            u32::ne,
        )
        .unwrap()
        .into_conflict_with_context(fact, &final_value, |_, _| {
            (
                ConstraintViolation::FunctionOverlap {
                    functions: Vec::new(),
                },
                vec![second, context, first, context],
            )
        });
        assert_eq!(
            conflict.claims(),
            [
                ClaimId::from_digest([1; 32]),
                ClaimId::from_digest([2; 32]),
                first,
                second,
                context,
            ]
        );
        assert_eq!(
            conflict.outcome(),
            &ConflictOutcome::Chosen {
                claims: vec![first, second],
            }
        );
        assert_eq!(
            conflict.id(),
            ConflictId::derive(
                &fact,
                ConflictCategory::ConstraintViolation,
                conflict.claims()
            )
        );
        assert_ne!(
            conflict.id(),
            ConflictId::derive(
                &fact,
                ConflictCategory::ConstraintViolation,
                &[
                    ClaimId::from_digest([1; 32]),
                    ClaimId::from_digest([2; 32]),
                    context
                ],
            )
        );
        conflict.validate().unwrap();
    }
}
