use super::{value_contest::ValueContest, value_support::ValueSupport};
use crate::{ReturnBehavior, claims::ClaimId};
use serde::Serialize;

/// Scalar arbitration outcome, including absent values and unresolved ties.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ScalarValue<T> {
    /// No applicable ranked assertion remains.
    Absent,
    /// One value is effective with its retained support.
    Resolved {
        /// Winning value and every supporting claim.
        support: ValueSupport<T>,
    },
    /// Equal-ranked incompatible values; no value is effective.
    Unresolved {
        /// Competing values and their support in value order.
        candidates: Vec<ValueSupport<T>>,
    },
}

impl ScalarValue<ReturnBehavior> {
    pub(super) fn proves_no_return(&self) -> bool {
        matches!(self, Self::Resolved { support } if *support.value() == ReturnBehavior::DoesNotReturn)
    }
}

impl<T: precision_wire_model::WireValue> ScalarValue<T> {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::scalar_value_view::ScalarValueView<'_, T> {
        super::scalar_value_view::ScalarValueView::new(self)
    }

    fn projection(&self) -> super::scalar_value_projection::ScalarValueProjection<'_> {
        match self {
            Self::Absent => super::scalar_value_projection::ScalarValueProjection::Absent,
            Self::Resolved { support } => {
                super::scalar_value_projection::ScalarValueProjection::Resolved(support)
            }
            Self::Unresolved { candidates } => {
                super::scalar_value_projection::ScalarValueProjection::Unresolved(candidates)
            }
        }
    }
}

impl<T: precision_wire_model::WireValue> precision_wire_model::WireValue for ScalarValue<T> {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.projection(), visitor)
    }
}

impl<T: precision_wire_model::WireValue> precision_wire_model::WireObject for ScalarValue<T> {
    fn visit_members(
        &self,
        visitor: &mut precision_wire_model::MemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_members(&self.projection(), visitor)
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_represented_members(&self.projection(), visitor)
    }
}

impl<T: Ord + Clone> ScalarValue<T> {
    /// Own the values and support of a completed contest.
    pub(super) fn from_contest(contest: &ValueContest<'_, T>) -> Self {
        let support = |value: &T, claims: &[ClaimId]| {
            ValueSupport::builder()
                .value(value.clone())
                .claims(claims.to_vec())
                .build()
        };
        if let Some((value, claims)) = contest.winner() {
            Self::Resolved {
                support: support(value, claims),
            }
        } else if contest.contenders.is_empty() {
            Self::Absent
        } else {
            Self::Unresolved {
                candidates: contest
                    .contenders
                    .iter()
                    .map(|(value, claims)| support(value, claims))
                    .collect(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn empty_contests_have_no_scalar_value() {
        let contest = ValueContest::<u32> {
            contenders: BTreeMap::new(),
            pinned: false,
        };
        assert_eq!(ScalarValue::from_contest(&contest), ScalarValue::Absent);
    }

    #[test]
    fn scalar_outcomes_preserve_values_and_claim_support() {
        let claims = vec![ClaimId::from_digest([1; 32])];
        let mut contest = ValueContest {
            contenders: BTreeMap::from([(&7_u32, claims.clone())]),
            pinned: false,
        };
        let ScalarValue::Resolved { support } = ScalarValue::from_contest(&contest) else {
            panic!("one contender resolves")
        };
        assert_eq!(*support.value(), 7);
        assert_eq!(support.claims(), claims);
        assert_eq!(serde_json::to_value(&support).unwrap()["value"], 7);
        contest.contenders.insert(&9, Vec::new());
        let ScalarValue::Unresolved { candidates } = ScalarValue::from_contest(&contest) else {
            panic!("two contenders stay unresolved")
        };
        assert_eq!(
            candidates
                .iter()
                .map(ValueSupport::value)
                .copied()
                .collect::<Vec<_>>(),
            vec![7, 9]
        );
    }
}
