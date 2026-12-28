use std::ops::{Bound, ControlFlow};

use precision_claims::{Claim, ClaimId};
use precision_project_format::{SourceError, is_canonical_stored_element};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::StoreRead;

use super::claim_source::{find_candidate_claim, matches_submitted_element};
use super::element_source::read_element;
use super::index_key::{EditionIndexKey, EditionIndexKeyError};
use super::index_key_bytes::ReservedIndexKey;
use super::index_validation::{require_indexed_claim, require_indexed_item};
use super::location::EditionLocation;
use super::ownership::IndexSourceVerification;
use super::source_key::EditionSourceKey;
use crate::JournalError;
use crate::derived::accounting::add;
use crate::derived::storage::prepared_range::next_prepared;
use crate::derived::storage::stored_row::{replay_source_failure, row_failure};
use crate::derived::{DerivedError, FamilyTables};

const INDEX_TIMING_SLOTS: usize = 3;

type OriginalIndexKey<'key> = (EditionLocation, EditionIndexKey<'key>, Option<&'key [u8]>);

/// The physical secondary-index partition being validated.
#[derive(Debug, Clone, Copy)]
pub(in crate::derived::storage) enum IndexPartition {
    Owner,
    Element,
}

struct PreparedIndex<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    source: EditionLocation,
    claim: ClaimId,
    key: ReservedIndexKey<'memory, 'resources, A>,
    bytes: u64,
    verified_candidate_row: bool,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl IndexPartition {
    /// Validates a reverse row against its exact retained role, producing source and canonical claim.
    ///
    /// # Errors
    /// Original key/value, source ownership, claim, element, admission or backend refusal.
    pub(in crate::derived::storage) fn verify_row<A>(
        self,
        sources: &mut IndexSourceVerification<'_, '_, '_, impl StoreRead + ?Sized, A>,
        key: &[u8],
        value_length: usize,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<()>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if value_length != 0 {
            return Err(row_failure(EditionIndexKeyError::NonemptyValue {
                actual: value_length,
            })
            .into());
        }
        let (reader, tables, memory) = (sources.reader, sources.tables, sources.memory);
        let resident =
            size_of::<OriginalIndexKey<'_>>() + size_of::<MemoryReservation<'_, '_, A>>();
        let read = size_of::<Result<OriginalIndexKey<'_>, EditionIndexKeyError>>()
            + size_of::<MemoryReservation<'_, '_, A>>();
        let mut frame = memory
            .reserve(resident.max(read) as u64)
            .map_err(Into::<DerivedError>::into)?;
        let (source, parsed, encoded) = self.read_key(key).map_err(row_failure)?;
        let released = frame.shrink(read.saturating_sub(resident) as u64);
        debug_assert!(released);
        if let Some(encoded) = encoded {
            let ControlFlow::Continue(canonical) = canonical_index_element(encoded, memory)? else {
                return Ok(ControlFlow::Break(()));
            };
            // The proved element and fixed-width suffix can stay borrowed
            // from the admitted range key. Retain the typed rebuild for a
            // spelling that the canonical parser did not prove.
            if !canonical {
                let ControlFlow::Continue(element) = read_element(encoded, memory)? else {
                    return Ok(ControlFlow::Break(()));
                };
                let restored = ReservedIndexKey::element_digest(
                    EditionSourceKey::Location(&source),
                    parsed.claim(),
                    &element.element,
                    memory,
                )?;
                if restored.as_slice() != key {
                    return Err(row_failure(EditionIndexKeyError::Element).into());
                }
            }
        }
        sources.check(source, || {
            require_indexed_claim(
                reader,
                tables,
                &source,
                (parsed.claim(), encoded),
                &[],
                memory,
                checkpoint,
            )
        })
    }

    fn read_key(self, key: &[u8]) -> Result<OriginalIndexKey<'_>, EditionIndexKeyError> {
        match self {
            Self::Owner => {
                EditionIndexKey::read_owner(key).map(|(source, parsed)| (source, parsed, None))
            }
            Self::Element => EditionIndexKey::read_element(key)
                .map(|(source, parsed, element)| (source, parsed, Some(element))),
        }
    }

    fn prepare<'memory, 'resources, A>(
        self,
        key: &[u8],
        value: &[u8],
        memory: &'memory ScopedMemory<'resources, A>,
        verified_candidate: Option<(EditionLocation, &[Claim])>,
    ) -> Result<ControlFlow<(), PreparedIndex<'memory, 'resources, A>>, DerivedError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let reservation = memory
            .reserve(
                (size_of::<PreparedIndex<'_, '_, A>>() - size_of::<ReservedIndexKey<'_, '_, A>>()
                    + size_of::<Option<&Claim>>()
                    + size_of::<Option<&[u8]>>()) as u64,
            )
            .map_err(Into::<DerivedError>::into)?;
        EditionIndexKey::require_empty_value(value).map_err(row_failure)?;
        let (source, parsed, encoded_element) = self.read_key(key).map_err(row_failure)?;
        let claim = ClaimId::from_digest(*parsed.claim());
        let candidate = verified_candidate
            .filter(|(location, _)| *location == source)
            .and_then(|(_, claims)| find_candidate_claim(claims, claim.digest()));
        let (prepared, verified_candidate_row) = if let Some(encoded) = encoded_element {
            let matches = if let Some(candidate) = candidate {
                let ControlFlow::Continue(matches) =
                    matches_submitted_element(candidate, encoded, memory)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                matches
            } else {
                false
            };
            let canonical = if matches {
                true
            } else {
                let ControlFlow::Continue(canonical) = canonical_index_element(encoded, memory)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                canonical
            };
            if canonical {
                let transfer = memory.reserve(
                    (size_of::<Result<ReservedIndexKey<'_, '_, A>, DerivedError>>()
                        + size_of::<MemoryReservation<'_, '_, A>>()) as u64,
                );
                if precision_wire_model::projection_checkpoint()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let transfer = transfer.map_err(Into::<DerivedError>::into)?;
                let prepared =
                    ReservedIndexKey::element_from_stored(source, claim, encoded, memory);
                if precision_wire_model::projection_checkpoint()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let prepared = prepared?;
                drop(transfer);
                if precision_wire_model::projection_checkpoint()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                // Canonical key bytes only prove the standalone subject. The complete
                // Claim and role still require verification unless this is a proved submission.
                (prepared, matches)
            } else {
                let ControlFlow::Continue(element) = read_element(encoded, memory)? else {
                    return Ok(ControlFlow::Break(()));
                };
                (
                    ReservedIndexKey::element(source, claim, &element.element, memory)?,
                    false,
                )
            }
        } else {
            (
                ReservedIndexKey::owner(source, claim, memory)?,
                candidate.is_some(),
            )
        };
        if prepared.as_slice() != key {
            return Err(row_failure(EditionIndexKeyError::Element));
        }
        Ok(ControlFlow::Continue(PreparedIndex {
            source,
            claim,
            key: prepared,
            bytes: add(key.len() as u64, value.len() as u64)?,
            verified_candidate_row,
            _reservation: reservation,
        }))
    }
}

/// Validates a reverse partition against actual complete observed or confirmed production ownership.
///
/// # Errors
/// Original index, logical owner, production, attestation, admission or checkpoint refusal.
#[cfg(test)]
pub(super) fn verify_owned_index_partition<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    partition: IndexPartition,
    memory: &ScopedMemory<'_, A>,
    mut checkpoint: impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), (u64, u64)>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    // Both visitors share the original work budget after each backend guard ends.
    let checkpoint = std::cell::RefCell::new(&mut checkpoint);
    let _frame = memory
        .reserve(size_of_val(&checkpoint) as u64)
        .map_err(Into::<DerivedError>::into)?;
    verify_index_partition(
        reader,
        tables,
        partition,
        memory,
        || checkpoint.borrow_mut()(),
        |location| {
            let checked = checkpoint.borrow_mut()();
            if crate::derived::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            checked?;
            Ok(
                super::ownership::read_owned_production(reader, tables, location, memory)?
                    .map_continue(|_| ()),
            )
        },
    )
}

/// Validates every reverse index reference with a single admitted continuation key.
/// Source and item lookups run after the range guard ends, including on a writer.
///
/// # Errors
/// Original row, source, missing-item, admission, checkpoint or backend refusal.
#[cfg(test)]
pub(super) fn verify_index_partition<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    partition: IndexPartition,
    memory: &ScopedMemory<'_, A>,
    checkpoint: impl FnMut() -> Result<(), JournalError>,
    mut require_source: impl FnMut(EditionLocation) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), (u64, u64)>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    verify_partition(
        reader,
        tables,
        partition,
        memory,
        checkpoint,
        |source, check_item| {
            let required = require_source(source);
            if crate::derived::projection_entry()?.is_break() || required?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            check_item()
        },
        None,
    )
}

/// Verifies reverse index rows after the caller has staged and verified the candidate's claims.
///
/// The claims are strictly ordered by ID and belong to the same edition in the same writer.
/// An unexpected row goes through the detailed stored-claim check at its original position.
pub(super) fn verify_candidate_index_partition<A>(
    sources: &mut IndexSourceVerification<'_, '_, '_, impl StoreRead + ?Sized, A>,
    partition: IndexPartition,
    verified_candidate: (EditionLocation, &[Claim]),
    checkpoint: &std::cell::RefCell<&mut dyn FnMut() -> Result<(), JournalError>>,
) -> Result<ControlFlow<(), (u64, u64)>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    verify_partition(
        sources.reader,
        sources.tables,
        partition,
        sources.memory,
        || checkpoint.borrow_mut()(),
        |source, check_item| {
            if crate::derived::checked_checkpoint(&mut *checkpoint.borrow_mut())?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if source == verified_candidate.0 {
                return check_item();
            }
            sources.check(source, check_item)
        },
        Some(verified_candidate),
    )
}

fn verify_partition<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    partition: IndexPartition,
    memory: &ScopedMemory<'_, A>,
    mut checkpoint: impl FnMut() -> Result<(), JournalError>,
    mut check_row: impl FnMut(
        EditionLocation,
        &mut dyn FnMut() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<()>, JournalError>,
    verified_candidate: Option<(EditionLocation, &[Claim])>,
) -> Result<ControlFlow<(), (u64, u64)>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let frame_bytes = (size_of::<Option<ReservedIndexKey<'_, '_, A>>>()
        + size_of::<Option<PreparedIndex<'_, '_, A>>>()
        + size_of::<(u64, u64)>()
        + size_of::<Option<(EditionLocation, &[Claim])>>()
        + size_of::<bool>()
        + INDEX_TIMING_SLOTS * size_of::<Option<std::time::Instant>>())
        as u64;
    let _frame = memory
        .reserve(frame_bytes)
        .map_err(Into::<DerivedError>::into)?;
    let table = match partition {
        IndexPartition::Owner => tables.owners()?,
        IndexPartition::Element => tables.elements()?,
    };
    let stable_view = verified_candidate.is_some() && reader.has_stable_read_view();
    let mut previous: Option<ReservedIndexKey<'_, '_, A>> = None;
    let mut count = 0;
    let mut bytes = 0;
    loop {
        let next_started = tracing::enabled!(tracing::Level::TRACE).then(std::time::Instant::now);
        let ControlFlow::Continue(next) = next_prepared(
            reader,
            table,
            previous
                .as_ref()
                .map_or(Bound::Unbounded, |key| Bound::Excluded(key.as_slice())),
            memory,
            |key, value| {
                let checked = checkpoint();
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                checked?;
                Ok(partition.prepare(
                    key,
                    value,
                    memory,
                    verified_candidate.filter(|_| stable_view),
                )?)
            },
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if let Some(started) = next_started {
            tracing::trace!(?partition, elapsed = ?started.elapsed(), "index row lookup completed");
        }
        let Some(row) = next else {
            return Ok(ControlFlow::Continue((count, bytes)));
        };
        drop(previous.take());
        let source_started = tracing::enabled!(tracing::Level::TRACE).then(std::time::Instant::now);
        let checked = check_row(row.source, &mut || {
            if crate::derived::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if let Some(started) = source_started {
                tracing::trace!(?partition, elapsed = ?started.elapsed(), "index source validation completed");
            }
            let claim_started =
                tracing::enabled!(tracing::Level::TRACE).then(std::time::Instant::now);
            let indexed = if row.verified_candidate_row {
                Ok(ControlFlow::Continue(()))
            } else if let Some((_, claims)) =
                verified_candidate.filter(|(source, _)| *source == row.source)
            {
                let checkpoint = std::cell::RefCell::new(&mut checkpoint);
                require_indexed_claim(
                    reader,
                    tables,
                    &row.source,
                    (row.claim.digest(), row.key.encoded_element()),
                    claims,
                    memory,
                    &|| checkpoint.borrow_mut()(),
                )
            } else {
                require_indexed_item(reader, tables, row.source, row.claim.digest(), memory)
                    .map(|_| ControlFlow::Continue(()))
            };
            if crate::derived::projection_entry()?.is_break() || indexed?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if let Some(started) = claim_started {
                tracing::trace!(?partition, elapsed = ?started.elapsed(), "index claim validation completed");
            }
            Ok(ControlFlow::Continue(()))
        });
        if crate::derived::projection_entry()?.is_break() || checked?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        count = add(count, 1)?;
        bytes = add(bytes, row.bytes)?;
        previous = Some(row.key);
    }
}

fn canonical_index_element<A>(
    encoded: &[u8],
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<(), bool>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let checked = memory.reserve(
        (size_of::<Result<ControlFlow<(), bool>, SourceError<A::Error, std::convert::Infallible>>>(
        ) + size_of::<MemoryReservation<'_, '_, A>>()) as u64,
    );
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _checked = checked.map_err(Into::<DerivedError>::into)?;
    is_canonical_stored_element(encoded, memory).map_err(replay_source_failure)
}

#[cfg(test)]
mod tests;
