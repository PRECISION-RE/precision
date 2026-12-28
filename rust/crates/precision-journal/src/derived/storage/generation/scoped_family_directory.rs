use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::StoreRead;

use super::FamilyDirectory;
use crate::derived::isolation_buffer::{grow_admitted_backing, grow_projection_checked};
use crate::schema::FamilyDescriptor;
use crate::{DerivedError, JournalError};

/// Retains the decoded directory under the census caller's live memory account.
pub(crate) struct ScopedFamilyDirectory<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    rows: Vec<FamilyDescriptor>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> ScopedFamilyDirectory<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(crate) fn read(
        reader: &(impl StoreRead + ?Sized),
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = memory.reserve(size_of::<Self>() as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut reservation = frame.map_err(Into::<DerivedError>::into)?;
        let decoding_bytes = size_of::<FamilyDescriptor>() as u64;
        if grow_projection_checked(&mut reservation, decoding_bytes)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut rows = Vec::new();
        let visited = FamilyDirectory::visit_descriptors(reader, checkpoint, |descriptor| {
            if grow_admitted_backing(&mut rows, &mut reservation)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            rows.push(descriptor);
            Ok(ControlFlow::Continue(()))
        })?;
        if visited.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let released = reservation.shrink(decoding_bytes);
        debug_assert!(released);
        Ok(ControlFlow::Continue(Self {
            rows,
            _reservation: reservation,
        }))
    }

    /// The same descriptors, borrowed while their original admissions stay live.
    pub(crate) fn view(&self) -> FamilyDirectory<&[FamilyDescriptor]> {
        FamilyDirectory::from_rows(self.rows.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use precision_store::{Store, StoreWriter};
    use precision_store_redb::RedbStore;

    use super::*;
    use crate::constants::STATE_TABLE;
    use crate::schema::FamilyGeneration;

    #[test]
    fn descriptor_growth_admits_both_capacities_and_releases_to_the_original_sibling() {
        const SIBLING_BYTES: u64 = 17;
        let scratch = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&scratch.path().join("directory.redb")).unwrap();
        let mut writer = store.write().unwrap();
        let generations =
            [1, 2, 3].map(|number| FamilyGeneration::new(NonZeroU64::new(number).unwrap()));
        for generation in generations {
            writer
                .put(
                    STATE_TABLE,
                    &FamilyDescriptor::key(generation),
                    &FamilyDescriptor::active(generation).encode(),
                )
                .unwrap();
        }
        let frame = size_of::<ScopedFamilyDirectory<'_, '_, ResourceBounds>>() as u64;
        let descriptor = size_of::<FamilyDescriptor>() as u64;
        let retained = SIBLING_BYTES + frame + 4 * descriptor;
        let exact = retained + 3 * descriptor;
        for limit in [exact - 1, exact] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(SIBLING_BYTES).unwrap();
            let result = ScopedFamilyDirectory::read(&writer, &memory, &mut || {
                Ok(ControlFlow::Continue(()))
            });
            if limit < exact {
                assert!(
                    matches!(result, Err(JournalError::Derived(DerivedError::Bound(
                    ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
                ))) if actual == limit && attempted == exact)
                );
            } else {
                let directory = result
                    .unwrap()
                    .continue_value()
                    .expect("directory read completes");
                assert_eq!(
                    directory.view().generations().collect::<Vec<_>>(),
                    generations
                );
                assert_eq!(memory.retained_bytes(), retained);
                drop(directory);
            }
            assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }

        writer
            .put(
                STATE_TABLE,
                &FamilyDescriptor::key(generations[2]),
                b"malformed",
            )
            .unwrap();
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(exact - 1)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let _sibling = memory.reserve(SIBLING_BYTES).unwrap();
        let result =
            ScopedFamilyDirectory::read(&writer, &memory, &mut || Ok(ControlFlow::Continue(())));
        assert!(matches!(
            result,
            Err(JournalError::FamilyDescriptorRefused { .. })
        ));
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
    }
}
