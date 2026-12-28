use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::StoreRead;

use super::control::{ControlReferences, NamespaceControl};
pub(super) use super::error::ProductionOwnershipError;
use super::location::{EDITION_KEY_BYTES, EditionLocation};
use super::resolve::{
    HeldAttestation, ResolvedProductionFacts, measure_original_production, read_production_facts,
    read_production_with_control, verify_original_attestation, with_rechecked_original_production,
};
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::derived::storage::keys::NAMESPACE_KEY_LEN;
use crate::derived::storage::namespace_measures::{
    NamespaceMeasures, ProductionDigest, ReservedNamespaceMeasures,
};
use crate::derived::storage::stored_row::row_failure;
use crate::derived::{FamilyTables, IsolationBuffer, projection_entry};
use crate::{DerivedError, JournalError, NamespaceSource};

/// Retains the successful ownership checks of one unchanged physical family view.
pub(in crate::derived::storage) struct IndexSourceVerification<
    'view,
    'memory,
    'resources,
    R: StoreRead + ?Sized,
    A: ResourceAdmission + ?Sized,
> {
    pub(super) reader: &'view R,
    pub(super) tables: &'view FamilyTables,
    pub(super) memory: &'memory ScopedMemory<'resources, A>,
    stable: bool,
    known: Option<(
        IsolationBuffer<'memory, 'resources, A, EditionLocation>,
        MemoryReservation<'memory, 'resources, A>,
    )>,
}

impl<'view, 'memory, 'resources, R, A> IndexSourceVerification<'view, 'memory, 'resources, R, A>
where
    R: StoreRead + ?Sized,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(in crate::derived::storage) fn new(
        reader: &'view R,
        tables: &'view FamilyTables,
        memory: &'memory ScopedMemory<'resources, A>,
    ) -> Self {
        Self {
            reader,
            tables,
            memory,
            stable: reader.has_stable_read_view(),
            known: None,
        }
    }

    /// Checks ownership before the item, and retains a fact only after the whole row is accepted.
    pub(super) fn check(
        &mut self,
        location: EditionLocation,
        check_item: impl FnOnce() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<()>, JournalError> {
        let position = self.stable.then(|| {
            self.known
                .as_ref()
                .map_or(Err(0), |(known, _)| known.entries.binary_search(&location))
        });
        if !matches!(position, Some(Ok(_)))
            && read_owned_production(self.reader, self.tables, location, self.memory)?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let indexed = check_item();
        if projection_entry()?.is_break() || indexed?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if let Some(Err(position)) = position {
            let (known, _) = match &mut self.known {
                Some(known) => known,
                slot @ None => {
                    let reservation = self.memory.reserve(size_of::<Self>() as u64);
                    if projection_entry()?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    let reservation = reservation.map_err(Into::<DerivedError>::into)?;
                    slot.insert((IsolationBuffer::new(self.memory), reservation))
                }
            };
            if known.reserve_next_checked()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            known.entries.insert(position, location);
        }
        Ok(ControlFlow::Continue(()))
    }
}

/// Validates physical index ownership and selects only the actual observed inventory.
pub(in crate::derived::storage) fn index_is_observed<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    location: EditionLocation,
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<(), bool>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    Ok(read_owned_production(reader, tables, location, memory)?
        .map_continue(|source| source.observed()))
}

pub(super) const fn owned_production_request_bytes<A: ResourceAdmission + ?Sized>() -> u64 {
    // The resolved facts carry their own reservation. The request keeps the
    // location, selected role, and any extra optional-result tag.
    (size_of::<(EditionLocation, NamespaceSource)>()
        + size_of::<Option<ResolvedProductionFacts<'_, '_, A>>>()
        - size_of::<ResolvedProductionFacts<'_, '_, A>>()) as u64
}

/// Validates an exact physical production through its observed or confirmed logical owner.
///
/// # Errors
/// Original control, role, source, attestation, admission or backend refusal.
pub(super) fn read_owned_production<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    location: EditionLocation,
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), ResolvedProductionFacts<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let frame = memory.reserve(owned_production_request_bytes::<A>());
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(Into::<DerivedError>::into)?;
    read_owned_production_at(
        reader,
        tables,
        (&location.namespace, location.edition.digest()),
        &frame,
    )
}

/// Resolves the exact edition already named by the cursor and retains its measures.
pub(super) fn read_owned_measures_at_key<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, original_key): (&NamespaceId, &[u8; EDITION_KEY_BYTES]),
    mut frame: MemoryReservation<'memory, 'resources, A>,
) -> Result<ControlFlow<(), ReservedNamespaceMeasures<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if reader.has_stable_read_view() {
        return read_original_owned_measures_at_key(
            reader,
            tables,
            (namespace, original_key),
            frame,
        );
    }
    let (_, edition) = EditionLocation::key_digests(original_key).map_err(row_failure)?;
    let memory = frame.workspace();
    if memory.admission().live_memory_admission_is_passive() {
        let namespace = namespace.identity_ref().digest();
        let ControlFlow::Continue((source, _)) =
            read_original_role(reader, tables, (namespace, edition), memory, false)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        drop(frame);
        return with_rechecked_original_production(
            reader,
            tables,
            (namespace, original_key),
            source,
            memory,
            measure_original_production::<A, NamespaceMeasures>,
        );
    }
    let role = owned_production_request_bytes::<A>() - size_of::<EditionLocation>() as u64;
    if grow_projection_checked(&mut frame, role)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    read_owned_production_at(reader, tables, (namespace, edition), &frame)
        .map(|flow| flow.map_continue(|resolved| resolved.measures))
}

/// Resolves the selected role directly from an immutable view and its original key.
pub(super) fn read_original_owned_measures_at_key<'memory, 'resources, A, M>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, original_key): (&NamespaceId, &[u8; EDITION_KEY_BYTES]),
    frame: MemoryReservation<'memory, 'resources, A>,
) -> Result<ControlFlow<(), ReservedNamespaceMeasures<'memory, 'resources, A, M>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionDigest,
{
    let (_, edition) = EditionLocation::key_digests(original_key).map_err(row_failure)?;
    let prefix = namespace.identity_ref().digest();
    let memory = frame.workspace();
    let passive = memory.admission().live_memory_admission_is_passive();
    let ControlFlow::Continue(role) =
        read_original_role(reader, tables, (prefix, edition), memory, passive)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    // The following phase admits its own input from the borrowed original key.
    // The census input grant does not also stay live through the row inspection.
    if passive {
        drop(frame);
        return measure_original_production(reader, tables, prefix, role, original_key, memory);
    }
    measure_original_production(reader, tables, prefix, role, original_key, memory)
}

fn read_owned_production_at<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, edition): (&NamespaceId, &[u8; NAMESPACE_KEY_LEN]),
    frame: &MemoryReservation<'memory, 'resources, A>,
) -> Result<ControlFlow<(), ResolvedProductionFacts<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let memory = frame.workspace();
    let ControlFlow::Continue(control) =
        NamespaceControl::read_stored(reader, tables, namespace, memory)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let source = require_role(
        control.references(),
        namespace.identity_ref().digest(),
        edition,
    )?;
    let resolved = if reader.has_stable_read_view() {
        read_production_with_control(reader, tables, (namespace, source), memory, control)?
    } else {
        drop(control);
        read_production_facts(reader, tables, *namespace, source, memory)?
    };
    let ControlFlow::Continue(resolved) = resolved else {
        return Ok(ControlFlow::Break(()));
    };
    let location = || EditionLocation::from_edition_digest(namespace, edition);
    let resolved = resolved.ok_or_else(|| {
        row_failure(ProductionOwnershipError::Unowned {
            location: location(),
        })
    })?;
    if resolved.location.namespace != *namespace || resolved.location.edition.digest() != edition {
        return Err(row_failure(ProductionOwnershipError::Substitution {
            expected: location(),
            actual: resolved.location,
        })
        .into());
    }
    Ok(ControlFlow::Continue(resolved))
}

/// Checks a producing attestation's exact owner from an admitted snapshot key.
pub(super) fn verify_attestation_owner<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &[u8; NAMESPACE_KEY_LEN],
    original_key: &[u8; EDITION_KEY_BYTES],
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), Option<HeldAttestation<'memory, 'resources, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let (_, edition) = EditionLocation::key_digests(original_key).map_err(row_failure)?;
    let ControlFlow::Continue(role) =
        read_original_role(reader, tables, (namespace, edition), memory, true)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    verify_original_attestation(reader, tables, namespace, role, original_key, memory)
}

/// Verifies a borrowed attestation key after checking its current production role.
pub(super) fn verify_passive_attestation_owner<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &[u8; NAMESPACE_KEY_LEN],
    original: &[u8; EDITION_KEY_BYTES],
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<ControlFlow<(), Option<HeldAttestation<'memory, 'resources, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let (_, edition) = EditionLocation::key_digests(original).map_err(row_failure)?;
    let ControlFlow::Continue(role) =
        read_original_role(reader, tables, (namespace, edition), memory, false)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if reader.has_stable_read_view() {
        return verify_original_attestation(reader, tables, namespace, role, original, memory);
    }
    with_rechecked_original_production(
        reader,
        tables,
        (namespace, original),
        role.0,
        memory,
        verify_original_attestation,
    )
}

fn read_original_role<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, edition): (&[u8; NAMESPACE_KEY_LEN], &[u8; NAMESPACE_KEY_LEN]),
    memory: &ScopedMemory<'_, A>,
    use_current_probe: bool,
) -> Result<ControlFlow<(), (NamespaceSource, bool)>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let original = if use_current_probe {
        NamespaceControl::current_owns_original(reader, tables, namespace, edition, memory)?
    } else {
        ControlFlow::Continue(None)
    };
    let role = match original {
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        ControlFlow::Continue(Some(true)) => (NamespaceSource::Observed, true),
        ControlFlow::Continue(Some(false)) => {
            return Err(unowned(namespace, edition));
        }
        ControlFlow::Continue(None) => {
            let ControlFlow::Continue(control) =
                NamespaceControl::read_stored_digest(reader, tables, namespace, memory)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            (
                require_role(control.references(), namespace, edition)?,
                control.references().current(),
            )
        }
    };
    Ok(ControlFlow::Continue(role))
}

fn require_role(
    references: &ControlReferences,
    namespace: &[u8; NAMESPACE_KEY_LEN],
    edition: &[u8; NAMESPACE_KEY_LEN],
) -> Result<NamespaceSource, JournalError> {
    references
        .role_of(edition)
        .ok_or_else(|| unowned(namespace, edition))
}

pub(super) fn unowned(
    namespace: &[u8; NAMESPACE_KEY_LEN],
    edition: &[u8; NAMESPACE_KEY_LEN],
) -> JournalError {
    row_failure(ProductionOwnershipError::Unowned {
        location: EditionLocation::from_digests(namespace, edition),
    })
    .into()
}

#[cfg(test)]
mod tests;
