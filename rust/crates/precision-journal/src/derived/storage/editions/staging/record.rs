use std::ops::ControlFlow;

use precision_project_format::{CompareSink, CountSink, EmissionError};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::ScopedMemory;
use precision_store::{ReserveError, StoreWriter, TableName};

use super::super::super::emission::{CanonicalEmissionError, EMISSION_FRAME_BYTES};
use super::super::super::reserved_fill_sink::ReservedFillSink;
use super::row::ImmutableRow;
use super::{ImmutableStageError, ReservedEditionWrite};
use crate::derived::FamilyTables;
use crate::{DerivedError, JournalError};

const RECORD_TIMING_SLOTS: usize = 3;

/// Whether the store already holds exactly the canonical bytes of `row`, `false` when it holds no such row.
///
/// # Errors
/// A stored row with other bytes, and the original emission or store refusal.
fn compare_stored(
    writer: &impl StoreWriter,
    tables: &FamilyTables,
    table: TableName<'_>,
    row: &ImmutableRow<'_>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), bool>, ImmutableStageError> {
    let lookup_started = tracing::enabled!(tracing::Level::TRACE).then(std::time::Instant::now);
    let mut compared = None;
    let visited = writer.visit(table, row.key, &mut |_, stored| {
        let mut sink = CompareSink::new(stored);
        let result = row
            .value
            .emit(&mut sink, checkpoint)
            .and_then(|flow| match flow {
                ControlFlow::Continue(()) => sink
                    .finish()
                    .map(ControlFlow::Continue)
                    .map_err(CanonicalEmissionError::Emission),
                ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            });
        let stopped = !matches!(&result, Ok(ControlFlow::Continue(())));
        compared = Some(result);
        if stopped {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    let matched = match compared {
        Some(Ok(ControlFlow::Continue(()))) => true,
        Some(Ok(ControlFlow::Break(()))) => return Ok(ControlFlow::Break(())),
        Some(Err(CanonicalEmissionError::Emission(EmissionError::Mismatch))) => {
            return Err(ImmutableStageError::Conflict {
                location: Box::new(row.location),
                generation: tables.generation(),
                record: row.record,
            });
        }
        Some(Err(cause)) => return Err(cause.into_journal().into()),
        None => false,
    };
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    visited.map_err(JournalError::from)?;
    if let Some(started) = lookup_started {
        tracing::trace!(elapsed = ?started.elapsed(), compared = matched, "immutable row comparison completed");
    }
    Ok(ControlFlow::Continue(matched))
}

/// Encodes `row` into a reservation of its measured `length`.
fn fill_row(
    writer: &mut impl StoreWriter,
    table: TableName<'_>,
    row: &ImmutableRow<'_>,
    length: u64,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, ImmutableStageError> {
    let fill_started = tracing::enabled!(tracing::Level::TRACE).then(std::time::Instant::now);
    let reserved =
        usize::try_from(length).map_err(|_| ImmutableStageError::RecordLength { length })?;
    let filled = writer.reserve(table, row.key, reserved, |fill| {
        row.value
            .emit(&mut ReservedFillSink::new(fill), checkpoint)
            .map_err(CanonicalEmissionError::into_journal)
    });
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let filled = filled.map_err(|cause| match cause {
        ReserveError::Emitter(cause) => cause,
        ReserveError::Fill(cause) => JournalError::Reservation(ReserveError::Fill(cause)),
        ReserveError::Store(cause) => JournalError::Store(cause),
    })?;
    if filled.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(started) = fill_started {
        tracing::trace!(elapsed = ?started.elapsed(), length, "immutable row encoding completed");
    }
    Ok(ControlFlow::Continue(()))
}

/// Compares an immutable source before any insertion and never replaces its bytes.
pub(super) fn stage_record<'memory, 'resources, A>(
    writer: &mut impl StoreWriter,
    tables: &FamilyTables,
    row: &ImmutableRow<'_>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), ReservedEditionWrite<'memory, 'resources, A>>, ImmutableStageError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let reservation = memory.reserve(size_of::<ReservedEditionWrite<'_, '_, A>>() as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let reservation = reservation
        .map_err(Into::<DerivedError>::into)
        .map_err(JournalError::from)?;
    let frame = memory.reserve(
        (size_of::<ImmutableRow<'_>>()
            + EMISSION_FRAME_BYTES
            + size_of::<Option<Result<ControlFlow<()>, CanonicalEmissionError>>>()
            + size_of::<CompareSink<'_>>()
            + size_of::<CountSink>()
            + size_of::<ReservedFillSink<'_, '_>>()
            + RECORD_TIMING_SLOTS * size_of::<Option<std::time::Instant>>()
            + size_of::<Result<ControlFlow<()>, ReserveError<JournalError>>>()) as u64,
    );
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame
        .map_err(Into::<DerivedError>::into)
        .map_err(JournalError::from)?;
    if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let table = tables
        .table(row.record.role())
        .map_err(JournalError::from)?;
    let ControlFlow::Continue(matched) = compare_stored(writer, tables, table, row, checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if matched {
        return Ok(ControlFlow::Continue(ReservedEditionWrite {
            inserted_length: None,
            _reservation: reservation,
        }));
    }
    let count_started = tracing::enabled!(tracing::Level::TRACE).then(std::time::Instant::now);
    let mut count = CountSink::default();
    let measured = row
        .value
        .emit(&mut count, checkpoint)
        .map_err(CanonicalEmissionError::into_journal)?;
    if measured.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let length = count.count();
    if let Some(started) = count_started {
        tracing::trace!(elapsed = ?started.elapsed(), length, "immutable row measurement completed");
    }
    let staging = memory.reserve(length);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _staging = staging
        .map_err(Into::<DerivedError>::into)
        .map_err(JournalError::from)?;
    if fill_row(writer, table, row, length, checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(ReservedEditionWrite {
        inserted_length: Some(length),
        _reservation: reservation,
    }))
}

#[cfg(test)]
mod tests;
