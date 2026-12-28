use super::conflict_member::ConflictMember;
use super::{
    conflict::Conflict, conflict_category::ConflictCategory, conflict_id::ConflictId,
    conflict_outcome::ConflictOutcome, value_contest::ValueContest, value_proposal::ValueProposal,
};
use crate::{claims::ClaimId, facts::FactKey};

/// Value disagreement before its fact and optional member scope are assigned.
pub(super) struct ValueDisagreement {
    category: ConflictCategory,
    outcome: ConflictOutcome,
    claims: Vec<ClaimId>,
}

impl ValueDisagreement {
    /// Retains incompatible live assertions and the ranked contest's outcome.
    pub(super) fn among<T: Ord>(
        proposals: &[ValueProposal<'_, T>],
        contest: &ValueContest<'_, T>,
        category_override: Option<ConflictCategory>,
    ) -> Option<Self> {
        let mut proposed: Vec<&T> = proposals.iter().map(|proposal| proposal.value).collect();
        proposed.sort_unstable();
        proposed.dedup();
        if proposed.len() < 2 {
            return None;
        }
        let mut claims: Vec<ClaimId> = proposals.iter().map(|proposal| proposal.claim).collect();
        claims.sort_unstable();
        let (category, outcome) = match contest.winner() {
            Some((_, winners)) => (
                if contest.pinned {
                    ConflictCategory::DecisionContested
                } else {
                    ConflictCategory::EvidenceDisagreement
                },
                ConflictOutcome::Chosen {
                    claims: winners.to_vec(),
                },
            ),
            None => (
                if contest.pinned {
                    ConflictCategory::HumanDecisionsDisagree
                } else {
                    ConflictCategory::EvidenceDisagreement
                },
                ConflictOutcome::Unresolved,
            ),
        };
        let category = category_override.unwrap_or(category);
        Some(Self {
            category,
            outcome,
            claims,
        })
    }

    /// Assigns a fact slot and optional membership position to the disagreement.
    pub(super) fn into_conflict(self, fact: FactKey, member: Option<ConflictMember>) -> Conflict {
        let id = match member {
            Some(member) => ConflictId::derive_member(&fact, self.category, &self.claims, member),
            None => ConflictId::derive(&fact, self.category, &self.claims),
        };
        Conflict::builder()
            .id(id)
            .fact(fact)
            .category(self.category)
            .outcome(self.outcome)
            .claims(self.claims)
            .maybe_member(member)
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        facts::{Element, FactKind},
        policies::Rank,
        provenance::EvidenceClass,
    };
    use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};

    #[test]
    fn membership_scopes_preserve_evidence_and_separate_conflict_identities() {
        let claims = [ClaimId::from_digest([1; 32]), ClaimId::from_digest([2; 32])];
        let proposals = [
            ValueProposal {
                claim: claims[0],
                value: &true,
                rank: Rank::Listed(0),
                evidence: EvidenceClass::Exact,
            },
            ValueProposal {
                claim: claims[1],
                value: &false,
                rank: Rank::Listed(0),
                evidence: EvidenceClass::Exact,
            },
        ];
        let contest = ValueContest::decide(&proposals, &mut crate::ClaimStandings::default());
        let fact = FactKey::builder()
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(0x1000)),
            ))
            .kind(FactKind::Name)
            .build();
        let make = |member: Option<StageAddress>| {
            ValueDisagreement::among(&proposals, &contest, None)
                .unwrap()
                .into_conflict(
                    fact,
                    member.map(|target| ConflictMember::CallTarget { target }),
                )
        };
        let whole = make(None);
        let runtime = make(Some(StageAddress::RuntimeImage(VirtualAddress::new(7))));
        let other = make(Some(StageAddress::RuntimeImage(VirtualAddress::new(9))));
        let file = make(Some(StageAddress::FileImage(FileOffset::new(7))));
        let ids = [whole.id(), runtime.id(), other.id(), file.id()];
        assert_eq!(
            ids.into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            4
        );
        assert_eq!(runtime.claims(), &claims);
        assert_eq!(runtime.outcome(), &ConflictOutcome::Unresolved);
        assert_eq!(
            runtime.member(),
            Some(ConflictMember::CallTarget {
                target: StageAddress::RuntimeImage(VirtualAddress::new(7))
            })
        );
        assert!(
            serde_json::to_value(&runtime)
                .unwrap()
                .get("member")
                .is_some()
        );
        assert!(
            serde_json::to_value(&whole)
                .unwrap()
                .get("member")
                .is_none()
        );
    }
}
