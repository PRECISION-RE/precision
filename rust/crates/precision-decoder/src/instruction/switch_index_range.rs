use super::constants::INCLUSIVE_BOUND_STEP;
use super::{GuardEdge, UnsignedCondition};

/// Index values that a guard of an unsigned bound admits on one successor, counted from zero.
///
/// The range carries no coordinate: it is the count of values, which each owner places at its own table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchIndexRange {
    count: u64,
}

impl SwitchIndexRange {
    /// The index range that a guard of `condition` against `bound` admits on `edge`.
    ///
    /// Returns `None` when the edge admits no bounded index, such as the taken edge of an `above` guard.
    #[must_use]
    pub fn from_guard(bound: u32, condition: UnsignedCondition, edge: GuardEdge) -> Option<Self> {
        let bound = u64::from(bound);
        let count = match (condition, edge) {
            (UnsignedCondition::Above, GuardEdge::Fallthrough)
            | (UnsignedCondition::BelowOrEqual, GuardEdge::Taken) => bound + INCLUSIVE_BOUND_STEP,
            (UnsignedCondition::AboveOrEqual, GuardEdge::Fallthrough)
            | (UnsignedCondition::Below, GuardEdge::Taken) => bound,
            _ => return None,
        };
        Some(Self { count })
    }

    /// Number of admitted index values, which are the values from zero up to this count.
    #[must_use]
    pub const fn count(self) -> u64 {
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::{GuardEdge, SwitchIndexRange, UnsignedCondition};

    fn count(condition: UnsignedCondition, edge: GuardEdge, bound: u32) -> Option<u64> {
        SwitchIndexRange::from_guard(bound, condition, edge).map(SwitchIndexRange::count)
    }

    #[test]
    fn an_above_guard_on_the_fallthrough_admits_the_bound_inclusively() {
        assert_eq!(
            count(UnsignedCondition::Above, GuardEdge::Fallthrough, 3),
            Some(4)
        );
    }

    #[test]
    fn an_above_or_equal_guard_on_the_fallthrough_admits_the_bound_exclusively() {
        assert_eq!(
            count(UnsignedCondition::AboveOrEqual, GuardEdge::Fallthrough, 3),
            Some(3)
        );
    }

    #[test]
    fn a_below_guard_on_the_taken_edge_admits_the_bound_exclusively() {
        assert_eq!(
            count(UnsignedCondition::Below, GuardEdge::Taken, 3),
            Some(3)
        );
    }

    #[test]
    fn a_below_or_equal_guard_on_the_taken_edge_admits_the_bound_inclusively() {
        assert_eq!(
            count(UnsignedCondition::BelowOrEqual, GuardEdge::Taken, 3),
            Some(4)
        );
    }

    #[test]
    fn the_other_edges_admit_no_bounded_index() {
        for (condition, edge) in [
            (UnsignedCondition::Above, GuardEdge::Taken),
            (UnsignedCondition::AboveOrEqual, GuardEdge::Taken),
            (UnsignedCondition::Below, GuardEdge::Fallthrough),
            (UnsignedCondition::BelowOrEqual, GuardEdge::Fallthrough),
        ] {
            assert_eq!(count(condition, edge, 3), None, "{condition:?} {edge:?}");
        }
    }

    #[test]
    fn a_full_width_bound_counts_without_overflow() {
        assert_eq!(
            count(UnsignedCondition::Above, GuardEdge::Fallthrough, u32::MAX),
            Some(1 << 32)
        );
    }
}
