use std::ops::ControlFlow;

use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{StoreRead, StoreWriter};

use super::PhysicalChanges;
use super::control::NamespaceControl;
use super::location::EditionLocation;
use super::release::{PreparedRelease, ReleaseError};
use super::transition::constants::PRECEDING_ROLE_COUNT;
use crate::derived::FamilyTables;
use crate::derived::accounting::{RowDiff, row_bytes};
use crate::{DerivedError, JournalError, NamespaceState};

/// Finite removal of a logical namespace and exactly its preceding owned production sources.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(in crate::derived::storage) struct PreparedNamespaceRemoval<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    namespace: NamespaceId,
    tables: &'memory FamilyTables,
    releases: [Option<PreparedRelease<'memory, 'resources, A>>; PRECEDING_ROLE_COUNT],
    changes: PhysicalChanges,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> PreparedNamespaceRemoval<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Prepares complete old-role release and logical-control deletion without mutation.
    pub(in crate::derived::storage) fn prepare(
        reader: &impl StoreRead,
        tables: &'memory FamilyTables,
        namespace: NamespaceId,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue(control) =
            NamespaceControl::read_stored(reader, tables, &namespace, memory)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let references = control.references();
        let mut releases = [None, None];
        let mut changes = PhysicalChanges::default();
        let observed = references.observed();
        let confirmed = references
            .confirmed()
            .filter(|edition| *edition != observed);
        for (destination, edition) in releases.iter_mut().zip([Some(observed), confirmed]) {
            let Some(edition) = edition else {
                continue;
            };
            let ControlFlow::Continue(release) = PreparedRelease::prepare(
                reader,
                tables,
                EditionLocation { namespace, edition },
                None::<&NamespaceControl<&NamespaceState>>,
                memory,
                checkpoint,
            )
            .map_err(ReleaseError::into_journal)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            changes = changes.combined(release.physical_changes())?;
            *destination = Some(release);
        }
        let mut bytes = None;
        reader.visit(
            tables.namespaces()?,
            namespace.identity().digest(),
            &mut |key, value| {
                bytes = Some(row_bytes(key, value));
                ControlFlow::Continue(())
            },
        )?;
        let removed = bytes.ok_or(DerivedError::RouteWithoutHeader { namespace })?;
        changes.rows = changes.rows.combined(RowDiff {
            deleted: 1,
            removed,
            ..RowDiff::default()
        })?;
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(
            Self::builder()
                .namespace(namespace)
                .tables(tables)
                .releases(releases)
                .changes(changes)
                .reservation(reservation)
                .build(),
        ))
    }

    /// Exact proposed physical removal before effects.
    pub(in crate::derived::storage) fn physical_changes(&self) -> PhysicalChanges {
        self.changes
    }

    /// Applies only the prepared finite releases; its enclosing owner abandons on every refusal.
    pub(in crate::derived::storage) fn stage(
        &mut self,
        writer: &mut impl StoreWriter,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), RowDiff>, JournalError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let mut applied = RowDiff::default();
        for release in &mut self.releases {
            if let Some(release) = release.take() {
                let ControlFlow::Continue(released) = release
                    .release(writer, checkpoint)
                    .map_err(ReleaseError::into_journal)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                applied = applied.combined(released)?;
            }
        }
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        writer.delete(
            self.tables.namespaces()?,
            self.namespace.identity().digest(),
        )?;
        let control = RowDiff {
            deleted: 1,
            removed: self
                .changes
                .rows
                .removed
                .checked_sub(applied.removed)
                .ok_or(DerivedError::AccountingOverflow {
                    current: self.changes.rows.removed,
                    additional: applied.removed,
                })?,
            ..RowDiff::default()
        };
        applied = applied.combined(control)?;
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(applied))
    }
}
