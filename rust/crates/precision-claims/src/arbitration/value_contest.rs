use std::collections::BTreeMap;

use super::claim_standing::ClaimStanding;
use super::claim_standings::ClaimStandings;
use super::value_proposal::ValueProposal;
use crate::claims::ClaimId;
use crate::policies::Rank;

/// Best-ranked values and every claim supporting each remaining value.
pub(super) struct ValueContest<'a, T: Ord> {
    pub(super) contenders: BTreeMap<&'a T, Vec<ClaimId>>,
    pub(super) pinned: bool,
}

impl<'a, T: Ord> ValueContest<'a, T> {
    /// Rank assertions, preserving unresolved ties and support from lower ranks.
    pub(super) fn decide(
        proposals: &[ValueProposal<'a, T>],
        standings: &mut ClaimStandings,
    ) -> Self {
        let pinned = proposals
            .iter()
            .any(|proposal| proposal.rank == Rank::Pinned);
        let best = proposals
            .iter()
            .filter(|proposal| !pinned || proposal.rank == Rank::Pinned)
            .map(ValueProposal::key)
            .min();
        let mut contenders: BTreeMap<&T, Vec<ClaimId>> = BTreeMap::new();
        let mut beaten = Vec::new();
        for proposal in proposals {
            if Some(proposal.key()) == best {
                contenders
                    .entry(proposal.value)
                    .or_default()
                    .push(proposal.claim);
            } else {
                beaten.push(proposal);
            }
        }
        let tied = contenders.len() > 1;
        let winner = if tied {
            None
        } else {
            contenders.keys().next().copied()
        };
        for proposal in beaten {
            if winner == Some(proposal.value) {
                contenders
                    .entry(proposal.value)
                    .or_default()
                    .push(proposal.claim);
            } else {
                standings.insert(proposal.claim, ClaimStanding::Overruled);
            }
        }
        let standing = if tied {
            ClaimStanding::Tied
        } else {
            ClaimStanding::Effective
        };
        for claims in contenders.values_mut() {
            claims.sort_unstable();
            for claim in claims.iter() {
                standings.insert(*claim, standing);
            }
        }
        Self { contenders, pinned }
    }

    /// Certain evidence refutes automatic alternatives; human pins retain their ordinary contest.
    pub(super) fn decide_refutable(
        proposals: &[ValueProposal<'a, T>],
        standings: &mut ClaimStandings,
        refuting: Option<&T>,
    ) -> (Self, bool) {
        let has_refuter =
            refuting.is_some_and(|value| proposals.iter().any(|proposal| proposal.value == value));
        Self::decide_constrained(proposals, standings, |value| {
            has_refuter && Some(value) != refuting
        })
    }

    /// Rejects contradicted automatic values without constructing a replacement value.
    pub(super) fn decide_constrained(
        proposals: &[ValueProposal<'a, T>],
        standings: &mut ClaimStandings,
        contradicts: impl Fn(&T) -> bool,
    ) -> (Self, bool) {
        if proposals
            .iter()
            .any(|proposal| proposal.rank == Rank::Pinned)
        {
            return (Self::decide(proposals, standings), false);
        }
        let mut refuted = false;
        let surviving: Vec<_> = proposals
            .iter()
            .filter_map(|proposal| {
                if contradicts(proposal.value) {
                    standings.insert(proposal.claim, ClaimStanding::Overruled);
                    refuted = true;
                    None
                } else {
                    Some(ValueProposal {
                        claim: proposal.claim,
                        value: proposal.value,
                        rank: proposal.rank,
                        evidence: proposal.evidence,
                    })
                }
            })
            .collect();
        (Self::decide(&surviving, standings), refuted)
    }

    /// Only remaining value and its supporting claims; absent for empty contests and ties.
    pub(super) fn winner(&self) -> Option<(&'a T, &[ClaimId])> {
        match self.contenders.len() {
            1 => self
                .contenders
                .first_key_value()
                .map(|(value, claims)| (*value, claims.as_slice())),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provenance::EvidenceClass;

    #[test]
    fn a_pinned_value_keeps_lower_rank_support_and_overrules_other_values() {
        let human = ClaimId::from_digest([1; 32]);
        let supporter = ClaimId::from_digest([2; 32]);
        let opponent = ClaimId::from_digest([3; 32]);
        let proposals = [
            ValueProposal {
                claim: human,
                value: &true,
                rank: Rank::Pinned,
                evidence: EvidenceClass::Unanchored,
            },
            ValueProposal {
                claim: supporter,
                value: &true,
                rank: Rank::Listed(9),
                evidence: EvidenceClass::Exact,
            },
            ValueProposal {
                claim: opponent,
                value: &false,
                rank: Rank::Listed(0),
                evidence: EvidenceClass::Exact,
            },
        ];
        let mut standings = ClaimStandings::default();
        let contest = ValueContest::decide(&proposals, &mut standings);
        assert!(contest.pinned);
        assert_eq!(
            contest.winner(),
            Some((&true, [human, supporter].as_slice()))
        );
        assert_eq!(standings.get(&opponent), Some(&ClaimStanding::Overruled));
    }

    #[test]
    fn equal_rank_pinned_values_conflict_without_an_arrival_order_winner() {
        let left = ClaimId::from_digest([1; 32]);
        let right = ClaimId::from_digest([2; 32]);
        let proposals = [
            ValueProposal {
                claim: left,
                value: &7_u32,
                rank: Rank::Pinned,
                evidence: EvidenceClass::Unanchored,
            },
            ValueProposal {
                claim: right,
                value: &9_u32,
                rank: Rank::Pinned,
                evidence: EvidenceClass::Exact,
            },
        ];
        let mut standings = ClaimStandings::default();
        let contest = ValueContest::decide(&proposals, &mut standings);
        assert_eq!(contest.winner(), None);
        assert_eq!(contest.contenders.len(), 2);
        assert_eq!(standings.get(&left), Some(&ClaimStanding::Tied));
        assert_eq!(standings.get(&right), Some(&ClaimStanding::Tied));
    }
    #[test]
    fn refutation_requires_a_live_refuting_value_and_preserves_pins() {
        let positive = ClaimId::from_digest([7; 32]);
        let negative = ClaimId::from_digest([9; 32]);
        let mut proposals = vec![ValueProposal {
            claim: negative,
            value: &false,
            rank: Rank::Listed(0),
            evidence: EvidenceClass::Exact,
        }];
        let mut standings = ClaimStandings::default();
        let (absent, refuted) =
            ValueContest::decide_refutable(&proposals, &mut standings, Some(&true));
        assert!(!refuted);
        assert_eq!(absent.winner(), Some((&false, [negative].as_slice())));
        proposals.push(ValueProposal {
            claim: positive,
            value: &true,
            rank: Rank::Listed(9),
            evidence: EvidenceClass::Exact,
        });
        let (observed, refuted) =
            ValueContest::decide_refutable(&proposals, &mut standings, Some(&true));
        assert!(refuted);
        assert_eq!(observed.winner(), Some((&true, [positive].as_slice())));
        assert_eq!(standings.get(&negative), Some(&ClaimStanding::Overruled));
        proposals[0].rank = Rank::Pinned;
        let (pinned, refuted) =
            ValueContest::decide_refutable(&proposals, &mut standings, Some(&true));
        assert!(!refuted);
        assert_eq!(pinned.winner(), Some((&false, [negative].as_slice())));
    }
}

#[cfg(test)]
mod constraint_tests {
    use super::*;
    use crate::EvidenceClass;
    #[test]
    fn constraints_can_refute_every_automatic_value_without_inventing_a_replacement() {
        let claim = ClaimId::from_digest([1; 32]);
        let proposals = [ValueProposal {
            claim,
            value: &7,
            rank: Rank::Listed(0),
            evidence: EvidenceClass::Exact,
        }];
        let mut standings = ClaimStandings::default();
        let (contest, refuted) =
            ValueContest::decide_constrained(&proposals, &mut standings, |size| *size < 8);
        assert!(refuted);
        assert_eq!(contest.winner(), None);
        assert_eq!(standings[&claim], ClaimStanding::Overruled);
    }
    #[test]
    fn constraints_select_surviving_evidence_and_never_displace_a_pin() {
        let smaller = ClaimId::from_digest([1; 32]);
        let larger = ClaimId::from_digest([2; 32]);
        let mut proposals = [
            ValueProposal {
                claim: smaller,
                value: &7,
                rank: Rank::Listed(0),
                evidence: EvidenceClass::Exact,
            },
            ValueProposal {
                claim: larger,
                value: &12,
                rank: Rank::Listed(1),
                evidence: EvidenceClass::Exact,
            },
        ];
        let mut standings = ClaimStandings::default();
        let (contest, refuted) =
            ValueContest::decide_constrained(&proposals, &mut standings, |size| *size < 8);
        assert!(refuted);
        assert_eq!(contest.winner(), Some((&12, [larger].as_slice())));
        assert_eq!(standings[&smaller], ClaimStanding::Overruled);
        proposals[0].rank = Rank::Pinned;
        let (contest, refuted) =
            ValueContest::decide_constrained(&proposals, &mut standings, |size| *size < 8);
        assert!(!refuted);
        assert!(contest.pinned);
        assert_eq!(contest.winner(), Some((&7, [smaller].as_slice())));
        assert_eq!(standings[&smaller], ClaimStanding::Effective);
    }
}
