use std::ops::{Bound, ControlFlow};

use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{StoreRead, StoreWriter, TableName};

use super::prepared_row_removal::PreparedRowRemoval;
use super::{ReleaseError, RemovedRows};
use crate::JournalError;
use crate::derived::accounting::{RowDiff, row_bytes};
use crate::derived::storage::editions::PhysicalChanges;
use crate::derived::storage::editions::control::NamespaceControl;
use crate::derived::storage::editions::location::EditionLocation;
use crate::derived::storage::editions::ownership::read_owned_production;
use crate::derived::storage::editions::resolve::ResolvedProductionFacts;
use crate::derived::storage::generation::{RowRoute, is_fenced, require_routed_to};
use crate::derived::storage::prepared_range::next_prepared;
use crate::derived::{DerivedError, FamilyTables};

/// Verified preceding role authorized for release after the next roles are installed.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(in crate::derived::storage::editions) struct PreparedRelease<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    source: ResolvedProductionFacts<'memory, 'resources, A>,
    tables: &'memory FamilyTables,
    memory: &'memory ScopedMemory<'resources, A>,
    expected: RemovedRows,
    attestations: RemovedRows,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> PreparedRelease<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Authorizes only a fully verified old owner excluded from both next roles and physical protection.
    pub(in crate::derived::storage::editions) fn prepare(
        reader: &impl StoreRead,
        tables: &'memory FamilyTables,
        location: EditionLocation,
        next: Option<&NamespaceControl<impl Sized>>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, ReleaseError> {
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Self::require_releasable(reader, tables, location, next)?;
        let reservation = memory.reserve(size_of::<Self>() as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = reservation
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let ControlFlow::Continue(source) =
            read_owned_production(reader, tables, location, memory)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(verified) = source.verify_items(reader, checkpoint)? else {
            return Ok(ControlFlow::Break(()));
        };
        if let Some(outcome) = verified.unverified {
            return Err(ReleaseError::Unverified {
                edition: location.edition,
                outcome,
            });
        }
        drop(verified);
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let production = point_bytes(
            reader,
            tables.namespaces().map_err(JournalError::from)?,
            location,
        )?
        .ok_or(ReleaseError::MissingProduction { location })?;
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let attestation = point_bytes(
            reader,
            tables.attestations().map_err(JournalError::from)?,
            location,
        )?;
        if source.measures.measures().read_revision_present && attestation.is_none() {
            return Err(ReleaseError::MissingAttestation { location });
        }
        let attestations = attestation.map_or(RemovedRows::default(), |removed| RemovedRows {
            deleted: 1,
            removed,
        });
        let measures = source.measures.measures();
        let counts = measures.counts;
        let mut deleted = 1;
        for count in [
            counts.claims,
            counts.reads,
            counts.references,
            counts.return_reads,
            counts.return_queries,
            counts.refusals,
            counts.claims,
            counts.claims,
        ] {
            deleted =
                crate::derived::accounting::add(deleted, count).map_err(JournalError::from)?;
        }
        let expected = RemovedRows {
            deleted,
            removed: crate::derived::accounting::add(measures.bytes, production)
                .map_err(JournalError::from)?,
        }
        .combined(attestations)
        .map_err(JournalError::from)?;
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        Ok(ControlFlow::Continue(
            Self::builder()
                .source(source)
                .tables(tables)
                .memory(memory)
                .expected(expected)
                .attestations(attestations)
                .reservation(reservation)
                .build(),
        ))
    }

    fn require_releasable(
        reader: &impl StoreRead,
        tables: &FamilyTables,
        location: EditionLocation,
        next: Option<&NamespaceControl<impl Sized>>,
    ) -> Result<(), ReleaseError> {
        if next.is_some_and(|next| next.observed == location.edition) {
            return Err(ReleaseError::StillObserved { location });
        }
        if next.is_some_and(|next| next.confirmed == Some(location.edition)) {
            return Err(ReleaseError::StillConfirmed { location });
        }
        if is_fenced(reader, location.namespace, tables.generation())?
            || require_routed_to(reader, location.namespace, tables)? == RowRoute::Fenced
        {
            return Err(ReleaseError::Protected { location });
        }
        Ok(())
    }

    /// Exact proposed source removal, computed before any transaction mutation.
    pub(in crate::derived::storage::editions) fn physical_changes(&self) -> PhysicalChanges {
        PhysicalChanges::builder()
            .rows(self.expected.into())
            .productions_added(0)
            .productions_removed(1)
            .attestations(self.attestations.into())
            .build()
    }

    /// Deletes this finite authorized source inside the caller's still-owned transaction.
    ///
    /// The caller abandons that writer on every failure; no orphan collection is performed.
    pub(in crate::derived::storage::editions) fn release(
        self,
        writer: &mut impl StoreWriter,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), RowDiff>, ReleaseError> {
        let location = self.source.location;
        let prefix = location.key();
        let mut removed = RemovedRows::default();
        loop {
            let checked = checkpoint();
            if crate::derived::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            checked?;
            let ControlFlow::Continue(next) = next_prepared(
                writer,
                self.tables.items().map_err(JournalError::from)?,
                Bound::Included(&prefix),
                self.memory,
                |key, value| {
                    if !key.starts_with(&prefix) {
                        return Ok(ControlFlow::Continue(None));
                    }
                    let checkpoint = std::cell::RefCell::new(&mut *checkpoint);
                    PreparedRowRemoval::prepare(key, value, location, self.memory, &|| {
                        checkpoint.borrow_mut()()
                    })
                    .map(|outcome| outcome.map_continue(Some))
                },
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let Some(Some(row)) = next else {
                break;
            };
            removed = removed
                .combined(row.delete(writer, self.tables)?)
                .map_err(JournalError::from)?;
        }
        let expected = self.source.measures.measures().bytes;
        if removed.removed != expected {
            return Err(ReleaseError::PayloadBytes {
                location,
                expected,
                actual: removed.removed,
            });
        }
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let production = delete_point(
            writer,
            self.tables.namespaces().map_err(JournalError::from)?,
            location,
        )?;
        if production.deleted == 0 {
            return Err(ReleaseError::MissingProduction { location });
        }
        removed = removed.combined(production).map_err(JournalError::from)?;
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let attestation = delete_point(
            writer,
            self.tables.attestations().map_err(JournalError::from)?,
            location,
        )?;
        if self.source.measures.measures().read_revision_present && attestation.deleted == 0 {
            return Err(ReleaseError::MissingAttestation { location });
        }
        removed = removed.combined(attestation).map_err(JournalError::from)?;
        if removed != self.expected {
            return Err(ReleaseError::RowChanges {
                location,
                expected: self.expected,
                actual: removed,
            });
        }
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        Ok(ControlFlow::Continue(removed.into()))
    }
}

fn delete_point(
    writer: &mut impl StoreWriter,
    table: TableName<'_>,
    location: EditionLocation,
) -> Result<RemovedRows, JournalError> {
    let Some(removed) = point_bytes(writer, table, location)? else {
        return Ok(RemovedRows::default());
    };
    writer.delete(table, &location.key())?;
    Ok(RemovedRows {
        deleted: 1,
        removed,
    })
}

fn point_bytes(
    reader: &impl StoreRead,
    table: TableName<'_>,
    location: EditionLocation,
) -> Result<Option<u64>, JournalError> {
    let key = location.key();
    let mut bytes = None;
    reader.visit(table, &key, &mut |actual, value| {
        bytes = Some(
            location
                .require_key(actual)
                .map(|()| row_bytes(actual, value))
                .map_err(crate::derived::storage::stored_row::row_failure),
        );
        ControlFlow::Continue(())
    })?;
    Ok(bytes.transpose()?)
}
