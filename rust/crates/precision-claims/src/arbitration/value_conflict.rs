use super::{
    conflict::Conflict, conflict_category::ConflictCategory, value_contest::ValueContest,
    value_disagreement::ValueDisagreement, value_proposal::ValueProposal,
};
use crate::facts::FactKey;

/// Conflict among incompatible live assertions, preserving all participating claims.
pub(super) fn conflict_among<T: Ord>(
    fact: FactKey,
    proposals: &[ValueProposal<'_, T>],
    contest: &ValueContest<'_, T>,
    category_override: Option<ConflictCategory>,
) -> Option<Conflict> {
    ValueDisagreement::among(proposals, contest, category_override)
        .map(|disagreement| disagreement.into_conflict(fact, None))
}
