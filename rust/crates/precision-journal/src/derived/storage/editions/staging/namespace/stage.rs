use std::cell::RefCell;
use std::ops::ControlFlow;

use precision_resource_bounds::ResourceAdmission;
use precision_store::StoreWriter;

use super::PreparedNamespace;
#[cfg(test)]
use super::StagedNamespace;
use crate::derived::FamilyTables;
use crate::derived::accounting::RowDiff;
use crate::derived::storage::RowKind;
use crate::derived::storage::editions::index_partition::{
    IndexPartition, verify_candidate_index_partition,
};
use crate::derived::storage::editions::item_partition::verify_item_partition;
use crate::derived::storage::editions::location::EDITION_KEY_BYTES;
use crate::derived::storage::editions::ownership::IndexSourceVerification;
use crate::derived::storage::editions::staging::{ImmutableStageError, RowStager};
use crate::{DerivedError, JournalError};

#[cfg(test)]
impl<'candidate, 'memory, 'resources, A> PreparedNamespace<'candidate, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Consumes the writer so every partial staging or verification failure abandons it.
    ///
    /// # Errors
    /// Original row, admission/checkpoint, semantic reverse-index or complete-source verification refusal.
    pub(in crate::derived::storage::editions) fn stage<W: StoreWriter>(
        self,
        mut writer: W,
        tables: &FamilyTables,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<
        ControlFlow<(), StagedNamespace<'candidate, 'memory, 'resources, A, W>>,
        ImmutableStageError,
    > {
        let result_bytes = size_of::<StagedNamespace<'_, '_, '_, A, W>>() - size_of::<Self>();
        let reservation = self
            .memory
            .reserve(result_bytes as u64)
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        let ControlFlow::Continue(applied) = self.stage_rows(&mut writer, tables, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(StagedNamespace {
            writer,
            prepared: self,
            writes: applied,
            _reservation: reservation,
        }))
    }
}

impl<A> PreparedNamespace<'_, '_, '_, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Stages one source while the enclosing transaction retains its preparation grants.
    ///
    /// # Errors
    /// Original source, index, resource, checkpoint or backend refusal.
    pub(in crate::derived::storage::editions) fn stage_rows<W: StoreWriter>(
        &self,
        writer: &mut W,
        tables: &FamilyTables,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), RowDiff>, ImmutableStageError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)
            .map_err(JournalError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let insertion_bytes = size_of::<RowStager<'_, '_, '_, A, W>>()
            + size_of::<Option<u64>>()
            + EDITION_KEY_BYTES
            + size_of::<bool>();
        let mut frame = self
            .memory
            .reserve(
                (insertion_bytes
                    + size_of::<RowDiff>()
                    + size_of::<ControlFlow<(), RowDiff>>()
                    + size_of::<RefCell<&mut dyn FnMut() -> Result<(), JournalError>>>())
                    as u64,
            )
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(row_changes) = self.insert_rows(writer, tables, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let released = frame.shrink(insertion_bytes as u64);
        debug_assert!(released);
        tracing::debug!(phase = "row insertion", "namespace staging phase completed");
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        tracing::debug!(
            phase = "item verification",
            "namespace staging phase entered"
        );
        let location = *self.location();
        let ControlFlow::Continue(verified) = verify_item_partition(
            &*writer,
            tables,
            location,
            Some(self.measures()),
            self.candidate.claims,
            self.memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if let Some(outcome) = verified.unverified {
            return Err(ImmutableStageError::Unverified { outcome });
        }
        drop(verified);
        tracing::debug!(
            phase = "item verification",
            "namespace staging phase completed"
        );
        let checkpoint = RefCell::new(checkpoint as &mut dyn FnMut() -> Result<(), JournalError>);
        let mut sources = IndexSourceVerification::new(&*writer, tables, self.memory);
        for partition in [IndexPartition::Owner, IndexPartition::Element] {
            tracing::debug!(
                ?partition,
                phase = "reverse index verification",
                "namespace staging phase entered"
            );
            if verify_candidate_index_partition(
                &mut sources,
                partition,
                (location, self.candidate.claims),
                &checkpoint,
            )?
            .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            tracing::debug!(
                ?partition,
                phase = "reverse index verification",
                "namespace staging phase completed"
            );
        }
        if crate::derived::checked_checkpoint(&mut *checkpoint.borrow_mut())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(row_changes))
    }

    fn insert_rows<W: StoreWriter>(
        &self,
        writer: &mut W,
        tables: &FamilyTables,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), RowDiff>, ImmutableStageError> {
        let location = *self.location();
        if self.attestation.is_none() {
            let mut unexpected = false;
            writer
                .visit(
                    tables.attestations().map_err(JournalError::from)?,
                    &location.key(),
                    &mut |_, _| {
                        unexpected = true;
                        ControlFlow::Continue(())
                    },
                )
                .map_err(JournalError::from)?;
            if unexpected {
                return Err(ImmutableStageError::UnexpectedAttestation {
                    location,
                    generation: tables.generation(),
                });
            }
        }
        tracing::debug!(phase = "row insertion", "namespace staging phase entered");
        let row_changes = {
            let mut rows = RowStager::new(writer, tables, location, self.memory, checkpoint);
            let mut row_changes = RowDiff::default();
            for claim in self.candidate.claims {
                let ControlFlow::Continue(row) = rows.claim(claim)? else {
                    return Ok(ControlFlow::Break(()));
                };
                row_changes = row_changes.combined(row).map_err(JournalError::from)?;
            }
            let ControlFlow::Continue(reads) =
                rows.ordinals(RowKind::Read, self.candidate.reads.observations())?
            else {
                return Ok(ControlFlow::Break(()));
            };
            row_changes = row_changes.combined(reads).map_err(JournalError::from)?;
            if let Some(qualification) = self.candidate.qualification {
                let ControlFlow::Continue(references) =
                    rows.ordinals(RowKind::Reference, &qualification.references)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                row_changes = row_changes
                    .combined(references)
                    .map_err(JournalError::from)?;
                let ControlFlow::Continue(return_reads) =
                    rows.ordinals(RowKind::ReturnRead, &qualification.return_reads)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                row_changes = row_changes
                    .combined(return_reads)
                    .map_err(JournalError::from)?;
                let ControlFlow::Continue(return_queries) =
                    rows.ordinals(RowKind::ReturnQuery, &qualification.return_queries)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                row_changes = row_changes
                    .combined(return_queries)
                    .map_err(JournalError::from)?;
                let ControlFlow::Continue(refusals) =
                    rows.ordinals(RowKind::Refusal, &qualification.refusals)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                row_changes = row_changes.combined(refusals).map_err(JournalError::from)?;
            }
            if let Some(attestation) = self.attestation {
                let ControlFlow::Continue(attestation) = rows.attestation(attestation)? else {
                    return Ok(ControlFlow::Break(()));
                };
                row_changes = row_changes
                    .combined(attestation)
                    .map_err(JournalError::from)?;
            }
            row_changes
        };
        let ControlFlow::Continue(production) =
            self.production.stage(writer, tables, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let row_changes = row_changes
            .combined(production.row_diff(EDITION_KEY_BYTES)?)
            .map_err(JournalError::from)?;
        drop(production);
        Ok(ControlFlow::Continue(row_changes))
    }
}
