use std::cmp::Ordering;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::super::resolution_admission_error::ResolutionAdmissionError;

/// Eligible evidence indices grouped in semantic assertion order.
pub(in crate::arbitration) struct EvidenceIndex<'memory, 'resources, A: ResourceAdmission + ?Sized>
{
    indices: Vec<usize>,
    groups: usize,
    _backing: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized> EvidenceIndex<'memory, 'resources, A> {
    /// Counts, admits and sorts the exact eligible evidence without cloning assertions.
    pub(in crate::arbitration) fn collect<E>(
        source_count: usize,
        memory: &'memory ScopedMemory<'resources, A>,
        eligible: &mut impl FnMut(
            usize,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<bool, ResolutionAdmissionError<E>>,
        compare: &mut impl FnMut(
            usize,
            usize,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<Ordering, ResolutionAdmissionError<E>>,
        identity: &impl Fn(usize) -> crate::ClaimId,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Self>, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let mut count = 0;
        for index in 0..source_count {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if eligible(index, checkpoint)? {
                count = super::super::checked_entry_count::checked_increment(count, memory)?;
            }
        }
        if count == 0 {
            return Ok(None);
        }
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let scratch_frame = memory
            .reserve((size_of::<Vec<usize>>() + size_of::<MemoryReservation<'_, '_, A>>()) as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let bytes = memory
            .checked_product(count as u64, size_of::<usize>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut backing = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut scratch_backing = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut indices = Vec::new();
        indices
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut scratch = Vec::new();
        scratch
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        for index in 0..source_count {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if eligible(index, checkpoint)? {
                if indices.len() == count {
                    let actual =
                        super::super::checked_entry_count::checked_increment(count, memory)?;
                    return Err(ResolutionAdmissionError::EvidenceReplay {
                        expected: count,
                        actual,
                    });
                }
                indices.push(index);
            }
        }
        if indices.len() != count {
            return Err(ResolutionAdmissionError::EvidenceReplay {
                expected: count,
                actual: indices.len(),
            });
        }
        super::super::ordered_index_sort::sort_indices(
            &mut indices,
            &mut backing,
            &mut scratch,
            &mut scratch_backing,
            &mut |left, right, checkpoint| {
                Ok(compare(left, right, checkpoint)?
                    .then_with(|| identity(left).cmp(&identity(right))))
            },
            checkpoint,
        )?;
        let mut groups = 1;
        for &[first, second] in indices.array_windows() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if compare(first, second, checkpoint)? != Ordering::Equal {
                groups = super::super::checked_entry_count::checked_increment(groups, memory)?;
            }
        }
        drop(scratch);
        drop(scratch_backing);
        drop(scratch_frame);
        Ok(Some(Self {
            indices,
            groups,
            _backing: backing,
            _frame: frame,
        }))
    }

    pub(in crate::arbitration) fn indices(&self) -> &[usize] {
        &self.indices
    }
    pub(in crate::arbitration) fn groups(&self) -> usize {
        self.groups
    }
}

#[cfg(test)]
mod tests {
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds, ScopedMemory};

    use super::{EvidenceIndex, ResolutionAdmissionError};
    use crate::ClaimId;

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
        #[error("checkpoint stopped")]
        Checkpoint,
    }

    #[test]
    fn evidence_order_groups_equal_values_and_preserves_every_stop() {
        let values = [2, 1, 2, 1];
        let identities = [
            ClaimId::from_digest([4; 32]),
            ClaimId::from_digest([3; 32]),
            ClaimId::from_digest([2; 32]),
            ClaimId::from_digest([1; 32]),
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let mut checks = 0;
        let result = EvidenceIndex::collect(
            values.len(),
            &memory,
            &mut |_, _| Ok(true),
            &mut |left, right, checkpoint| {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                Ok(values[left].cmp(&values[right]))
            },
            &|index| identities[index],
            &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(result.indices(), &[3, 1, 2, 0]);
        assert_eq!(result.groups(), 2);
        drop(result);
        for stop_at in 1..=checks {
            let mut reached = 0;
            let stopped = EvidenceIndex::collect(
                values.len(),
                &memory,
                &mut |_, _| Ok(true),
                &mut |left, right, checkpoint| {
                    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                    Ok(values[left].cmp(&values[right]))
                },
                &|index| identities[index],
                &mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop::Checkpoint)
                    } else {
                        Ok(())
                    }
                },
            );
            assert!(matches!(
                stopped,
                Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
            ));
            assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
