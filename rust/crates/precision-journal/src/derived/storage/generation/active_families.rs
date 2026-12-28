//! The active families of a store: the families the catalogue is read and written through.

use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::StoreRead;

use super::families::FamilyDirectory;
use super::{ScopedFamilyDirectory, selected_generation};
use crate::derived::{FamilyTables, accounting::add};
use crate::schema::{FamilyDescriptor, FamilyGeneration, FamilyRole, FamilyState};
use crate::{DerivedError, JournalError};

static FIRST_TABLES: FamilyTables = FamilyTables::first();

#[derive(Debug)]
enum FamilyTableHandles {
    First,
    Owned(Vec<FamilyTables>),
}

/// The tables of every active family, in generation order. The selected generation is one of them.
///
/// Sealed families are not listed: no reader resolves a namespace through one.
#[derive(Debug)]
pub(crate) struct ActiveFamilies {
    families: FamilyTableHandles,
    sealed_bytes: u64,
}

static FIRST_ACTIVE_FAMILIES: ActiveFamilies = ActiveFamilies {
    families: FamilyTableHandles::First,
    sealed_bytes: 0,
};

/// Reservation of a decoded directory and its families, both absent for the static first family.
type DecodedDirectory<'memory, 'resources, A> = (
    Option<MemoryReservation<'memory, 'resources, A>>,
    Option<ActiveFamilies>,
);

impl ActiveFamilies {
    /// Reads the active families of the store.
    ///
    /// # Errors
    ///
    /// The refusals of [`FamilyDirectory::read`] and of the selector, and
    /// [`JournalError::SelectedFamilyNotActive`] when the selected generation has no active descriptor.
    pub(crate) fn read(reader: &(impl StoreRead + ?Sized)) -> Result<Self, JournalError> {
        let directory = FamilyDirectory::read(reader)?;
        let selected = selected_generation(reader)?;
        if directory.state_of(selected) != Some(FamilyState::Active) {
            return Err(JournalError::SelectedFamilyNotActive {
                generation: selected.get(),
            });
        }
        let families = if directory.active_generations().eq([FamilyGeneration::FIRST]) {
            FamilyTableHandles::First
        } else {
            FamilyTableHandles::Owned(directory.active())
        };
        Ok(Self {
            families,
            sealed_bytes: directory.sealed_bytes()?,
        })
    }

    /// Reuses the admitted descriptor view and retains the names through routed consumption.
    pub(crate) fn with_directory_in<T>(
        reader: &impl StoreRead,
        directory: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        consume: impl FnOnce(&Self) -> Result<ControlFlow<(), T>, JournalError>,
    ) -> Result<ControlFlow<(), T>, JournalError> {
        let ControlFlow::Continue((_retained, families)) =
            Self::read_directory_in(reader, directory, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        consume(families.as_ref().unwrap_or(&FIRST_ACTIVE_FAMILIES))
    }

    /// Holds the resolved table names and their original grant through consumption.
    /// The decoded directory is released before the consumer runs.
    /// The static first roster needs no grant.
    pub(crate) fn with_read_in<'memory, 'resources, A, T>(
        reader: &impl StoreRead,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        consume: impl FnOnce(
            &Self,
            Option<&mut MemoryReservation<'memory, 'resources, A>>,
        ) -> Result<ControlFlow<(), T>, JournalError>,
    ) -> Result<ControlFlow<(), T>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let mut checked = || crate::derived::checked_checkpoint(&mut || checkpoint());
        let ControlFlow::Continue(directory) =
            ScopedFamilyDirectory::read(reader, memory, &mut checked)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue((mut retained, families)) =
            Self::read_directory_in(reader, &directory.view(), memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        drop(directory);
        consume(
            families.as_ref().unwrap_or(&FIRST_ACTIVE_FAMILIES),
            retained.as_mut(),
        )
    }

    fn read_directory_in<'memory, 'resources, A>(
        reader: &impl StoreRead,
        directory: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), DecodedDirectory<'memory, 'resources, A>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let mut checked = || crate::derived::checked_checkpoint(&mut || checkpoint());
        if checked()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let selected = selected_generation(reader)?;
        if directory.state_of(selected) != Some(FamilyState::Active) {
            return Err(JournalError::SelectedFamilyNotActive {
                generation: selected.get(),
            });
        }
        let sealed_bytes = directory.sealed_bytes()?;
        let mut count = 0;
        let mut bytes = size_of::<Self>() as u64;
        let mut only_first = false;
        for generation in directory.active_generations() {
            if checked()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let names = FamilyTables::backing_bytes(generation);
            bytes = add(bytes, (size_of::<FamilyTables>() + names) as u64)?;
            count += 1;
            only_first = count == 1 && generation == FamilyGeneration::FIRST;
        }
        let static_first = only_first && sealed_bytes == 0;
        let retained = (!static_first).then(|| {
            let retained_bytes = if only_first {
                size_of::<Self>() as u64
            } else {
                bytes
            };
            memory.reserve(retained_bytes)
        });
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let retained = retained.transpose().map_err(Into::<DerivedError>::into)?;
        if only_first {
            // Keep the existing per-role checkpoints even though no name is built.
            for _ in FamilyRole::ALL {
                if checked()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
            let families = (!static_first).then_some(Self {
                families: FamilyTableHandles::First,
                sealed_bytes,
            });
            return Ok(ControlFlow::Continue((retained, families)));
        }
        let mut families = Vec::new();
        families
            .try_reserve_exact(count)
            .map_err(|source| DerivedError::CatalogPlanAllocation { source })?;
        for generation in directory.active_generations() {
            let formatting = memory.reserve(size_of::<FamilyTables>() as u64);
            if crate::derived::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let _formatting = formatting.map_err(Into::<DerivedError>::into)?;
            let ControlFlow::Continue(tables) =
                FamilyTables::try_of_until(generation, &mut checked)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            families.push(tables);
        }
        Ok(ControlFlow::Continue((
            retained,
            Some(Self {
                families: FamilyTableHandles::Owned(families),
                sealed_bytes,
            }),
        )))
    }

    fn table_handles(&self) -> &[FamilyTables] {
        match &self.families {
            FamilyTableHandles::First => std::slice::from_ref(&FIRST_TABLES),
            FamilyTableHandles::Owned(families) => families,
        }
    }

    /// The bytes the sealed families held when they were sealed, which the catalogue total keeps counting.
    pub(crate) const fn sealed_bytes(&self) -> u64 {
        self.sealed_bytes
    }

    /// The tables of `generation`, `None` when that generation has no active family.
    pub(crate) fn tables_of(&self, generation: FamilyGeneration) -> Option<&FamilyTables> {
        self.index_of(generation)
            .and_then(|index| self.table_handles().get(index))
    }

    /// Position of an active family in the descriptor generation order.
    pub(crate) fn index_of(&self, generation: FamilyGeneration) -> Option<usize> {
        self.table_handles()
            .binary_search_by_key(&generation, FamilyTables::generation)
            .ok()
    }
}

impl<'families> IntoIterator for &'families ActiveFamilies {
    type Item = &'families FamilyTables;
    type IntoIter = std::slice::Iter<'families, FamilyTables>;

    fn into_iter(self) -> Self::IntoIter {
        self.table_handles().iter()
    }
}
