use std::ops::ControlFlow;

use super::keys::NAMESPACE_KEY_LEN;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::StoreRead;

use super::catalog_root::{ReservedCatalogRoot, is_stored_root_syntax_failure};
use super::editions::{NamespaceRead, ScopedOutcome};
use super::generation::{
    ActiveFamilies, ScopedFences, baseline_loss_bytes_until, route_bytes_of,
    visit_routed_namespaces_until,
};
use super::{AccountedRows, check_row_count};
use crate::derived::accounting::add;
use crate::derived::checked_checkpoint;
use crate::derived::isolation_buffer::{capacity_bytes, grow_projection_checked};
use crate::{DerivedError, JournalError, OpeningCheckpoint};

struct CatalogTotals {
    namespaces: u64,
    bytes: u64,
}

/// Complete immutable-role opening census and exact raw family/root reconciliation.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn verify_catalogue<'memory, 'resources, A, T>(
    reader: &impl StoreRead,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    root_syntax_failure: &mut bool,
    keep_root: impl FnOnce(ReservedCatalogRoot<'memory, 'resources, A>) -> T,
    receive: impl FnMut(
        &[u8; NAMESPACE_KEY_LEN],
        &[ScopedOutcome],
        Option<(MemoryReservation<'memory, 'resources, A>, u64)>,
    ) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), T>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    verify_catalogue_with_opening(
        reader,
        memory,
        &OpeningCheckpoint::journal(checkpoint),
        root_syntax_failure,
        keep_root,
        receive,
    )
}

pub(super) fn verify_catalogue_with_opening<'memory, 'resources, A, T>(
    reader: &impl StoreRead,
    memory: &'memory ScopedMemory<'resources, A>,
    opening: &OpeningCheckpoint<'_>,
    root_syntax_failure: &mut bool,
    keep_root: impl FnOnce(ReservedCatalogRoot<'memory, 'resources, A>) -> T,
    receive: impl FnMut(
        &[u8; NAMESPACE_KEY_LEN],
        &[ScopedOutcome],
        Option<(MemoryReservation<'memory, 'resources, A>, u64)>,
    ) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), T>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let checkpoint = &|| opening.check();
    let root = ReservedCatalogRoot::read_stored_checked(reader, memory, checkpoint)
        .inspect_err(|source| *root_syntax_failure = is_stored_root_syntax_failure(source));
    let ControlFlow::Continue(root) = root? else {
        return Ok(ControlFlow::Break(()));
    };
    let totals = memory.reserve(size_of::<CatalogTotals>() as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _totals = totals.map_err(Into::<DerivedError>::into)?;
    let totals = CatalogTotals {
        namespaces: root.root().namespace_count,
        bytes: root.root().cumulative_bytes,
    };
    // Opening only needs the two stored totals. A caller that returns the
    // full root can keep it on the original reservation until verification ends.
    let result = keep_root(root);
    let verified =
        ActiveFamilies::with_read_in(reader, memory, checkpoint, |families, residency| {
            verify_active_families(
                reader, &totals, families, memory, residency, opening, receive,
            )
        })?;
    Ok(verified.map_continue(|()| result))
}

fn verify_active_families<'memory, 'resources, A>(
    reader: &impl StoreRead,
    totals: &CatalogTotals,
    families: &ActiveFamilies,
    memory: &'memory ScopedMemory<'resources, A>,
    residency: Option<&mut MemoryReservation<'memory, 'resources, A>>,
    opening: &OpeningCheckpoint<'_>,
    mut receive: impl FnMut(
        &[u8; NAMESPACE_KEY_LEN],
        &[ScopedOutcome],
        Option<(MemoryReservation<'memory, 'resources, A>, u64)>,
    ) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let checkpoint = &|| opening.check();
    let verified = ScopedFences::with_read_in(reader, memory, checkpoint, |fences| {
        if super::editions::verify_attestation_rows_with_grant(
            reader,
            families,
            fences,
            memory,
            checkpoint,
            |namespace, scope, grant| receive(namespace, std::slice::from_ref(&scope), Some(grant)),
        )?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        with_family_counts(
            families.into_iter().len(),
            memory,
            residency,
            |accounted, residency| {
                let mut route_bytes = 0;
                let routed = visit_routed_namespaces_until(
                    reader,
                    families,
                    fences,
                    memory,
                    checkpoint,
                    |namespace, tables| {
                        let generation = tables.generation();
                        let accounted = families
                            .index_of(generation)
                            .and_then(|index| accounted.get_mut(index))
                            .ok_or(DerivedError::RouteToInactiveFamily {
                                namespace,
                                generation: generation.get(),
                            })?;
                        let ControlFlow::Continue(mut assessment) = NamespaceRead::builder()
                            .namespace(&namespace)
                            .tables(tables)
                            .memory(memory)
                            .build()
                            .census_with_checkpoint(reader, opening, accounted, residency)?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        route_bytes = add(route_bytes, route_bytes_of(namespace))?;
                        assessment.drain_scopes(&mut |namespace, entries| {
                            receive(namespace.identity_ref().digest(), entries, None)
                        })
                    },
                )?;
                let ControlFlow::Continue(ControlFlow::Continue(actual)) = routed else {
                    return Ok(ControlFlow::Break(()));
                };
                if actual != totals.namespaces {
                    return Err(DerivedError::NamespaceCountMismatch {
                        expected: totals.namespaces,
                        actual,
                    }
                    .into());
                }
                let mut raw_bytes = 0;
                for (tables, rows) in families.into_iter().zip(accounted) {
                    let kept = fences.rows_of(tables.generation())?;
                    raw_bytes = add(raw_bytes, add(rows.metadata_bytes, kept.header_bytes)?)?;
                    for (table, expected) in [
                        (tables.items()?, add(rows.items, kept.items)?),
                        (tables.owners()?, add(rows.claims, kept.owners)?),
                        (tables.elements()?, add(rows.claims, kept.elements)?),
                    ] {
                        let ControlFlow::Continue(bytes) =
                            check_row_count(reader, table, expected, checkpoint)?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        raw_bytes = add(raw_bytes, bytes)?;
                    }
                }
                Ok(ControlFlow::Continue((
                    raw_bytes,
                    route_bytes,
                    fences.record_bytes(),
                )))
            },
        )
    })?;
    let ControlFlow::Continue((raw_bytes, route_bytes, fence_bytes)) = verified else {
        return Ok(ControlFlow::Break(()));
    };
    verify_active_bytes(
        reader,
        totals,
        families,
        (raw_bytes, route_bytes, fence_bytes),
        checkpoint,
    )
}

fn verify_active_bytes(
    reader: &impl StoreRead,
    totals: &CatalogTotals,
    families: &ActiveFamilies,
    (raw_bytes, route_bytes, fence_bytes): (u64, u64, u64),
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    let accounted_bytes = add(raw_bytes, route_bytes)?;
    let ControlFlow::Continue(loss_bytes) =
        baseline_loss_bytes_until(reader, &mut || checked_checkpoint(&mut || checkpoint()))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let actual_bytes = add(
        add(add(accounted_bytes, loss_bytes)?, families.sealed_bytes())?,
        fence_bytes,
    )?;
    if actual_bytes != totals.bytes {
        return Err(DerivedError::CumulativeBytesMismatch {
            expected: totals.bytes,
            actual: actual_bytes,
        }
        .into());
    }
    Ok(ControlFlow::Continue(()))
}

fn with_family_counts<'memory, 'resources, A, T>(
    count: usize,
    memory: &'memory ScopedMemory<'resources, A>,
    residency: Option<&mut MemoryReservation<'memory, 'resources, A>>,
    consume: impl FnOnce(
        &mut [AccountedRows],
        &mut MemoryReservation<'memory, 'resources, A>,
    ) -> Result<ControlFlow<(), T>, JournalError>,
) -> Result<ControlFlow<(), T>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut census;
    let residency = if let Some(residency) = residency {
        residency
    } else {
        // The static roster has no owned table names. Its counting guard
        // starts only once the original attestation walk has completed.
        let admitted = memory.reserve(size_of::<MemoryReservation<'_, '_, A>>() as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        census = admitted.map_err(Into::<DerivedError>::into)?;
        &mut census
    };
    let backing = capacity_bytes::<AccountedRows>(count)?;
    let bytes = if count == 1 {
        backing
    } else {
        memory
            .checked_bytes(backing, size_of::<Vec<AccountedRows>>() as u64)
            .map_err(Into::<DerivedError>::into)?
    };
    if grow_projection_checked(residency, bytes)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let outcome = if count == 1 {
        consume(&mut [AccountedRows::default()], residency)
    } else {
        let mut rows = Vec::new();
        match rows.try_reserve_exact(count) {
            Ok(()) => {
                rows.resize(count, AccountedRows::default());
                consume(&mut rows, residency)
            }
            Err(source) => Err(JournalError::IsolationDiagnosticAllocation(source)),
        }
    };
    let released = residency.shrink(bytes);
    debug_assert!(released);
    outcome
}

#[cfg(test)]
mod tests;
