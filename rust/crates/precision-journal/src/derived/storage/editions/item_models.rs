use std::{cell::RefCell, ops::ControlFlow};

use precision_binary_model::SHA256_HEX_CHARS;
use precision_claims::Claim;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::StoreRead;

use super::claim_source::{ValidatedClaimId, read_validated_claim_id};
use super::item_key::EditionItemKey;
use super::item_measures::ItemVerification;
#[cfg(test)]
use super::item_measures::ReservedItemMeasures;
use super::source_key::EditionSourceKey;
use super::source_partition::visit_source_rows_with_failure;
use crate::derived::FamilyTables;
use crate::derived::accounting::add;
use crate::derived::error::StoredClaimCheck;
use crate::derived::storage::stored_row::{
    ClaimReadResult, ConsumerStop, row_failure, validate_ordinal_in,
};
use crate::derived::storage::{NamespaceUnverified, RowKind, UnverifiedOperation};
use crate::{DerivedError, JournalError};

/// Model validation of one complete item partition in the original store view.
pub(super) struct ValidatedItemModels<
    'view,
    'resources,
    Reader: StoreRead + ?Sized,
    A: ResourceAdmission + ?Sized,
> {
    reader: &'view Reader,
    tables: &'view FamilyTables,
    source: EditionSourceKey<'view>,
    memory: &'view ScopedMemory<'resources, A>,
    exact_submissions: Option<&'view [Claim]>,
}

impl<Reader: StoreRead + ?Sized, A: ResourceAdmission + ?Sized> std::fmt::Debug
    for ValidatedItemModels<'_, '_, Reader, A>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ValidatedItemModels")
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

impl<Reader: StoreRead + ?Sized, A: ResourceAdmission + ?Sized>
    ValidatedItemModels<'_, '_, Reader, A>
{
    pub(super) fn covers(
        &self,
        reader: &Reader,
        tables: &FamilyTables,
        source: EditionSourceKey<'_>,
        memory: &ScopedMemory<'_, A>,
    ) -> bool {
        std::ptr::eq(self.reader, reader)
            && std::ptr::eq(self.tables, tables)
            && self.source.matches(source)
            && std::ptr::eq(self.memory, memory)
            && reader.has_stable_read_view()
    }

    /// Whether every checked stored Claim was an exact record from these submissions.
    pub(super) fn proves_exact_submissions(&self, candidates: &[Claim]) -> bool {
        self.exact_submissions
            .is_some_and(|verified| std::ptr::eq(verified, candidates))
    }
}

/// Validates every complete key and model after the original digest is known.
///
/// # Errors
/// Original source, key, ordinal, non-memory resource, checkpoint or backend refusal.
#[cfg(test)]
pub(super) fn validate_models<'view, 'resources, A, Reader>(
    reader: &'view Reader,
    tables: &'view FamilyTables,
    source: EditionSourceKey<'view>,
    candidate_claims: &'view [Claim],
    memory: &'view ScopedMemory<'resources, A>,
    measured: &mut impl ItemVerification,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<ValidatedItemModels<'view, 'resources, Reader, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
{
    validate_models_in(
        reader,
        tables,
        source,
        candidate_claims,
        memory,
        (None, measured),
        checkpoint,
    )
}

/// Validates the partition while its caller's proof destination is still empty.
pub(super) fn validate_models_in<
    'view,
    'memory: 'view,
    'resources,
    A,
    Reader,
    Measure,
    Checkpoint,
>(
    reader: &'view Reader,
    tables: &'view FamilyTables,
    source: EditionSourceKey<'view>,
    candidate_claims: &'view [Claim],
    memory: &'memory ScopedMemory<'resources, A>,
    (pending_proof, measured): (
        Option<&mut MemoryReservation<'memory, 'resources, A>>,
        &mut Measure,
    ),
    checkpoint: &mut Checkpoint,
) -> Result<ControlFlow<(), Option<ValidatedItemModels<'view, 'resources, Reader, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
    Measure: ItemVerification,
    Checkpoint: FnMut() -> Result<(), JournalError>,
{
    let proof = size_of::<Option<ValidatedItemModels<'view, 'resources, Reader, A>>>();
    let pending_proof = pending_proof.filter(|receipt| {
        std::ptr::eq(receipt.workspace(), memory)
            && receipt.retained_bytes() >= proof as u64
            && reader.has_stable_read_view()
            && memory.admission().live_memory_admission_is_passive()
    });
    let offered = pending_proof.as_ref().map_or(0, |_| proof);
    let (prefix_bytes, _) = model_row_workspace(offered != 0);
    let response = size_of::<Option<JournalError>>();
    let trace_validation = tracing::enabled!(tracing::Level::TRACE);
    let timing = if trace_validation {
        size_of::<Option<std::time::Instant>>()
    } else {
        0
    };
    let outcome = size_of::<Result<NamespaceUnverified, DerivedError>>().saturating_sub(response);
    let resident = size_of::<ItemModelScan<'_, '_, '_, A, Measure, Checkpoint>>()
        + size_of::<std::cell::Cell<bool>>()
        + timing
        + outcome;
    let working = resident.saturating_sub(offered) as u64;
    let mut owned;
    let frame = if let Some(frame) = pending_proof {
        frame
            .grow(working + prefix_bytes)
            .map_err(Into::<DerivedError>::into)?;
        frame
    } else {
        owned = memory
            .reserve(working + prefix_bytes)
            .map_err(Into::<DerivedError>::into)?;
        &mut owned
    };
    let released = frame.shrink(prefix_bytes);
    debug_assert!(released);
    let (completed, all_submissions_exact) = {
        let mut scan = ItemModelScan {
            source,
            generation: tables.generation(),
            candidate_claims,
            frame: &mut *frame,
            measured,
            checkpoint,
            covered_by_proof: offered != 0,
            trace_validation,
            current: None,
            count: 0,
            all_submissions_exact: !candidate_claims.is_empty(),
            refusal: None,
        };
        let visited = visit_source_rows_with_failure(
            reader,
            tables.items()?,
            source,
            memory,
            |key, value| scan.visit(key, value),
        )?;
        let completed = match visited {
            ControlFlow::Continue(Ok(())) => ControlFlow::Continue(()),
            ControlFlow::Continue(Err(ConsumerStop)) => {
                return Err(scan
                    .refusal
                    .take()
                    .unwrap_or_else(|| DerivedError::UnreportedSourceInspection.into()));
            }
            ControlFlow::Break(()) => ControlFlow::Break(()),
        };
        (completed, scan.all_submissions_exact)
    };
    if offered != 0 && completed.is_continue() {
        let released = frame.shrink(working);
        debug_assert!(released);
    }
    Ok(completed.map_continue(|()| {
        (!measured.has_unverified_items() && reader.has_stable_read_view()).then(|| {
            ValidatedItemModels {
                reader,
                tables,
                source,
                memory,
                exact_submissions: all_submissions_exact.then_some(candidate_claims),
            }
        })
    }))
}

/// State that remains live while a borrowed partition lends each item.
/// The range callback borrows the state once, and the original frame owns it.
struct ItemModelScan<'scan, 'memory, 'resources, A: ResourceAdmission + ?Sized, Measure, Checkpoint>
{
    source: EditionSourceKey<'scan>,
    generation: crate::schema::FamilyGeneration,
    candidate_claims: &'scan [Claim],
    frame: &'scan mut MemoryReservation<'memory, 'resources, A>,
    measured: &'scan mut Measure,
    checkpoint: &'scan mut Checkpoint,
    covered_by_proof: bool,
    trace_validation: bool,
    current: Option<RowKind>,
    count: u64,
    all_submissions_exact: bool,
    refusal: Option<JournalError>,
}

fn model_row_workspace(covered_by_proof: bool) -> (u64, u64) {
    let reply = size_of::<Option<JournalError>>();
    let prefix = size_of::<Result<ControlFlow<()>, DerivedError>>();
    if covered_by_proof {
        let parsing = size_of::<Result<EditionItemKey<'_>, super::item_key::EditionItemKeyError>>();
        let row = size_of::<(RowKind, Option<&[u8; SHA256_HEX_CHARS / 2]>)>();
        (prefix.max(parsing).saturating_sub(reply) as u64, row as u64)
    } else {
        (prefix as u64, 0)
    }
}

/// Kind of the row at `key`, with its digest when it holds a claim, after advancing the count of its kind.
#[expect(
    clippy::expect_used,
    reason = "the parsed key proves the length of a claim digest"
)]
fn locate_row<'key>(
    key: &'key [u8],
    source: EditionSourceKey<'_>,
    current: &mut Option<RowKind>,
    count: &mut u64,
) -> Result<(RowKind, Option<&'key [u8; SHA256_HEX_CHARS / 2]>), JournalError> {
    let parsed = EditionItemKey::read_with_source(key, source).map_err(row_failure)?;
    let kind = parsed.kind();
    if *current != Some(kind) {
        *current = Some(kind);
        *count = 0;
    }
    let digest = if kind == RowKind::Claim {
        Some(
            parsed
                .suffix()
                .try_into()
                .expect("validated Claim key digest"),
        )
    } else {
        parsed.require_ordinal(*count).map_err(row_failure)?;
        None
    };
    *count = add(*count, 1)?;
    Ok((kind, digest))
}

impl<A, Measure, Checkpoint> ItemModelScan<'_, '_, '_, A, Measure, Checkpoint>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Measure: ItemVerification,
    Checkpoint: FnMut() -> Result<(), JournalError>,
{
    fn visit(&mut self, key: &[u8], value: &[u8]) -> Result<ControlFlow<()>, ConsumerStop> {
        let mut report = |source| {
            self.refusal = Some(source);
            ConsumerStop
        };
        let checked = (self.checkpoint)();
        if crate::derived::projection_entry()
            .map_err(&mut report)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checked.map_err(&mut report)?;
        let prefix = {
            let (prefix, row) = model_row_workspace(self.covered_by_proof);
            self.frame.grow(prefix + row)
        };
        if crate::derived::projection_entry()
            .map_err(&mut report)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        prefix.map_err(|cause| report(Into::<DerivedError>::into(cause).into()))?;
        let (kind, claim_digest) = locate_row(key, self.source, &mut self.current, &mut self.count)
            .map_err(&mut report)?;
        let validation_started = self.trace_validation.then(std::time::Instant::now);
        let checkpoint_refused = std::cell::Cell::new(false);
        let checked = if let Some(digest) = claim_digest {
            let released = self
                .frame
                .shrink(model_row_workspace(self.covered_by_proof).0);
            debug_assert!(released);
            let checkpoint = RefCell::new(&mut *self.checkpoint);
            let reply_extra = size_of::<RefCell<ClaimReadResult>>()
                .saturating_sub(size_of::<Option<JournalError>>());
            let checkpoint_frame = self.frame.workspace().reserve(
                (size_of_val(&checkpoint)
                    + reply_extra
                    + size_of::<Result<ControlFlow<(), ValidatedClaimId>, ConsumerStop>>())
                    as u64,
            );
            if crate::derived::projection_entry()
                .map_err(&mut report)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let _checkpoint_frame = checkpoint_frame
                .map_err(|cause| report(Into::<DerivedError>::into(cause).into()))?;
            let result = RefCell::new(ClaimReadResult::default());
            let checked = read_validated_claim_id(
                value,
                digest,
                self.candidate_claims,
                self.frame.workspace(),
                &|| {
                    let result = checkpoint.borrow_mut()();
                    if result.is_err() {
                        checkpoint_refused.set(true);
                    }
                    result
                },
                &result,
            );
            match checked {
                Ok(ControlFlow::Continue(id)) if id.id.digest() == digest => {
                    self.all_submissions_exact &= id.exact_submission;
                    Ok(ControlFlow::Continue(()))
                }
                Ok(ControlFlow::Continue(_)) => Err(DerivedError::RowKeyMismatch {
                    namespace: self.source.namespace(),
                }
                .into()),
                Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
                Err(ConsumerStop) => {
                    let cause = result.borrow_mut().take_error();
                    Err(cause)
                }
            }
        } else {
            let checked = validate_ordinal_in(kind, value, self.frame.workspace())
                .map_err(JournalError::from);
            let released = self
                .frame
                .shrink(model_row_workspace(self.covered_by_proof).0);
            debug_assert!(released);
            checked
        };
        self.finish_visit(
            kind,
            claim_digest,
            checked,
            validation_started,
            &checkpoint_refused,
        )
    }

    fn finish_visit(
        &mut self,
        kind: RowKind,
        claim_digest: Option<&[u8; SHA256_HEX_CHARS / 2]>,
        checked: Result<ControlFlow<()>, JournalError>,
        validation_started: Option<std::time::Instant>,
        checkpoint_refused: &std::cell::Cell<bool>,
    ) -> Result<ControlFlow<()>, ConsumerStop> {
        let mut report = |source| {
            self.refusal = Some(source);
            ConsumerStop
        };
        if crate::derived::projection_entry()
            .map_err(&mut report)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if let Some(started) = validation_started {
            tracing::trace!(?kind, elapsed = ?started.elapsed(), "item model validation completed");
        }
        if checkpoint_refused.get() {
            return checked.map_err(&mut report);
        }
        let checked = if let Some(digest) = claim_digest {
            checked.map_err(|error| {
                StoredClaimCheck::Item.bind(error, digest, || {
                    (
                        self.source.namespace(),
                        self.generation,
                        self.source.edition(),
                    )
                })
            })
        } else {
            checked
        };
        let outcome = match checked {
            Ok(outcome) => outcome,
            Err(JournalError::Derived(refusal)) => {
                // The selected error leaves the shared reply before its
                // classification takes that same slot.
                let outcome = NamespaceUnverified::resolve_refusal(
                    self.source.namespace(),
                    UnverifiedOperation::RowValidation,
                    refusal,
                )
                .map_err(|refusal| report(refusal.into()))?;
                self.measured
                    .retain_unverified_item(outcome, kind == RowKind::Claim);
                ControlFlow::Continue(())
            }
            Err(other) => return Err(report(other)),
        };
        if self.covered_by_proof {
            let released = self.frame.shrink(model_row_workspace(true).1);
            debug_assert!(released);
        }
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests;
