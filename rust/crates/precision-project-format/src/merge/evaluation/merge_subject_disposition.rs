/// Relationship between a committed subject and its semantic merge recomputation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeSubjectDisposition {
    /// Committed value equals a clean recomputation.
    Clean,
    /// Exact recomputed record already carries the unchanged kept value.
    DeferredToRecord,
    /// Contested recomputation lacks its record and retains no particular parent value.
    Open,
    /// Contested value equals a parent; intent cannot be inferred.
    SideTakenUnconfirmed,
    /// Clean recomputation differs from a committed parent value.
    CleanChangeLost,
    /// Committed value is an edit beyond the recomputed evidence.
    HandEdit,
}

impl MergeSubjectDisposition {
    /// Classifies parsed values with exact per-subject record deferral.
    #[must_use]
    pub fn classify<T: Eq>(
        recomputed: &T,
        committed: &T,
        parents: &[T],
        contested: bool,
        has_recomputed_record: bool,
    ) -> Self {
        if !contested {
            return if committed == recomputed {
                Self::Clean
            } else if parents.contains(committed) {
                Self::CleanChangeLost
            } else {
                Self::HandEdit
            };
        }
        if has_recomputed_record {
            return if committed == recomputed {
                Self::DeferredToRecord
            } else {
                Self::HandEdit
            };
        }
        if parents.contains(committed) {
            Self::SideTakenUnconfirmed
        } else if committed == recomputed {
            Self::Open
        } else {
            Self::HandEdit
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MergeSubjectDisposition::{
        self, Clean, CleanChangeLost, DeferredToRecord, HandEdit, Open, SideTakenUnconfirmed,
    };
    use crate::ClaimState::{Absent, Active, Retracted};

    #[test]
    fn deletion_against_change_keeps_both_parent_equal_results_unconfirmed() {
        for parents in [[Absent, Retracted], [Retracted, Absent]] {
            for committed in [Absent, Retracted] {
                assert_eq!(
                    MergeSubjectDisposition::classify(
                        &Retracted, &committed, &parents, true, false
                    ),
                    SideTakenUnconfirmed
                );
            }
            assert_eq!(
                MergeSubjectDisposition::classify(&Retracted, &Active, &parents, true, false),
                HandEdit
            );
        }
    }

    #[test]
    fn only_the_exact_record_with_its_kept_state_defers() {
        let parents = [Absent, Retracted];
        assert_eq!(
            MergeSubjectDisposition::classify(&Retracted, &Retracted, &parents, true, true),
            DeferredToRecord
        );
        assert_eq!(
            MergeSubjectDisposition::classify(&Retracted, &Retracted, &parents, true, false),
            SideTakenUnconfirmed
        );
        assert_eq!(
            MergeSubjectDisposition::classify(&Retracted, &Absent, &parents, true, true),
            HandEdit
        );
        assert_eq!(
            MergeSubjectDisposition::classify(&Retracted, &Active, &parents, true, true),
            HandEdit
        );
    }

    #[test]
    fn a_contested_base_value_without_its_record_is_open() {
        let parents = ["left policy", "right policy"];
        assert_eq!(
            MergeSubjectDisposition::classify(
                &"base policy",
                &"base policy",
                &parents,
                true,
                false
            ),
            Open
        );
        assert_eq!(
            MergeSubjectDisposition::classify(&"base policy", &"base policy", &parents, true, true),
            DeferredToRecord
        );
        assert_eq!(
            MergeSubjectDisposition::classify(
                &"base policy",
                &"hand policy",
                &parents,
                true,
                false
            ),
            HandEdit
        );
    }

    #[test]
    fn clean_loss_and_hand_edits_are_distinct_from_a_complete_clean_merge() {
        for parents in [[Active, Retracted], [Retracted, Active]] {
            assert_eq!(
                MergeSubjectDisposition::classify(&Retracted, &Retracted, &parents, false, false),
                Clean
            );
            assert_eq!(
                MergeSubjectDisposition::classify(&Retracted, &Active, &parents, false, false),
                CleanChangeLost
            );
            assert_eq!(
                MergeSubjectDisposition::classify(&Retracted, &Absent, &parents, false, false),
                HandEdit
            );
        }
    }

    #[test]
    fn octopus_parent_order_cannot_change_the_subject_classification() {
        for parents in [
            ["first", "second", "third"],
            ["first", "third", "second"],
            ["second", "first", "third"],
            ["second", "third", "first"],
            ["third", "first", "second"],
            ["third", "second", "first"],
        ] {
            assert_eq!(
                MergeSubjectDisposition::classify(&"recomputed", &"second", &parents, true, false),
                SideTakenUnconfirmed
            );
            assert_eq!(
                MergeSubjectDisposition::classify(&"recomputed", &"second", &parents, false, false),
                CleanChangeLost
            );
            assert_eq!(
                MergeSubjectDisposition::classify(&"recomputed", &"hand", &parents, true, false),
                HandEdit
            );
            assert_eq!(
                MergeSubjectDisposition::classify(
                    &"recomputed",
                    &"recomputed",
                    &parents,
                    true,
                    false
                ),
                Open
            );
        }
    }
}
