use std::cmp::Ordering;
use std::ops::Range;

use precision_resource_bounds::ResourceAdmission;

use super::checked_value_contest::CheckedValueContest;
use super::resolution_admission_error::ResolutionAdmissionError;

/// Finds the next equal-value group in the admitted contender order.
#[expect(
    clippy::indexing_slicing,
    reason = "the contenders are positions of the proposals"
)]
pub(super) fn next_group<A, T, E>(
    contest: &CheckedValueContest<'_, '_, '_, A, T>,
    cursor: &mut usize,
    compare: &mut impl FnMut(&T, &T, &mut dyn FnMut() -> Result<(), E>) -> Result<Ordering, E>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Option<Range<usize>>, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
    let start = *cursor;
    if start >= contest.contenders.len() {
        return Ok(None);
    }
    let first = contest.claims.proposals[contest.contenders[start]].value;
    let mut end = start + 1;
    while end < contest.contenders.len() {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let next = contest.claims.proposals[contest.contenders[end]].value;
        if compare(first, next, checkpoint).map_err(ResolutionAdmissionError::Stopped)?
            != Ordering::Equal
        {
            break;
        }
        end += 1;
    }
    *cursor = end;
    Ok(Some(start..end))
}

/// Counts distinct groups with the same comparison and checkpoint semantics.
pub(super) fn count_groups<A, T, E>(
    contest: &CheckedValueContest<'_, '_, '_, A, T>,
    compare: &mut impl FnMut(&T, &T, &mut dyn FnMut() -> Result<(), E>) -> Result<Ordering, E>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<usize, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let mut count = 0;
    let mut cursor = 0;
    while next_group(contest, &mut cursor, compare, checkpoint)?.is_some() {
        count = super::checked_entry_count::checked_increment(count, contest.claims.memory)?;
    }
    Ok(count)
}
