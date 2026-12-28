use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::TableName;

use super::FamilyTables;
use crate::schema::{FamilyGeneration, FamilyRole, LayoutName};
use crate::{DerivedError, JournalError};

/// One canonical table spelling admitted for the operation that uses it.
pub(crate) struct ScopedFamilyTable<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    name: String,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> ScopedFamilyTable<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Opens one table and lends the original checkpoint to its visitor.
    pub(crate) fn with_name<T, Checkpoint>(
        generation: FamilyGeneration,
        role: FamilyRole,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut Checkpoint,
        visit: impl for<'name> FnOnce(
            TableName<'name>,
            &mut Checkpoint,
        ) -> Result<ControlFlow<(), T>, JournalError>,
    ) -> Result<ControlFlow<(), T>, JournalError>
    where
        Checkpoint: FnMut() -> Result<ControlFlow<()>, JournalError>,
    {
        if generation == FamilyGeneration::FIRST {
            if checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            return visit(TableName::new(role.first_generation_name())?, checkpoint);
        }
        let ControlFlow::Continue(table) = Self::read_until(generation, role, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        visit(TableName::new(&table.name)?, checkpoint)
    }

    fn read_until(
        generation: FamilyGeneration,
        role: FamilyRole,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let name = LayoutName::Family(role, generation);
        let admitted = memory.reserve((size_of::<Self>() + name.len()) as u64);
        if super::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = admitted.map_err(Into::<DerivedError>::into)?;
        if checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let name = name.copy()?;
        Ok(ControlFlow::Continue(Self {
            name,
            _reservation: reservation,
        }))
    }
}

/// Canonical family names and their live backing admission.
pub(crate) struct ScopedFamilyTables<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    tables: FamilyTables,
    _backing: MemoryReservation<'memory, 'resources, A>,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> ScopedFamilyTables<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Opens names for a census that can be stopped during their admission or formatting.
    pub(crate) fn read_until(
        generation: FamilyGeneration,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = memory.reserve(size_of::<Self>() as u64);
        if super::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = frame.map_err(Into::<DerivedError>::into)?;
        let backing = memory.reserve(FamilyTables::backing_bytes(generation) as u64);
        if super::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let backing = backing.map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue(tables) = FamilyTables::try_of_until(generation, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(Self {
            tables,
            _backing: backing,
            frame,
        }))
    }

    /// Tables while their original name backings remain admitted.
    pub(crate) const fn tables(&self) -> &FamilyTables {
        &self.tables
    }

    /// Transfers inline residency into the already admitted containing vector.
    pub(crate) fn retire_inline_frame(&mut self) {
        self.frame.release_all();
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;
    use std::ops::ControlFlow;

    use precision_resource_bounds::{
        ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory,
    };

    use super::ScopedFamilyTables;
    use crate::schema::{FamilyGeneration, FamilyRole};
    use crate::{DerivedError, JournalError};

    #[test]
    fn names_retain_their_original_backings_and_sibling() {
        for generation in [
            FamilyGeneration::FIRST,
            FamilyGeneration::new(NonZeroU64::MAX),
        ] {
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(1).unwrap();
            let mut checks = 0;
            let tables = ScopedFamilyTables::read_until(generation, &memory, &mut || {
                checks += 1;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap()
            .continue_value()
            .expect("family names are admitted");
            let names: usize = if generation == FamilyGeneration::FIRST {
                0
            } else {
                FamilyRole::ALL
                    .iter()
                    .map(|role| format!("{}-g{}", role.name(), generation.get()).len())
                    .sum()
            };
            assert_eq!(
                memory.retained_bytes(),
                1 + size_of::<ScopedFamilyTables<'_, '_, ResourceBounds>>() as u64 + names as u64
            );
            for role in FamilyRole::ALL {
                assert_eq!(
                    tables.tables().table(role).unwrap().as_str(),
                    format!("{}-g{}", role.name(), generation.get())
                );
            }
            drop(tables);
            assert_eq!(memory.retained_bytes(), 1);
            for stop in 1..=checks {
                let mut reached = 0;
                let refused = ScopedFamilyTables::read_until(generation, &memory, &mut || {
                    reached += 1;
                    if reached == stop {
                        Err(JournalError::ResourceAdmission(
                            ResourceBoundError::LimitReached {
                                bound: ResourceBound::PassMemory,
                                limit: 0,
                                attempted: 1,
                            },
                        ))
                    } else {
                        Ok(ControlFlow::Continue(()))
                    }
                });
                assert!(matches!(
                    refused,
                    Err(JournalError::ResourceAdmission(
                        ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassMemory,
                            limit: 0,
                            attempted: 1
                        }
                    ))
                ));
                assert_eq!(memory.retained_bytes(), 1);
            }
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn exact_name_backing_refuses_below_and_progresses_at_the_bound() {
        let generation = FamilyGeneration::new(NonZeroU64::MAX);
        let name_bytes: u64 = FamilyRole::ALL
            .iter()
            .map(|role| format!("{}-g{}", role.name(), generation.get()).len() as u64)
            .sum();
        let exact = 1 + size_of::<ScopedFamilyTables<'_, '_, ResourceBounds>>() as u64 + name_bytes;
        for limit in [exact - 1, exact] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(1).unwrap();
            let tables = ScopedFamilyTables::read_until(generation, &memory, &mut || {
                Ok(ControlFlow::Continue(()))
            });
            if limit < exact {
                assert!(
                    matches!(tables, Err(JournalError::Derived(DerivedError::Bound(
                    ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
                ))) if actual == limit && attempted == exact)
                );
            } else {
                assert!(matches!(&tables, Ok(ControlFlow::Continue(_))));
                drop(tables);
            }
            assert_eq!(memory.retained_bytes(), 1);
            drop(sibling);
        }
    }
}
