use std::ops::{Bound, ControlFlow};

use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::ScopedMemory;
use precision_store::{StoreError, StoreRead, TableName};

use super::source_key::EditionSourceKey;
use crate::{DerivedError, JournalError};

/// Visits original source rows without copying values or retaining backend borrows.
///
/// # Errors
/// The first original row, admission, checkpoint or backend refusal.
pub(super) fn visit_source_rows<A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    source: EditionSourceKey<'_>,
    memory: &ScopedMemory<'_, A>,
    visit: impl FnMut(&[u8], &[u8]) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    match visit_source_rows_with_failure(reader, table, source, memory, visit)? {
        ControlFlow::Continue(outcome) => outcome.map(ControlFlow::Continue),
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
    }
}

/// Keeps a visitor-selected failure ahead of any backend failure from the same visit.
pub(super) fn visit_source_rows_with_failure<A, Failure>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    source: EditionSourceKey<'_>,
    memory: &ScopedMemory<'_, A>,
    visit: impl FnMut(&[u8], &[u8]) -> Result<ControlFlow<()>, Failure>,
) -> Result<ControlFlow<(), Result<(), Failure>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(crate::derived::storage::stored_row::row_failure)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = memory
        .reserve(
            (source.key_storage_bytes()
                + size_of::<Result<ControlFlow<()>, Failure>>()
                + size_of_val(&visit)) as u64,
        )
        .map_err(Into::<DerivedError>::into)?;
    source
        .with_key(|prefix| visit_source_range(reader, table, prefix, visit))
        .map_err(Into::into)
}

/// Visits a prefix that remains borrowed under the caller's original admission.
pub(super) fn visit_source_range<Failure>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    prefix: &[u8],
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<ControlFlow<()>, Failure>,
) -> Result<ControlFlow<(), Result<(), Failure>>, StoreError> {
    let mut outcome = Ok(ControlFlow::Continue(()));
    let visited = reader.visit_range(
        table,
        Bound::Included(prefix),
        Bound::Unbounded,
        &mut |key, value| {
            if !key.starts_with(prefix) || !matches!(outcome, Ok(ControlFlow::Continue(()))) {
                return ControlFlow::Break(());
            }
            outcome = visit(key, value);
            if matches!(outcome, Ok(ControlFlow::Continue(()))) {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        },
    );
    match outcome {
        Ok(ControlFlow::Continue(())) => {
            visited?;
            Ok(ControlFlow::Continue(Ok(())))
        }
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(selected) => Ok(ControlFlow::Continue(Err(selected))),
    }
}

#[cfg(test)]
mod tests;
