use std::ops::ControlFlow;

use crate::derived::{FamilyTables, ScopedFamilyTable, checked_checkpoint};
use crate::schema::{FamilyDescriptor, FamilyGeneration, FamilyRole, FamilyState};
use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{StoreRead, TableName};

use super::control::NamespaceControl;
use crate::derived::accounting::add;
use crate::derived::storage::keys::NAMESPACE_KEY_LEN;
use crate::derived::storage::{FamilyDirectory, ScopedFences, traversal};
use crate::{DerivedError, JournalError};

type ControlOwner<'scope> = dyn Fn(FamilyGeneration, &[u8; NAMESPACE_KEY_LEN]) -> bool + 'scope;

/// Physical production occurrences, excluding only independently verified logical controls.
pub(crate) struct ReservedProductionCount<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    count: u64,
    sealed_count: u64,
    control_bytes: u64,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> ReservedProductionCount<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Counts every family, including sealed, malformed and unavailable productions.
    ///
    /// Resource failure while proving a logical-control exemption retains its original cause.
    pub(crate) fn read(
        reader: &impl StoreRead,
        directory: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        Self::read_with_fences(reader, directory, &[], memory, checkpoint)
    }

    /// Uses the already proved namespace faults before their fences are staged.
    pub(crate) fn read_with_fences(
        reader: &impl StoreRead,
        directory: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
        isolating: &[(NamespaceId, FamilyGeneration)],
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        let ControlFlow::Continue(durable) =
            ScopedFences::read_existing(reader, memory, &mut || checked_checkpoint(checkpoint))?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let fences = durable.as_ref().map(ScopedFences::view);
        let owns = |generation, key: &[u8; NAMESPACE_KEY_LEN]| {
            fences
                .as_ref()
                .is_some_and(|index| index.contains_namespace_digest(generation, key))
                || isolating.iter().any(|(namespace, family)| {
                    generation == *family && namespace.identity_ref().digest() == key
                })
        };
        let controls =
            (fences.is_some() || !isolating.is_empty()).then_some(&owns as &ControlOwner<'_>);
        Self::read_generations(
            reader,
            directory.generations_with_state(),
            controls,
            memory,
            checkpoint,
        )
    }

    /// Physical productions and logical controls in one exact namespace prefix.
    pub(crate) fn read_namespace(
        reader: &impl StoreRead,
        tables: &FamilyTables,
        namespace: NamespaceId,
        memory: &'memory ScopedMemory<'resources, A>,
        mut checkpoint: impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        let prefix = namespace.identity_ref().digest();
        Self::with_count(memory, move |count, row_reply| {
            count.scan_table(
                reader,
                (
                    tables.namespaces()?,
                    tables.generation(),
                    FamilyState::Active,
                ),
                prefix,
                None,
                row_reply,
                &mut || checked_checkpoint(&mut checkpoint),
            )
        })
    }

    fn read_generations(
        reader: &impl StoreRead,
        generations: impl Iterator<Item = (FamilyGeneration, FamilyState)>,
        controls: Option<&ControlOwner<'_>>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        Self::with_count(memory, |count, row_reply| {
            for (generation, state) in generations {
                let ControlFlow::Continue(()) = ScopedFamilyTable::with_name(
                    generation,
                    FamilyRole::Namespaces,
                    memory,
                    &mut || checked_checkpoint(checkpoint),
                    |table, checkpoint| {
                        count.scan_table(
                            reader,
                            (table, generation, state),
                            &[],
                            controls,
                            row_reply,
                            checkpoint,
                        )
                    },
                )?
                else {
                    return Ok(ControlFlow::Break(()));
                };
            }
            Ok(ControlFlow::Continue(()))
        })
    }

    fn with_count(
        memory: &'memory ScopedMemory<'resources, A>,
        read: impl FnOnce(
            &mut Self,
            &mut MemoryReservation<'memory, 'resources, A>,
        ) -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = memory.reserve(size_of::<Self>() as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = reservation.map_err(Into::<DerivedError>::into)?;
        let reply = traversal::borrowed_prefix_reply_bytes::<()>();
        let frame = memory.reserve(
            (reply
                + size_of_val(&read)
                + size_of::<&mut MemoryReservation<'memory, 'resources, A>>()) as u64,
        );
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut frame = frame.map_err(Into::<DerivedError>::into)?;
        let mut counted = Self {
            count: 0,
            sealed_count: 0,
            control_bytes: 0,
            _reservation: reservation,
        };
        let visited = read(&mut counted, &mut frame)?;
        Ok(visited.map_continue(|()| counted))
    }

    fn scan_table<const N: usize>(
        &mut self,
        reader: &impl StoreRead,
        (table, generation, state): (TableName<'_>, FamilyGeneration, FamilyState),
        prefix: &[u8; N],
        controls: Option<&ControlOwner<'_>>,
        row_reply: &mut MemoryReservation<'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<()>, JournalError> {
        traversal::visit_borrowed_prefix(reader, table, prefix, |key, value| {
            if checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if let Ok(namespace) = <&[u8; NAMESPACE_KEY_LEN]>::try_from(key) {
                // An isolated logical slot stays opaque while its raw bytes
                // still count. An unrelated malformed key earns no exemption.
                let verified = if controls.is_some_and(|known| known(generation, namespace)) {
                    true
                } else {
                    match NamespaceControl::validate_source_in(value, row_reply) {
                        Ok(ControlFlow::Continue(())) => true,
                        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                        Err(cause) if cause.prevents_damage_attribution() => {
                            return Err(cause.into());
                        }
                        Err(_) => false,
                    }
                };
                if verified {
                    if crate::derived::projection_entry()?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    self.control_bytes = add(
                        self.control_bytes,
                        crate::derived::accounting::row_bytes(key, value),
                    )?;
                    return Ok(ControlFlow::Continue(()));
                }
            }
            self.count = add(self.count, 1)?;
            if state == FamilyState::Sealed {
                self.sealed_count = add(self.sealed_count, 1)?;
            }
            Ok(ControlFlow::Continue(()))
        })
    }
}

impl<A: ResourceAdmission + ?Sized> ReservedProductionCount<'_, '_, A> {
    /// Every actual production/header occurrence, regardless of validity or logical role.
    pub(crate) const fn count(&self) -> u64 {
        self.count
    }

    /// Production occurrences in sealed families measured by the same scan.
    pub(crate) const fn sealed_count(&self) -> u64 {
        self.sealed_count
    }

    /// Original key/value bytes independently established as logical control records.
    pub(crate) const fn control_bytes(&self) -> u64 {
        self.control_bytes
    }
}

#[cfg(test)]
mod tests;
