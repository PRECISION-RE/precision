use super::{SetMember, SetValue};
use crate::arbitration::{
    claim_standing::ClaimStanding, claim_standings::ClaimStandings,
    conflict_category::ConflictCategory, scalar_value::ScalarValue, value_claims::ValueClaims,
    value_contest::ValueContest, value_disagreement::ValueDisagreement,
    value_proposal::ValueProposal,
};
use crate::{
    claims::ClaimId,
    value::{Membership, MembershipEvidence, SetExtent},
};
use std::collections::{BTreeMap, BTreeSet};

/// Generic membership arbitration before disagreements acquire a fact-specific subject.
#[derive(bon::Builder)]
pub(crate) struct SetResolution<T> {
    pub(crate) value: SetValue<T>,
    pub(crate) standings: ClaimStandings,
    pub(crate) disagreements: Vec<(T, ValueDisagreement)>,
}

/// Arbitrates each proposed member; only intact closed assertions certify completeness.
pub(crate) fn resolve_set<T: Ord + Clone, S: MembershipEvidence<T>>(
    claims: ValueClaims<'_, S>,
    witnessed: &BTreeSet<T>,
    member_scope: impl Fn(&T) -> Option<crate::ConflictMember>,
    scoped_member: impl Fn(crate::ConflictMember) -> Option<T>,
) -> SetResolution<T> {
    let ValueClaims {
        mut standings,
        proposals,
        precedence,
    } = claims;
    let mut contributions: BTreeMap<ClaimId, BTreeSet<ClaimStanding>> = BTreeMap::new();
    let mut by_member: BTreeMap<T, Vec<ValueProposal<'_, Membership>>> = BTreeMap::new();
    let closed: Vec<_> = proposals
        .iter()
        .filter(|proposal| proposal.value.extent() == SetExtent::Closed)
        .collect();
    for proposal in &proposals {
        contributions.entry(proposal.claim).or_default();
        if let Some(scope) = precedence.member_scope(proposal.claim)
            && let Some(member) = scoped_member(scope)
        {
            by_member.entry(member).or_default();
        }
        for (member, membership) in proposal.value.explicit_memberships() {
            if !precedence.applies_to(proposal.claim, member_scope(member)) {
                continue;
            }
            by_member
                .entry(member.clone())
                .or_default()
                .push(membership_proposal(proposal, membership));
        }
    }
    let mut entries = Vec::with_capacity(by_member.len());
    let mut disagreements = Vec::new();
    for (member, mut membership_proposals) in by_member {
        for proposal in &closed {
            if precedence.applies_to(proposal.claim, member_scope(&member))
                && let Some(membership) = proposal.value.implicit_membership(&member)
            {
                membership_proposals.push(membership_proposal(proposal, membership));
            }
        }
        let mut member_standings = ClaimStandings::default();
        let suppressed = precedence.suppressed(member_scope(&member));
        membership_proposals.retain(|proposal| {
            if suppressed.contains(&proposal.claim) {
                member_standings.insert(proposal.claim, ClaimStanding::Overruled);
                false
            } else {
                true
            }
        });
        let (contest, refuted) = ValueContest::decide_refutable(
            &membership_proposals,
            &mut member_standings,
            witnessed.contains(&member).then_some(&Membership::Included),
        );
        for (claim, standing) in member_standings {
            contributions.entry(claim).or_default().insert(standing);
        }
        if let Some(disagreement) = ValueDisagreement::among(
            &membership_proposals,
            &contest,
            refuted.then_some(ConflictCategory::Refutation),
        ) {
            disagreements.push((member.clone(), disagreement));
        }
        entries.push(
            SetMember::builder()
                .member(member.clone())
                .membership(ScalarValue::from_contest(&contest))
                .build(),
        );
    }
    let mut closed_by = Vec::new();
    for proposal in &proposals {
        let states = contributions.get(&proposal.claim);
        let standing = contribution_standing(states);
        standings.insert(proposal.claim, standing);
        if proposal.value.extent() == SetExtent::Closed
            && standing == ClaimStanding::Effective
            && precedence.member_scope(proposal.claim).is_none()
        {
            closed_by.push(proposal.claim);
        }
    }
    closed_by.sort_unstable();
    SetResolution::builder()
        .value(
            SetValue::builder()
                .entries(entries)
                .closed_by(closed_by)
                .build(),
        )
        .standings(standings)
        .disagreements(disagreements)
        .build()
}

/// Whole-assertion standing from independently resolved membership contributions.
fn contribution_standing(states: Option<&BTreeSet<ClaimStanding>>) -> ClaimStanding {
    match states {
        None => ClaimStanding::Effective,
        Some(states)
            if states.is_empty()
                || (states.len() == 1 && states.contains(&ClaimStanding::Effective)) =>
        {
            ClaimStanding::Effective
        }
        Some(states) if states.contains(&ClaimStanding::Effective) => {
            ClaimStanding::PartiallyEffective
        }
        Some(states) if states.contains(&ClaimStanding::Tied) => ClaimStanding::Tied,
        Some(_) => ClaimStanding::Overruled,
    }
}

fn membership_proposal<S>(
    proposal: &ValueProposal<'_, S>,
    membership: Membership,
) -> ValueProposal<'static, Membership> {
    ValueProposal {
        claim: proposal.claim,
        rank: proposal.rank,
        evidence: proposal.evidence,
        value: match membership {
            Membership::Included => &Membership::Included,
            Membership::Excluded => &Membership::Excluded,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arbitration::claim_precedence::ClaimPrecedence;
    use crate::{policies::Rank, provenance::EvidenceClass, value::SetAssertion};

    #[test]
    fn empty_resolution_preserves_out_of_play_claims_without_certifying_completeness() {
        let claim = ClaimId::from_digest([1; 32]);
        let claims = ValueClaims::<SetAssertion<u32>> {
            precedence: ClaimPrecedence::default(),
            proposals: vec![],
            standings: ClaimStandings::from([(claim, ClaimStanding::Inapplicable)]),
        };
        let resolution = resolve_set(claims, &BTreeSet::new(), |_| None, |_| None);
        assert_eq!(resolution.value.entries(), []);
        assert_eq!(resolution.value.closed_by(), []);
        assert_eq!(
            resolution.standings.get(&claim),
            Some(&ClaimStanding::Inapplicable)
        );
        assert_eq!(resolution.disagreements.len(), 0);
    }

    #[test]
    fn generic_membership_refutation_retains_positive_support_and_invalidates_closure() {
        let declaration = SetAssertion::builder()
            .members(BTreeSet::from([7_u32]))
            .extent(SetExtent::Closed)
            .build();
        let observed = SetAssertion::builder()
            .members(BTreeSet::from([9_u32]))
            .extent(SetExtent::Open)
            .build();
        let ids = [ClaimId::from_digest([1; 32]), ClaimId::from_digest([2; 32])];
        let claims = ValueClaims {
            precedence: ClaimPrecedence::default(),
            standings: ClaimStandings::default(),
            proposals: vec![
                ValueProposal {
                    claim: ids[0],
                    value: &declaration,
                    rank: Rank::Listed(0),
                    evidence: EvidenceClass::Exact,
                },
                ValueProposal {
                    claim: ids[1],
                    value: &observed,
                    rank: Rank::Listed(9),
                    evidence: EvidenceClass::Exact,
                },
            ],
        };
        let resolution = resolve_set(claims, &BTreeSet::from([9]), |_| None, |_| None);
        assert_eq!(
            resolution
                .value
                .entries()
                .iter()
                .map(SetMember::member)
                .copied()
                .collect::<Vec<_>>(),
            [7, 9]
        );
        for entry in resolution.value.entries() {
            let ScalarValue::Resolved { support } = entry.membership() else {
                panic!("proven membership");
            };
            assert_eq!(*support.value(), Membership::Included);
        }
        assert_eq!(resolution.value.closed_by(), []);
        assert_eq!(
            resolution.standings.get(&ids[0]),
            Some(&ClaimStanding::PartiallyEffective)
        );
        assert_eq!(resolution.disagreements.len(), 1);
        assert_eq!(resolution.disagreements[0].0, 9);
    }
    #[derive(bon::Builder)]
    struct ExplicitMembership {
        member: u32,
        membership: Membership,
    }

    impl MembershipEvidence<u32> for ExplicitMembership {
        fn explicit_memberships<'a>(&'a self) -> impl Iterator<Item = (&'a u32, Membership)>
        where
            u32: 'a,
        {
            std::iter::once((&self.member, self.membership))
        }
        fn implicit_membership(&self, _: &u32) -> Option<Membership> {
            None
        }
        fn implicit_membership_checked<E>(
            &self,
            _: &u32,
            _: &mut impl FnMut(
                &u32,
                &u32,
                &mut dyn FnMut() -> Result<(), E>,
            ) -> Result<std::cmp::Ordering, E>,
            checkpoint: &mut impl FnMut() -> Result<(), E>,
        ) -> Result<Option<Membership>, E> {
            checkpoint()?;
            Ok(None)
        }
        fn extent(&self) -> SetExtent {
            SetExtent::Open
        }
    }

    #[test]
    fn an_explicit_removal_affects_only_its_member_without_closing_the_set() {
        let assertions = [
            ExplicitMembership::builder()
                .member(7)
                .membership(Membership::Excluded)
                .build(),
            ExplicitMembership::builder()
                .member(7)
                .membership(Membership::Included)
                .build(),
            ExplicitMembership::builder()
                .member(9)
                .membership(Membership::Included)
                .build(),
        ];
        let ids = [
            ClaimId::from_digest([1; 32]),
            ClaimId::from_digest([2; 32]),
            ClaimId::from_digest([3; 32]),
        ];
        let proposals = assertions
            .iter()
            .zip(ids)
            .enumerate()
            .map(|(index, (value, claim))| ValueProposal {
                claim,
                value,
                rank: if index == 0 {
                    Rank::Pinned
                } else {
                    Rank::Listed(0)
                },
                evidence: EvidenceClass::Exact,
            })
            .collect();
        let resolution = resolve_set(
            ValueClaims {
                precedence: ClaimPrecedence::default(),
                proposals,
                standings: ClaimStandings::default(),
            },
            &BTreeSet::new(),
            |_| None,
            |_| None,
        );
        let memberships: Vec<_> = resolution
            .value
            .entries()
            .iter()
            .map(|entry| {
                let ScalarValue::Resolved { support } = entry.membership() else {
                    panic!("explicit membership");
                };
                (*entry.member(), *support.value())
            })
            .collect();
        assert_eq!(
            memberships,
            [(7, Membership::Excluded), (9, Membership::Included)]
        );
        assert_eq!(resolution.value.closed_by(), []);
        assert_eq!(
            resolution.standings.get(&ids[1]),
            Some(&ClaimStanding::Overruled)
        );
        assert_eq!(
            resolution.standings.get(&ids[2]),
            Some(&ClaimStanding::Effective)
        );
        assert_eq!(resolution.disagreements.len(), 1);
        assert_eq!(resolution.disagreements[0].0, 7);
    }
}
