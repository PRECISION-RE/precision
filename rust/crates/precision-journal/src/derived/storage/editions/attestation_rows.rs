use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::StoreRead;

use super::ScopedOutcome;
use super::location::{EDITION_KEY_BYTES, EditionKeyError, EditionLocation};
use super::ownership::{
    read_owned_production, verify_attestation_owner, verify_passive_attestation_owner,
};
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::derived::storage::generation::{ActiveFamilies, FenceRecord, Fences};
use crate::derived::storage::keys::NAMESPACE_KEY_LEN;
use crate::derived::storage::prepared_range::{visit_fixed_keys, visit_snapshot_fixed_keys};
use crate::derived::storage::stored_row::row_failure;
use crate::derived::storage::{NamespaceUnverified, UnverifiedOperation, cursor};
use crate::{DerivedError, JournalError};

/// Reverse ownership of all active producing rows, leaving fenced originals opaque.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn verify_attestation_rows<A>(
    reader: &impl StoreRead,
    families: &ActiveFamilies,
    fences: &Fences<impl AsRef<[FenceRecord]>>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut receive: impl FnMut(NamespaceUnverified) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
{
    verify_attestation_rows_with_grant(
        reader,
        families,
        fences,
        memory,
        checkpoint,
        |namespace, scope, (mut grant, bytes)| {
            let expanded = (size_of::<NamespaceUnverified>() as u64).saturating_sub(bytes);
            if expanded != 0 && grow_projection_checked(&mut grant, expanded)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            receive(scope.with_namespace(cursor::namespace_from_digest(namespace)))
        },
    )
}

/// Transfers an outcome's existing payload reservation to a retaining consumer.
pub(in crate::derived::storage) fn verify_attestation_rows_with_grant<'memory, 'resources, A>(
    reader: &impl StoreRead,
    families: &ActiveFamilies,
    fences: &Fences<impl AsRef<[FenceRecord]>>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut receive: impl FnMut(
        &[u8; NAMESPACE_KEY_LEN],
        ScopedOutcome,
        (MemoryReservation<'memory, 'resources, A>, u64),
    ) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
{
    for tables in families {
        let in_fence = |prefix: &[u8; NAMESPACE_KEY_LEN]| {
            fences.contains_namespace_digest(tables.generation(), prefix)
        };
        let invalid = |actual| {
            JournalError::from(row_failure(EditionKeyError::Length {
                actual,
                expected: EDITION_KEY_BYTES,
            }))
        };
        let mut verify = |key: &[u8; EDITION_KEY_BYTES], snapshot: bool| {
            // The original key supplies both digests during the ownership
            // proof. Own the namespace only while checking the route.
            let original = snapshot || memory.admission().live_memory_admission_is_passive();
            let scoped = size_of::<ScopedOutcome>();
            let routed = if original {
                scoped.max(size_of::<NamespaceId>())
            } else {
                size_of::<NamespaceUnverified>().max(size_of::<EditionLocation>())
            };
            let admitted = memory.reserve(routed as u64);
            if crate::derived::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let mut admitted = admitted.map_err(Into::<DerivedError>::into)?;
            let namespace = key.first_chunk().ok_or_else(|| invalid(key.len()))?;
            let verified = if original {
                super::super::generation::require_routed_to(
                    reader,
                    cursor::namespace_from_digest(namespace),
                    tables,
                )?;
                // An accepted extent owns its own original handoff. This guard
                // only held the owned routing argument, which is now gone.
                admitted.release_all();
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                if snapshot {
                    verify_attestation_owner(reader, tables, namespace, key, memory)
                } else {
                    verify_passive_attestation_owner(reader, tables, namespace, key, memory)
                }
            } else {
                let source = EditionLocation::from_key(key).map_err(row_failure)?;
                super::super::generation::require_routed_to(reader, source.namespace, tables)?;
                read_owned_production(reader, tables, source, memory)
                    .map(|outcome| outcome.map_continue(|_| None))
            };
            let scope = match verified {
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Ok(ControlFlow::Continue(None)) => return Ok(ControlFlow::Continue(())),
                Ok(ControlFlow::Continue(Some((scope, held)))) => {
                    return receive(namespace, scope, (held, scoped as u64));
                }
                Err(cause) => super::namespace_read::request::scoped_fields(
                    namespace,
                    UnverifiedOperation::AttestationRow,
                    cause,
                )?,
            };
            if original && grow_projection_checked(&mut admitted, scoped as u64)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let payload = if original { scoped } else { routed };
            receive(namespace, scope, (admitted, payload as u64))
        };
        let table = tables.attestations()?;
        let snapshot = reader.snapshot_ranges();
        let outcome = if let Some(ranges) = snapshot
            && !fences.has_family_fences(tables.generation())
        {
            visit_snapshot_fixed_keys::<EDITION_KEY_BYTES, _>(
                ranges,
                table,
                memory,
                checkpoint,
                invalid,
                |key| verify(key, true),
            )?
        } else {
            visit_fixed_keys::<EDITION_KEY_BYTES, NAMESPACE_KEY_LEN, _>(
                reader,
                table,
                memory,
                checkpoint,
                in_fence,
                invalid,
                |key| verify(key, snapshot.is_some()),
            )?
        };
        if outcome.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(()))
}

#[cfg(test)]
mod tests;
