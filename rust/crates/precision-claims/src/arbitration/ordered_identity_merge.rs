use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::checked_entry_count::checked_increment;
use super::resolution_admission_error::ResolutionAdmissionError;

/// Merges ordered identity sequences while preserving the caller's checkpoint.
pub(super) fn next<T: Copy + Ord, E>(
    cursors: &mut [usize],
    value_at: &impl Fn(usize, usize) -> Option<T>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Option<T>, E> {
    let mut next = None;
    for (index, &cursor) in cursors.iter().enumerate() {
        checkpoint()?;
        if let Some(value) = value_at(index, cursor) {
            next = Some(next.map_or(value, |previous: T| previous.min(value)));
        }
    }
    if let Some(value) = next {
        for (index, cursor) in cursors.iter_mut().enumerate() {
            loop {
                checkpoint()?;
                if value_at(index, *cursor) != Some(value) {
                    break;
                }
                *cursor += 1;
            }
        }
    }
    Ok(next)
}

pub(super) type Admitted<'memory, 'resources, A, T> =
    (MemoryReservation<'memory, 'resources, A>, Vec<T>);

/// Reserves the exact backing before allocating the vector.
fn reserve<'memory, 'resources, A, T, E>(
    count: usize,
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<Admitted<'memory, 'resources, A, T>, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let bytes = memory
        .checked_product(count as u64, size_of::<T>() as u64)
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    let guard = memory
        .reserve(bytes)
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(ResolutionAdmissionError::Allocation)?;
    Ok((guard, values))
}

/// Starts one cursor per source. The caller retains the cursors through its final replay.
pub(super) fn cursors<'memory, 'resources, A, E>(
    count: usize,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Admitted<'memory, 'resources, A, usize>, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let (guard, mut cursors) = reserve(count, memory)?;
    for _ in 0..count {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        cursors.push(0);
    }
    Ok((guard, cursors))
}

/// Counts distinct identities, admits their storage, then checks the replay against that count.
pub(super) fn collect<'memory, 'resources, A, T, E>(
    cursors: &mut [usize],
    value_at: &impl Fn(usize, usize) -> Option<T>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Admitted<'memory, 'resources, A, T>, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    T: Copy + Ord,
    E: std::error::Error + From<A::Error> + 'static,
{
    let mut count = 0;
    while next(cursors, value_at, checkpoint)
        .map_err(ResolutionAdmissionError::Stopped)?
        .is_some()
    {
        count = checked_increment(count, memory)?;
    }
    for cursor in cursors.iter_mut() {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        *cursor = 0;
    }
    let (guard, mut values) = reserve(count, memory)?;
    while let Some(value) =
        next(cursors, value_at, checkpoint).map_err(ResolutionAdmissionError::Stopped)?
    {
        if values.len() == count {
            return Err(ResolutionAdmissionError::ConstraintSupportReplay {
                expected: count,
                actual: checked_increment(count, memory)?,
            });
        }
        values.push(value);
    }
    if values.len() != count {
        return Err(ResolutionAdmissionError::ConstraintSupportReplay {
            expected: count,
            actual: values.len(),
        });
    }
    Ok((guard, values))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use precision_resource_bounds::{ResourceBoundError, ResourceBounds, ScopedMemory};

    use super::{ResolutionAdmissionError, collect};

    #[test]
    fn replay_refuses_growth_and_shrinkage_and_releases_only_its_own_storage() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let before = memory.retained_bytes();
        for (first, replay) in [(1, 2), (2, 1)] {
            let previous = Cell::new(0);
            let length = Cell::new(first);
            let result = collect(
                &mut [0],
                &|_, cursor| {
                    if previous.replace(cursor) != 0 && cursor == 0 {
                        length.set(replay);
                    }
                    (cursor < length.get()).then_some(cursor)
                },
                &memory,
                &mut || Ok::<_, ResourceBoundError>(()),
            );
            assert!(matches!(
                result,
                Err(ResolutionAdmissionError::ConstraintSupportReplay { expected, actual })
                    if expected == first && actual == replay
            ));
            assert_eq!(memory.retained_bytes(), before);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
