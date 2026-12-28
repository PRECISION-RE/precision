use std::ops::{Bound, ControlFlow};

use precision_store::{StoreError, VisitOutcome};
use redb::ReadableTable;

use super::byte_table::Bytes;
use super::error_mapping::backend;

#[cfg(test)]
mod tests;

pub(crate) fn visit_in(
    opened: &impl ReadableTable<Bytes, Bytes>,
    key: &[u8],
    visitor: &mut precision_store::EntryVisitor<'_>,
) -> Result<VisitOutcome, StoreError> {
    let Some(value) = opened.get(key).map_err(backend)? else {
        return Ok(VisitOutcome::Absent);
    };
    Ok(completion(visitor(key, value.value())))
}

pub(crate) fn visit_range_in(
    opened: &impl ReadableTable<Bytes, Bytes>,
    start: Bound<&[u8]>,
    end: Bound<&[u8]>,
    visitor: &mut precision_store::EntryVisitor<'_>,
) -> Result<VisitOutcome, StoreError> {
    if empty_range(start, end) {
        return Ok(VisitOutcome::Exhausted);
    }
    for entry in opened.range::<&[u8]>((start, end)).map_err(backend)? {
        let (key, value) = entry.map_err(backend)?;
        if visitor(key.value(), value.value()).is_break() {
            return Ok(VisitOutcome::Stopped);
        }
    }
    Ok(VisitOutcome::Exhausted)
}

pub(crate) fn visit_last_in(
    opened: &impl ReadableTable<Bytes, Bytes>,
    visitor: &mut precision_store::EntryVisitor<'_>,
) -> Result<VisitOutcome, StoreError> {
    let Some((key, value)) = opened.last().map_err(backend)? else {
        return Ok(VisitOutcome::Absent);
    };
    Ok(completion(visitor(key.value(), value.value())))
}

fn completion(flow: ControlFlow<()>) -> VisitOutcome {
    match flow {
        ControlFlow::Continue(()) => VisitOutcome::Exhausted,
        ControlFlow::Break(()) => VisitOutcome::Stopped,
    }
}

pub(crate) fn empty_range(start: Bound<&[u8]>, end: Bound<&[u8]>) -> bool {
    match (start, end) {
        (Bound::Unbounded, _) | (_, Bound::Unbounded) => false,
        (Bound::Included(start), Bound::Included(end)) => start > end,
        (
            Bound::Included(start) | Bound::Excluded(start),
            Bound::Included(end) | Bound::Excluded(end),
        ) => start >= end,
    }
}
