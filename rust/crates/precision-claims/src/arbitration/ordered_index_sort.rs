use std::cmp::Ordering;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::resolution_admission_error::ResolutionAdmissionError;

/// Stable checked ordering of admitted index buffers.
#[expect(
    clippy::indexing_slicing,
    reason = "both cursors stay within their run of the indices"
)]
pub(super) fn sort_indices<'memory, 'resources, A, E>(
    indices: &mut Vec<usize>,
    reservation: &mut MemoryReservation<'memory, 'resources, A>,
    scratch: &mut Vec<usize>,
    scratch_reservation: &mut MemoryReservation<'memory, 'resources, A>,
    compare: &mut impl FnMut(
        usize,
        usize,
        &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Ordering, ResolutionAdmissionError<E>>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<(), ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + 'static,
{
    let mut width = 1usize;
    while width < indices.len() {
        scratch.clear();
        let mut start = 0usize;
        while start < indices.len() {
            let middle = start.saturating_add(width).min(indices.len());
            let end = middle.saturating_add(width).min(indices.len());
            let mut left = start;
            let mut right = middle;
            while left < middle || right < end {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                let left_first = if right == end {
                    true
                } else if left == middle {
                    false
                } else {
                    compare(indices[left], indices[right], checkpoint)? != Ordering::Greater
                };
                if left_first {
                    scratch.push(indices[left]);
                    left += 1;
                } else {
                    scratch.push(indices[right]);
                    right += 1;
                }
            }
            start = end;
        }
        std::mem::swap(indices, scratch);
        std::mem::swap(reservation, scratch_reservation);
        width = width.saturating_mul(2);
    }
    Ok(())
}
