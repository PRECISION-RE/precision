use std::cmp::Ordering;

use crate::TypeId;

/// Compares ordered type identities while preserving the caller's checkpoint.
pub(super) fn compare_type_id_slices<E>(
    left: &[TypeId],
    right: &[TypeId],
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Ordering, E> {
    for (left, right) in left.iter().zip(right) {
        checkpoint()?;
        let ordering = left.cmp(right);
        if ordering != Ordering::Equal {
            return Ok(ordering);
        }
    }
    checkpoint()?;
    Ok(left.len().cmp(&right.len()))
}
