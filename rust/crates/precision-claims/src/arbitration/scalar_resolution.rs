use super::{
    claim_standings::ClaimStandings, conflict::Conflict, conflict_category::ConflictCategory,
    scalar_value::ScalarValue, value_claims::ValueClaims, value_conflict::conflict_among,
    value_contest::ValueContest,
};
use crate::facts::FactKey;

/// Scalar outcome with every claim standing and optional whole-slot disagreement.
pub(super) struct ScalarResolution<T> {
    pub(super) value: ScalarValue<T>,
    pub(super) standings: ClaimStandings,
    pub(super) conflict: Option<Conflict>,
}

impl<T: Ord + Clone> ScalarResolution<T> {
    /// Resolves selected values, optionally refuting incompatible automatic assertions.
    pub(super) fn decide(
        fact: FactKey,
        claims: ValueClaims<'_, T>,
        refutation: Option<&T>,
    ) -> Self {
        let has_refuter = refutation.is_some_and(|value| {
            claims
                .proposals
                .iter()
                .any(|proposal| proposal.value == value)
        });
        Self::decide_constrained(fact, claims, |value| {
            has_refuter && Some(value) != refutation
        })
    }

    /// Applies proven constraints without replacing human decisions or inventing a value.
    pub(super) fn decide_constrained(
        fact: FactKey,
        claims: ValueClaims<'_, T>,
        contradicts: impl Fn(&T) -> bool,
    ) -> Self {
        let ValueClaims {
            mut standings,
            proposals,
            precedence: _,
        } = claims;
        let (contest, refuted) =
            ValueContest::decide_constrained(&proposals, &mut standings, contradicts);
        let conflict = conflict_among(
            fact,
            &proposals,
            &contest,
            refuted.then_some(ConflictCategory::Refutation),
        );
        Self {
            value: ScalarValue::from_contest(&contest),
            standings,
            conflict,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arbitration::claim_precedence::ClaimPrecedence;
    use crate::{ClaimId, ClaimStanding};
    use crate::{
        arbitration::value_proposal::ValueProposal,
        facts::{Element, FactKind},
        policies::Rank,
        provenance::EvidenceClass,
    };
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
    #[test]
    fn scalar_resolution_retains_absence_ties_and_explicit_refutations() {
        let fact = FactKey::builder()
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(7)),
            ))
            .kind(FactKind::NoReturn)
            .build();
        let absent = ScalarResolution::<u32>::decide(
            fact,
            ValueClaims {
                precedence: ClaimPrecedence::default(),
                standings: ClaimStandings::default(),
                proposals: Vec::new(),
            },
            None,
        );
        assert_eq!(absent.value, ScalarValue::Absent);
        assert!(absent.conflict.is_none());
        let claims = || ValueClaims {
            precedence: ClaimPrecedence::default(),
            standings: ClaimStandings::default(),
            proposals: vec![
                ValueProposal {
                    claim: ClaimId::from_digest([1; 32]),
                    value: &7,
                    rank: Rank::Listed(0),
                    evidence: EvidenceClass::Exact,
                },
                ValueProposal {
                    claim: ClaimId::from_digest([2; 32]),
                    value: &9,
                    rank: Rank::Listed(0),
                    evidence: EvidenceClass::Exact,
                },
            ],
        };
        let tied = ScalarResolution::decide(fact, claims(), None);
        assert!(
            matches!(tied.value, ScalarValue::Unresolved { candidates } if candidates.len() == 2)
        );
        assert!(tied.standings.values().all(|s| *s == ClaimStanding::Tied));
        let constrained = ScalarResolution::decide_constrained(fact, claims(), |value| *value < 10);
        assert_eq!(constrained.value, ScalarValue::Absent);
        assert!(
            constrained
                .standings
                .values()
                .all(|standing| *standing == ClaimStanding::Overruled)
        );
        assert_eq!(
            constrained.conflict.unwrap().category(),
            ConflictCategory::Refutation
        );
        let resolved = ScalarResolution::decide(fact, claims(), Some(&9));
        assert!(
            matches!(resolved.value, ScalarValue::Resolved { support } if *support.value() == 9)
        );
        assert_eq!(
            resolved.conflict.unwrap().category(),
            ConflictCategory::Refutation
        );
        assert_eq!(
            resolved.standings[&ClaimId::from_digest([1; 32])],
            ClaimStanding::Overruled
        );
        assert_eq!(
            resolved.standings[&ClaimId::from_digest([2; 32])],
            ClaimStanding::Effective
        );
    }
}
