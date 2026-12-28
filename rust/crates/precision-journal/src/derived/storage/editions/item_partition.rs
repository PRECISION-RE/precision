use std::{cell::Cell, ops::ControlFlow};

use precision_binary_model::InputIdentity;
use precision_claims::Claim;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::StoreRead;

use super::ScopedOutcome;
#[cfg(test)]
use super::item_indexes::{ClaimIndexSource, verify_claim_indexes};
use super::item_indexes::{claim_index_selection_bytes, verify_partition_claim_indexes};
use super::item_inventory::{
    InventoryState, RecordedItemMeasures, VerifiedItemInventory, can_replay_inventory,
};
use super::item_measures::{
    ReservedItemMeasures, ReservedItemOutcome, census_checkpoint_bytes, measure_census_item_bytes,
    measure_items,
};
#[cfg(test)]
use super::item_models::validate_models;
use super::item_models::{ValidatedItemModels, validate_models_in};
use super::location::{EDITION_KEY_BYTES, EditionLocation};
use super::source_key::EditionSourceKey;
use crate::derived::FamilyTables;
use crate::derived::accounting::add;
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::derived::storage::namespace_measures::{
    NamespaceMeasures, ProductionDigest, ReservedNamespaceMeasures,
};
use crate::derived::storage::stored_measures::check_stored_measure;
use crate::{DerivedError, JournalError};

/// Validates source items and their forward indexes against admitted fixed producing facts.
///
/// The original digest precedes model, count, mapping, index and measure refusals.
///
/// # Errors
/// Original integrity, admission, checkpoint or backend refusal.
pub(super) fn verify_item_partition<'memory, 'resources, A, Reader>(
    reader: &Reader,
    tables: &FamilyTables,
    source: EditionLocation,
    recorded: Option<&NamespaceMeasures>,
    candidate_claims: &[Claim],
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ReservedItemMeasures<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
{
    verify_item_partition_source(
        reader,
        tables,
        EditionSourceKey::Location(&source),
        recorded.map(RecordedItemMeasures::Materialized),
        candidate_claims,
        memory,
        checkpoint,
    )
}

/// Receipt of an authenticated production with the state its inventory reports to the caller.
pub(super) struct RecordedInventory<'state, 'memory, 'resources, A: ResourceAdmission + ?Sized, M> {
    pub(super) measures: ReservedNamespaceMeasures<'memory, 'resources, A, M>,
    pub(super) state: &'state Cell<InventoryState>,
}

/// Verifies items using the original receipt for the authenticated production inventory.
pub(super) fn verify_recorded_item_source<'memory, 'resources, A, M, Reader>(
    reader: &Reader,
    tables: &FamilyTables,
    key: &[u8; EDITION_KEY_BYTES],
    recorded: RecordedInventory<'_, 'memory, 'resources, A, M>,
    memory: &'memory ScopedMemory<'resources, A>,
    mut retain: impl FnMut(JournalError) -> Result<ControlFlow<()>, JournalError>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ReservedItemMeasures<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionDigest,
    Reader: StoreRead + ?Sized,
{
    let source = EditionSourceKey::Original(key);
    let RecordedInventory {
        measures: recorded,
        state: inventory_state,
    } = recorded;
    if let Some(inventory) = recorded.measures().inventory() {
        return verify_item_partition_source(
            reader,
            tables,
            source,
            Some(RecordedItemMeasures::Materialized(inventory)),
            &[],
            memory,
            checkpoint,
        );
    }
    let (measures, mut workspace) = recorded.into_parts();
    let bytes = size_of::<VerifiedItemInventory<'_, '_, '_, A, Reader>>() + size_of_val(&retain);
    let prepared = (|| -> Result<_, JournalError> {
        if !can_replay_inventory(reader, memory) {
            return Err(DerivedError::UnreportedSourceInspection.into());
        }
        let additional = (bytes as u64).saturating_sub(workspace.retained_bytes());
        if grow_projection_checked(&mut workspace, additional)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(tables.namespaces()?))
    })();
    let table = match prepared {
        Ok(ControlFlow::Continue(prepared)) => prepared,
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(cause) => {
            inventory_state.set(InventoryState::PreparationRefused);
            return Err(cause);
        }
    };
    let digest = {
        let measures = measures;
        measures.content_digest()
    };
    let mut inventory = VerifiedItemInventory::of_verified_source(
        reader,
        table,
        key,
        (digest, workspace),
        memory,
        inventory_state,
        &mut retain,
    );
    verify_item_partition_source(
        reader,
        tables,
        source,
        Some(RecordedItemMeasures::Verified(&mut inventory)),
        &[],
        memory,
        checkpoint,
    )
}

/// Verifies the same partition while borrowing its original physical source.
pub(super) fn verify_item_partition_source<'memory, 'resources, A, Reader>(
    reader: &Reader,
    tables: &FamilyTables,
    source: EditionSourceKey<'_>,
    mut recorded: Option<RecordedItemMeasures<'_, '_, '_, A, Reader>>,
    candidate_claims: &[Claim],
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ReservedItemMeasures<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
{
    let request_bytes = (size_of_val(&recorded)
        + size_of::<EditionSourceKey<'_>>()
        + size_of::<&[Claim]>()
        + size_of::<MemoryReservation<'_, '_, A>>()) as u64;
    let frame = memory.reserve(request_bytes);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(Into::<DerivedError>::into)?;
    let ControlFlow::Continue(mut measured) =
        measure_items(reader, tables, source, memory, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if let Some(recorded) = &mut recorded {
        let expected = recorded.digest();
        if &measured.digest != expected {
            return Err(
                measured.into_failure::<{ size_of::<InputIdentity>() }>(|actual| {
                    DerivedError::ContentDigestMismatch {
                        namespace: source.namespace(),
                        expected: *expected,
                        actual: Box::new(actual),
                    }
                    .into()
                }),
            );
        }
        // The inventory reopens the authenticated production by its physical
        // key. It has no further use for the content digest after comparison.
        recorded.finish_digest();
    }
    let proof_bytes = size_of::<Option<ValidatedItemModels<'_, '_, Reader, A>>>() as u64;
    let index_bytes = (claim_index_selection_bytes::<A>() + size_of::<u64>()) as u64;
    if grow_projection_checked(&mut frame, proof_bytes)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    {
        let ControlFlow::Continue(validated) = validate_models_in(
            reader,
            tables,
            source,
            candidate_claims,
            memory,
            (Some(&mut frame), &mut measured),
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if let Some(recorded) = &mut recorded {
            let ControlFlow::Continue(counts_match) = recorded.counts_match(&measured.counts)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if counts_match == Some(false) {
                return Err(measured.into_failure::<0>(|_| {
                    DerivedError::IncompleteNamespace {
                        namespace: source.namespace(),
                    }
                    .into()
                }));
            }
            let ControlFlow::Continue(paired) = recorded.evidence_matches_mapping()? else {
                return Ok(ControlFlow::Break(()));
            };
            if paired == Some(false) {
                return Err(measured.into_failure::<0>(|_| {
                    DerivedError::EvidenceMemoInconsistent {
                        namespace: source.namespace(),
                    }
                    .into()
                }));
            }
        }
        if grow_projection_checked(&mut frame, index_bytes)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(indexes) = verify_partition_claim_indexes(
            reader,
            tables,
            source,
            (validated, candidate_claims),
            &mut frame,
            &mut measured,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        measured.bytes = add(measured.bytes, indexes)?;
    }
    let released = frame.shrink(index_bytes);
    debug_assert!(released);
    if let Some(recorded) = recorded
        && verify_inventory_totals(recorded, source, &measured, &mut frame)?.is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(measured))
}

fn verify_inventory_totals<A, Reader>(
    mut recorded: RecordedItemMeasures<'_, '_, '_, A, Reader>,
    source: EditionSourceKey<'_>,
    measured: &ReservedItemMeasures<'_, '_, A>,
    frame: &mut MemoryReservation<'_, '_, A>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
{
    if grow_projection_checked(frame, size_of::<Result<(), DerivedError>>() as u64)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let ControlFlow::Continue(bytes) = recorded.bytes()? else {
        return Ok(ControlFlow::Break(()));
    };
    if let Some(bytes) = bytes {
        check_stored_measure(
            source.namespace(),
            "byte total",
            bytes,
            measured.bytes,
            measured.bytes_verified,
        )?;
    }
    let ControlFlow::Continue(memory) = recorded.memory()? else {
        return Ok(ControlFlow::Break(()));
    };
    if let Some(memory) = memory {
        check_stored_measure(
            source.namespace(),
            "retained memory",
            memory,
            measured.memory,
            true,
        )?;
    }
    Ok(ControlFlow::Continue(()))
}

/// Checks an original census partition whose owning measures were unavailable.
/// The caller already owns the scoped header refusal.
pub(super) fn verify_unowned_item_source<'memory, 'resources, A, Reader, C>(
    reader: &Reader,
    tables: &FamilyTables,
    original: &[u8; EDITION_KEY_BYTES],
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), C>,
) -> Result<ControlFlow<(), ReservedItemOutcome<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Reader: StoreRead + ?Sized,
    C: Into<JournalError>,
{
    let checking = census_checkpoint_bytes::<C>();
    let request = checking + size_of::<MemoryReservation<'_, '_, A>>();
    let admitted = memory.reserve(request as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = admitted.map_err(Into::<DerivedError>::into)?;
    let ControlFlow::Continue(bytes) =
        measure_census_item_bytes(reader, tables, original, &mut frame, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let proof = size_of::<(
        Option<ValidatedItemModels<'_, '_, Reader, A>>,
        Option<ScopedOutcome>,
        EditionSourceKey<'_>,
    )>();
    if grow_projection_checked(&mut frame, proof as u64)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let source = EditionSourceKey::Original(original);
    let mut checkpoint = || checkpoint().map_err(Into::into);
    let mut outcome = None;
    let ControlFlow::Continue(validated) = validate_models_in(
        reader,
        tables,
        source,
        &[],
        memory,
        (Some(&mut frame), &mut outcome),
        &mut checkpoint,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let index = claim_index_selection_bytes::<A>() + size_of::<u64>() + size_of::<&[Claim]>();
    if grow_projection_checked(&mut frame, index as u64)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let ControlFlow::Continue(indexes) = verify_partition_claim_indexes(
        reader,
        tables,
        source,
        (validated, &[]),
        &mut frame,
        &mut outcome,
        &mut checkpoint,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    add(bytes, indexes)?;
    Ok(ControlFlow::Continue(ReservedItemOutcome::from_grant(
        outcome, frame,
    )))
}

#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod tests;
