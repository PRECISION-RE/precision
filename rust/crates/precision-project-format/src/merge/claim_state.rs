use precision_claims::{Claim, ClaimStatus, MemberValueMerge};
use serde::{Deserialize, Serialize};

/// What one side of a merge holds for one claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimState {
    /// The side does not hold the claim.
    Absent,
    /// The side holds the claim, active.
    Active,
    /// The side holds the claim, retracted.
    Retracted,
}

impl ClaimState {
    /// State of the claim `held` by a side, `None` when the side does not hold it.
    #[must_use]
    pub fn of(held: Option<&Claim>) -> Self {
        match held.map(Claim::status) {
            None => Self::Absent,
            Some(ClaimStatus::Active) => Self::Active,
            Some(ClaimStatus::Retracted) => Self::Retracted,
        }
    }

    /// The status a claim has in this state, `None` when the claim is absent.
    #[must_use]
    pub const fn status(self) -> Option<ClaimStatus> {
        match self {
            Self::Absent => None,
            Self::Active => Some(ClaimStatus::Active),
            Self::Retracted => Some(ClaimStatus::Retracted),
        }
    }

    /// State of the claim after merging three sides, and whether one side deleted what the other changed.
    ///
    /// An unchanged side yields to the other.
    /// Retraction wins over concurrent activation; deletion against a status change keeps the change and reports it.
    #[must_use]
    pub fn merge(base: Self, ours: Self, theirs: Self) -> (Self, bool) {
        Self::merge_parents(base, ours, &[theirs])
    }

    /// State and deletion contest across all actual parents against one ancestor.
    ///
    /// Unchanged parents yield; distinct changed states retain the changed status.
    /// Concurrent activation and retraction of an added claim retain the retraction without a deletion contest.
    #[must_use]
    pub fn merge_parents(base: Self, first: Self, remaining: &[Self]) -> (Self, bool) {
        let contested = match base {
            Self::Retracted => Self::Active,
            Self::Absent | Self::Active => Self::Retracted,
        };
        let remaining: Vec<_> = remaining.iter().collect();
        let merge = MemberValueMerge::merge(Some(&base), &first, &remaining, &contested);
        (
            *merge.kept(),
            !merge.alternatives().is_empty() && base != Self::Absent,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::ClaimState;
    use super::ClaimState::{Absent, Active, Retracted};

    const ALL: [ClaimState; 3] = [Absent, Active, Retracted];

    #[test]
    fn every_three_parent_state_combination_obeys_ancestor_relative_precedence() {
        for base in ALL {
            for first in ALL {
                for second in ALL {
                    for third in ALL {
                        let parents = [first, second, third];
                        let changed: Vec<_> = ALL
                            .into_iter()
                            .filter(|state| *state != base && parents.contains(state))
                            .collect();
                        let expected = match changed.as_slice() {
                            [] => (base, false),
                            [state] => (*state, false),
                            _ => match base {
                                Absent => (Retracted, false),
                                Active => (Retracted, true),
                                Retracted => (Active, true),
                            },
                        };
                        for order in [
                            [0, 1, 2],
                            [0, 2, 1],
                            [1, 0, 2],
                            [1, 2, 0],
                            [2, 0, 1],
                            [2, 1, 0],
                        ] {
                            assert_eq!(
                                ClaimState::merge_parents(
                                    base,
                                    parents[order[0]],
                                    &[parents[order[1]], parents[order[2]]],
                                ),
                                expected,
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn an_unchanged_side_yields_to_the_other_side() {
        for base in ALL {
            for other in ALL {
                assert_eq!(ClaimState::merge(base, base, other), (other, false));
                assert_eq!(ClaimState::merge(base, other, base), (other, false));
            }
        }
    }

    #[test]
    fn two_equal_changes_give_that_change() {
        for base in ALL {
            for changed in ALL {
                assert_eq!(ClaimState::merge(base, changed, changed), (changed, false));
            }
        }
    }

    #[test]
    fn a_retraction_wins_over_an_active_claim_without_conflict() {
        assert_eq!(
            ClaimState::merge(Absent, Active, Retracted),
            (Retracted, false)
        );
        assert_eq!(
            ClaimState::merge(Absent, Retracted, Active),
            (Retracted, false)
        );
        assert_eq!(ClaimState::merge(Active, Retracted, Absent).0, Retracted);
    }

    #[test]
    fn a_deletion_against_a_change_keeps_the_change_and_reports_it() {
        assert_eq!(
            ClaimState::merge(Active, Absent, Retracted),
            (Retracted, true)
        );
        assert_eq!(
            ClaimState::merge(Active, Retracted, Absent),
            (Retracted, true)
        );
        assert_eq!(ClaimState::merge(Retracted, Absent, Active), (Active, true));
    }

    #[test]
    fn the_merge_is_symmetric_in_the_state_and_the_report() {
        for base in ALL {
            for ours in ALL {
                for theirs in ALL {
                    assert_eq!(
                        ClaimState::merge(base, ours, theirs),
                        ClaimState::merge(base, theirs, ours),
                        "{base:?} {ours:?} {theirs:?}"
                    );
                }
            }
        }
    }
}
