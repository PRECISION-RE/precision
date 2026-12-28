use std::ops::{Bound, ControlFlow};

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_store::{
    PrefixSuccessorQuery, SnapshotRange, SnapshotRanges, SnapshotRowShape, StoreError, StoreRead,
    TableName, VisitOutcome,
};

use super::keys::{NAMESPACE_KEY_LEN, prefix_end_in_place};
use super::raw_resume_key::{INLINE_BYTES, RawResumeKey, RawResumeKeyReadFailure};
use crate::derived::{
    checked_checkpoint, isolation_buffer::grow_projection_checked, projection_entry,
};
use crate::{DerivedError, JournalError};

/// A prepared row can be delivered or an opaque prefix can be passed without retaining its contents.
pub(super) enum PreparedRow<T> {
    Deliver(T),
    /// Checks a prefix through the consumer, then resumes inclusively at that prefix.
    VisitPrefix {
        length: usize,
        value: T,
    },
    SkipPrefix(usize),
    /// Leaves a row whose shape already determines its disposition inside the native scan.
    SkipRow,
}

pub(super) type PreparedAttempt<T, E = JournalError> = (
    Result<VisitOutcome, StoreError>,
    Option<Result<ControlFlow<(), T>, E>>,
);
type ReservedPreparedAttempt<'memory, 'resources, A, T, E> = (
    MemoryReservation<'memory, 'resources, A>,
    PreparedAttempt<T, E>,
);
type PreparedNext<'memory, 'resources, A, T, E> =
    Result<ControlFlow<(), ReservedPreparedAttempt<'memory, 'resources, A, T, E>>, JournalError>;

/// The prepared reply only contains a disposition that can leave the native scan.
enum PreparedDelivery<T> {
    Deliver { value: T, revisit: bool },
    SkipPrefix,
}

type RangeOpen<'snapshot> = Result<Option<Box<dyn SnapshotRange + 'snapshot>>, StoreError>;
type RangeStep<'row> = Result<Option<SnapshotRowShape<'row>>, StoreError>;

const fn prepared_cursor_bytes<K, T>() -> u64 {
    (size_of::<Option<(K, usize)>>() + size_of::<PreparedDelivery<T>>() + size_of::<[bool; 2]>())
        as u64
}

pub(super) fn with_prefix<T, const N: usize>(
    prefix: &[u8; N],
    consume: impl FnOnce((Bound<&[u8]>, Bound<&[u8]>)) -> T,
) -> T {
    let mut upper = *prefix;
    let end = prefix_end_in_place(&mut upper).map_or(Bound::Unbounded, Bound::Excluded);
    consume((Bound::Included(prefix), end))
}

/// Visits original row shapes while a stable snapshot permits nested reads.
pub(super) fn visit_snapshot_shapes<A>(
    ranges: &dyn SnapshotRanges,
    table: TableName<'_>,
    prefix: Option<&[u8; NAMESPACE_KEY_LEN]>,
    group_prefix_len: usize,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    consume: impl FnMut(SnapshotRowShape<'_>) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    visit_snapshot_selected(
        ranges,
        table,
        prefix,
        memory,
        checkpoint,
        &SnapshotRow(group_prefix_len),
        consume,
    )
}

/// Visits the original key and group marker after retiring the value length.
pub(super) fn visit_snapshot_keys<A>(
    ranges: &dyn SnapshotRanges,
    table: TableName<'_>,
    prefix: Option<&[u8; NAMESPACE_KEY_LEN]>,
    group_prefix_len: usize,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    consume: impl FnMut((&[u8], bool)) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    visit_snapshot_selected(
        ranges,
        table,
        prefix,
        memory,
        checkpoint,
        &SnapshotKey(group_prefix_len),
        consume,
    )
}

/// Delivers the verified physical key after retiring its raw step result.
pub(super) fn visit_snapshot_fixed_keys<const KEY: usize, A>(
    ranges: &dyn SnapshotRanges,
    table: TableName<'_>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    invalid: impl Fn(usize) -> JournalError,
    consume: impl FnMut(&[u8; KEY]) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    visit_snapshot_selected(
        ranges,
        table,
        None,
        memory,
        checkpoint,
        &FixedSnapshotKey::<KEY, _>(invalid),
        consume,
    )
}

trait SnapshotSelection {
    type Step<'row>;
    type Row<'row>;
    fn compact(_: &dyn SnapshotRange) -> bool {
        false
    }
    fn next<'row>(
        &self,
        range: &'row mut dyn SnapshotRange,
    ) -> Result<Option<Self::Step<'row>>, StoreError>;
    fn selected<'row>(&self, row: Self::Step<'row>) -> Result<Self::Row<'row>, usize>;
    fn invalid_length(&self, _length: usize) -> JournalError {
        DerivedError::NonCanonical.into()
    }
}

struct SnapshotRow(usize);
impl SnapshotSelection for SnapshotRow {
    type Step<'row> = SnapshotRowShape<'row>;
    type Row<'row> = SnapshotRowShape<'row>;

    fn next<'row>(
        &self,
        range: &'row mut dyn SnapshotRange,
    ) -> Result<Option<Self::Row<'row>>, StoreError> {
        range.next_shape(self.0)
    }

    fn selected<'row>(&self, row: Self::Step<'row>) -> Result<Self::Row<'row>, usize> {
        Ok(row)
    }
}

struct SnapshotKey(usize);
impl SnapshotSelection for SnapshotKey {
    type Step<'row> = (&'row [u8], bool);
    type Row<'row> = (&'row [u8], bool);

    fn compact(range: &dyn SnapshotRange) -> bool {
        range.has_compact_grouped_keys()
    }

    fn next<'row>(
        &self,
        range: &'row mut dyn SnapshotRange,
    ) -> Result<Option<Self::Row<'row>>, StoreError> {
        range.next_grouped_key(self.0)
    }

    fn selected<'row>(&self, row: Self::Step<'row>) -> Result<Self::Row<'row>, usize> {
        Ok(row)
    }
}

struct FixedSnapshotKey<const KEY: usize, Invalid>(Invalid);

impl<const KEY: usize, Invalid: Fn(usize) -> JournalError> SnapshotSelection
    for FixedSnapshotKey<KEY, Invalid>
{
    type Step<'row> = &'row [u8];
    type Row<'row> = &'row [u8; KEY];

    fn compact(range: &dyn SnapshotRange) -> bool {
        range.has_compact_grouped_keys()
    }

    fn next<'row>(
        &self,
        range: &'row mut dyn SnapshotRange,
    ) -> Result<Option<Self::Step<'row>>, StoreError> {
        range.next_key()
    }

    fn selected<'row>(&self, row: Self::Step<'row>) -> Result<Self::Row<'row>, usize> {
        row.try_into().map_err(|_| row.len())
    }

    fn invalid_length(&self, length: usize) -> JournalError {
        (self.0)(length)
    }
}

fn visit_snapshot_selected<A, Selection>(
    ranges: &dyn SnapshotRanges,
    table: TableName<'_>,
    prefix: Option<&[u8; NAMESPACE_KEY_LEN]>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    selection: &Selection,
    mut consume: impl for<'row> FnMut(Selection::Row<'row>) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Selection: SnapshotSelection,
{
    if checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bound_bytes = if prefix.is_some() {
        NAMESPACE_KEY_LEN
    } else {
        0
    };
    let opening = (size_of::<RangeOpen<'_>>() + bound_bytes) as u64;
    let cursor = size_of::<Box<dyn SnapshotRange>>();
    let full_delivery = (cursor + size_of::<SnapshotRowShape<'_>>()) as u64;
    let full_step = (cursor + size_of::<RangeStep<'_>>()) as u64;
    let selected_step = (cursor
        + size_of::<Result<Option<Selection::Step<'_>>, StoreError>>()
            .max(size_of::<Result<Selection::Row<'_>, usize>>())) as u64;
    let capacity = opening.max(full_step).max(selected_step);
    let frame = memory.reserve(capacity);
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(Into::<DerivedError>::into)?;
    let opened = match prefix {
        Some(prefix) => with_prefix(prefix, |(start, end)| {
            ranges.range_shapes(table, start, end)
        }),
        None => ranges.range_shapes(table, Bound::Unbounded, Bound::Unbounded),
    };
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let Some(mut range) = opened? else {
        return Ok(ControlFlow::Continue(()));
    };
    let stepping = if Selection::compact(range.as_ref()) {
        selected_step
    } else {
        full_step.max(selected_step)
    };
    // Keep the old provider cadence even when the compact step and delivery
    // have the same footprint.
    let has_resumption = full_step > full_delivery;
    let delivery = if has_resumption {
        (cursor + size_of::<Selection::Row<'_>>()) as u64
    } else {
        stepping
    };
    let released = frame.shrink(capacity - stepping);
    debug_assert!(released);
    loop {
        let next = selection.next(range.as_mut());
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let Some(row) = next? else {
            return Ok(ControlFlow::Continue(()));
        };
        let row = match selection.selected(row) {
            Ok(row) => row,
            Err(length) => return Err(selection.invalid_length(length)),
        };
        let inactive = stepping - delivery;
        let released = frame.shrink(inactive);
        debug_assert!(released);
        if consume(row)?.is_break() || checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if has_resumption {
            let readmission = frame.grow(inactive);
            if projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            readmission.map_err(Into::<DerivedError>::into)?;
        }
    }
}

/// Retains only the preceding raw key and the next one, including their actual overflow capacity.
pub(super) fn visit_raw_shapes<T, Stopped, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    prepare: impl FnMut(&[u8], usize) -> Result<PreparedRow<T>, JournalError>,
    consume: impl FnMut(&[u8], T) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut prepare = prepare;
    visit_raw_range::<INLINE_BYTES, _, _, _>(
        reader,
        table,
        (Bound::Unbounded, Bound::Unbounded),
        memory,
        checkpoint,
        |key, value| prepare(key, value.len()),
        consume,
    )
}

/// Decodes borrowed values and resumes at the exact raw key, including noncanonical keys.
pub(super) fn visit_raw_prefix<const N: usize, const INLINE: usize, T, Stopped, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    prefix: &[u8; N],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    prepare: impl FnMut(&[u8], &[u8]) -> Result<PreparedRow<T>, JournalError>,
    consume: impl FnMut(&[u8], T) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    with_prefix(prefix, |range| {
        visit_raw_range::<INLINE, _, _, _>(
            reader, table, range, memory, checkpoint, prepare, consume,
        )
    })
}

struct PrefixShapeRow<Key> {
    key: Key,
    key_length: usize,
    value_length: usize,
}

impl<Key: AsRef<[u8]>> PrefixShapeRow<Key> {
    fn key(&self) -> Option<&[u8]> {
        self.key.as_ref().get(..self.key_length)
    }
}

type PrefixShapeReply<Key, Admission> =
    Result<ControlFlow<(), Option<PrefixShapeRow<Key>>>, RawResumeKeyReadFailure<Admission>>;

struct PrefixShapeCursor<'memory, 'resources, A: ResourceAdmission + ?Sized, const INLINE: usize> {
    memory: &'memory ScopedMemory<'resources, A>,
    reply: PrefixShapeReply<RawResumeKey<'memory, 'resources, A, INLINE>, A::Error>,
    received: bool,
}

impl<A, const INLINE: usize> PrefixSuccessorQuery for PrefixShapeCursor<'_, '_, A, INLINE>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    fn previous_key(&self) -> Option<&[u8]> {
        match &self.reply {
            Ok(ControlFlow::Continue(Some(row))) => row.key(),
            _ => None,
        }
    }

    fn found(&mut self, key: &[u8], value: &[u8]) {
        if self.received {
            return;
        }
        self.received = true;
        // The seek has finished. Release the previous backing before any
        // new copy, and keep the original outcome until the backend returns.
        self.reply = Ok(ControlFlow::Continue(None));
        self.reply = (|| {
            if precision_wire_model::projection_checkpoint()
                .map_err(RawResumeKeyReadFailure::Projection)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let key_length = key.len();
            let value_length = value.len();
            Ok(
                RawResumeKey::read_original(key, self.memory)?.map_continue(|key| {
                    Some(PrefixShapeRow {
                        key,
                        key_length,
                        value_length,
                    })
                }),
            )
        })();
    }
}

/// Walks shapes using one admitted resume/result slot under the original checkpoint.
pub(super) fn visit_prefix_shapes<const INLINE: usize, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    prefix: &[u8; NAMESPACE_KEY_LEN],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut consume: impl FnMut(&[u8], usize) -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    debug_assert!(memory.admission().live_memory_admission_is_passive());
    if checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = size_of::<PrefixShapeCursor<'_, '_, A, INLINE>>()
        + size_of::<Option<Result<VisitOutcome, StoreError>>>();
    let frame = memory.reserve(bytes as u64);
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(Into::<DerivedError>::into)?;
    let mut cursor = PrefixShapeCursor::<A, INLINE> {
        memory,
        reply: Ok(ControlFlow::Continue(None)),
        received: false,
    };
    loop {
        let visited = reader.visit_prefix_successor(table, prefix, &mut cursor);
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let visited = visited.ok_or(DerivedError::UnreportedSourceInspection)??;
        if !cursor.received {
            return if visited == VisitOutcome::Stopped {
                Err(DerivedError::UnreportedSourceInspection.into())
            } else {
                Ok(ControlFlow::Continue(()))
            };
        }
        let row = std::mem::replace(&mut cursor.reply, Ok(ControlFlow::Continue(None)))
            .map_err(DerivedError::from)?;
        let ControlFlow::Continue(Some(row)) = row else {
            return Ok(ControlFlow::Break(()));
        };
        let key = row.key().ok_or(DerivedError::NonCanonical)?;
        consume(key, row.value_length)?;
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        cursor.reply = Ok(ControlFlow::Continue(Some(row)));
        cursor.received = false;
    }
}

fn visit_raw_range<const INLINE: usize, T, Stopped, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    range: (Bound<&[u8]>, Bound<&[u8]>),
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    prepare: impl FnMut(&[u8], &[u8]) -> Result<PreparedRow<T>, JournalError>,
    consume: impl FnMut(&[u8], T) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    walk_range(
        reader,
        table,
        range,
        memory,
        checkpoint,
        (prepare, |key: &[u8]| {
            RawResumeKey::<A, INLINE>::read(key, memory)
        }),
        consume,
    )
}

/// Prepares one owned result while its row is borrowed, then releases the backend guard.
///
/// # Errors
/// Original construction, admission or backend refusal.
pub(super) fn next_prepared<T, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    after: Bound<&[u8]>,
    memory: &ScopedMemory<'_, A>,
    mut prepare: impl FnMut(&[u8], &[u8]) -> Result<ControlFlow<(), T>, JournalError>,
) -> Result<ControlFlow<(), Option<T>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let ControlFlow::Continue((_frame, (visited, next))) = prepare_next(
        reader,
        table,
        (after, Bound::Unbounded),
        memory,
        0,
        |key, value| Ok::<_, JournalError>(prepare(key, value)?.map_continue(Some)),
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    match next {
        Some(Err(error)) => Err(error),
        Some(Ok(ControlFlow::Break(()))) => Ok(ControlFlow::Break(())),
        Some(Ok(ControlFlow::Continue(value))) => {
            visited?;
            Ok(ControlFlow::Continue(Some(value)))
        }
        None => {
            visited?;
            Ok(ControlFlow::Continue(None))
        }
    }
}

/// Delivers an ordered range one prepared row at a time, outside the backend guard.
///
/// A delivered row resumes at its exact exclusive key. An opaque group resumes at its next prefix. The checkpoint
/// and the consumer run outside the guard. A consumer stop visits no later range, and a current native failure
/// precedes delivery of any prepared row from that call.
pub(super) fn visit_prepared_range<const KEY: usize, T, Stopped, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    range: (Bound<&[u8]>, Bound<&[u8]>),
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    prepare: impl FnMut(&[u8], &[u8]) -> Result<PreparedRow<T>, JournalError>,
    mut consume: impl FnMut(T) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    walk_range(
        reader,
        table,
        range,
        memory,
        checkpoint,
        (prepare, |key: &[u8]| {
            let mut resume = [0; KEY];
            let exact = resume
                .get_mut(..key.len())
                .ok_or(DerivedError::NonCanonical)?;
            exact.copy_from_slice(key);
            Ok(ControlFlow::Continue(resume))
        }),
        |_, value| consume(value),
    )
}

fn walk_range<K, T, Stopped, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    range: (Bound<&[u8]>, Bound<&[u8]>),
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    (mut prepare, mut retain): (
        impl FnMut(&[u8], &[u8]) -> Result<PreparedRow<T>, JournalError>,
        impl FnMut(&[u8]) -> Result<ControlFlow<(), K>, JournalError>,
    ),
    mut consume: impl FnMut(&[u8], T) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<Stopped>>, JournalError>
where
    K: AsRef<[u8]> + AsMut<[u8]>,
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let delivered_bytes = prepared_cursor_bytes::<K, T>();
    let prepared_bytes = size_of::<PreparedDelivery<T>>() as u64;
    let resume_bytes = size_of::<(K, usize)>() as u64;
    let empty_bytes = delivered_bytes - resume_bytes - prepared_bytes;
    let cursor = memory.reserve(empty_bytes);
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut cursor = cursor.map_err(Into::<DerivedError>::into)?;
    let mut previous: Option<(K, usize)> = None;
    let mut inclusive = false;
    loop {
        if previous.is_some() && checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let start = resume_bound(previous.as_ref(), inclusive, range.0)?;
        let mut skipped = false;
        let ControlFlow::Continue((mut attempt, (visited, next))) =
            prepare_next(reader, table, (start, range.1), memory, 0, |key, value| {
                let (retained, delivery) = match prepare(key, value)? {
                    PreparedRow::Deliver(value) => (
                        key,
                        PreparedDelivery::Deliver {
                            value,
                            revisit: false,
                        },
                    ),
                    PreparedRow::VisitPrefix { length, value } => (
                        key.get(..length).ok_or(DerivedError::NonCanonical)?,
                        PreparedDelivery::Deliver {
                            value,
                            revisit: true,
                        },
                    ),
                    PreparedRow::SkipPrefix(length) => (
                        key.get(..length).ok_or(DerivedError::NonCanonical)?,
                        PreparedDelivery::SkipPrefix,
                    ),
                    PreparedRow::SkipRow => {
                        skipped = true;
                        return Ok(projection_entry()?.map_continue(|()| None));
                    }
                };
                Ok::<_, JournalError>(
                    retain(retained)?
                        .map_continue(|resume| Some(((resume, retained.len()), delivery))),
                )
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        visited?;
        if skipped && checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let Some(next) = next else {
            return Ok(ControlFlow::Continue(ControlFlow::Continue(())));
        };
        let ControlFlow::Continue(((mut resume, length), prepared)) = next? else {
            return Ok(ControlFlow::Break(()));
        };
        // The old bound and the newly prepared key coexist until the backend
        // returns. The prepared key then carries its own admission forward.
        drop(previous.take());
        drop(cursor);
        let extra = delivered_bytes.saturating_sub(attempt.retained_bytes());
        if extra != 0 && grow_projection_checked(&mut attempt, extra)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let retired = attempt.shrink(attempt.retained_bytes() - delivered_bytes);
        debug_assert!(retired);
        cursor = attempt;
        match prepared {
            PreparedDelivery::Deliver { value, revisit } => {
                let key = resume
                    .as_ref()
                    .get(..length)
                    .ok_or(DerivedError::NonCanonical)?;
                if let ControlFlow::Break(stopped) = consume(key, value)? {
                    return Ok(ControlFlow::Continue(ControlFlow::Break(stopped)));
                }
                previous = Some((resume, length));
                inclusive = revisit;
            }
            PreparedDelivery::SkipPrefix => {
                let Some(end) = advance_prefix(resume.as_mut(), length, range.1)? else {
                    return Ok(ControlFlow::Continue(ControlFlow::Continue(())));
                };
                previous = Some((resume, end));
                inclusive = true;
            }
        }
        let retired = cursor.shrink(prepared_bytes);
        debug_assert!(retired);
    }
}

fn resume_bound<'a, K: AsRef<[u8]>>(
    previous: Option<&'a (K, usize)>,
    inclusive: bool,
    initial: Bound<&'a [u8]>,
) -> Result<Bound<&'a [u8]>, DerivedError> {
    Ok(if let Some((key, length)) = previous {
        let key = key
            .as_ref()
            .get(..*length)
            .ok_or(DerivedError::NonCanonical)?;
        if inclusive {
            Bound::Included(key)
        } else {
            Bound::Excluded(key)
        }
    } else {
        initial
    })
}

fn advance_prefix(
    resume: &mut [u8],
    length: usize,
    upper_bound: Bound<&[u8]>,
) -> Result<Option<usize>, DerivedError> {
    let prefix = resume.get_mut(..length).ok_or(DerivedError::NonCanonical)?;
    let Some(next) = prefix_end_in_place(prefix) else {
        return Ok(None);
    };
    let exhausted = match upper_bound {
        Bound::Included(upper) => next > upper,
        Bound::Excluded(upper) => next >= upper,
        Bound::Unbounded => false,
    };
    if exhausted {
        return Ok(None);
    }
    Ok(Some(next.len()))
}

pub(super) fn prepare_next<'memory, 'resources, T, A, E>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    range: (Bound<&[u8]>, Bound<&[u8]>),
    memory: &'memory ScopedMemory<'resources, A>,
    admitted_payload_bytes: usize,
    mut prepare: impl FnMut(&[u8], &[u8]) -> Result<ControlFlow<(), Option<T>>, E>,
) -> PreparedNext<'memory, 'resources, A, T, E>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let bytes = size_of::<PreparedAttempt<T, E>>() - admitted_payload_bytes;
    let frame = memory.reserve(bytes as u64);
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(Into::<DerivedError>::into)?;
    let mut next = None;
    let visited = reader.visit_range(table, range.0, range.1, &mut |key, value| {
        next = Some(match prepare(key, value) {
            Ok(ControlFlow::Continue(None)) => return ControlFlow::Continue(()),
            Ok(ControlFlow::Continue(Some(prepared))) => Ok(ControlFlow::Continue(prepared)),
            Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
            Err(source) => Err(source),
        });
        ControlFlow::Break(())
    });
    Ok(ControlFlow::Continue((frame, (visited, next))))
}

#[cfg(test)]
mod tests;

enum FixedKey<const KEY: usize, const PREFIX: usize> {
    Exact([u8; KEY]),
    Prefix { bytes: [u8; PREFIX], width: usize },
}

const FIXED_KEY_TAIL_FRAME: u64 =
    (size_of::<[bool; 2]>() + size_of::<Result<VisitOutcome, StoreError>>()) as u64;

/// Visits exact keys outside their native guard, skipping opaque prefixes when requested.
/// An invalid key keeps its raw length until the caller builds the typed cause.
pub(super) fn visit_fixed_keys<const KEY: usize, const PREFIX: usize, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut skip: impl FnMut(&[u8; PREFIX]) -> bool,
    invalid: impl Fn(usize) -> JournalError,
    mut consume: impl FnMut(&[u8; KEY]) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let cursor = memory.reserve(size_of::<Option<FixedKey<KEY, PREFIX>>>() as u64);
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut cursor = cursor.map_err(Into::<DerivedError>::into)?;
    let mut previous: Option<FixedKey<KEY, PREFIX>> = None;
    loop {
        if previous.is_some() && checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let start = match &previous {
            None => Bound::Unbounded,
            Some(FixedKey::Exact(key)) => Bound::Excluded(&key[..]),
            Some(FixedKey::Prefix { bytes, width }) => {
                Bound::Included(bytes.get(..*width).ok_or(DerivedError::NonCanonical)?)
            }
        };
        if previous.is_some() && reader.has_stable_read_view() {
            if crate::derived::isolation_buffer::grow_projection_checked(
                &mut cursor,
                FIXED_KEY_TAIL_FRAME,
            )?
            .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let mut has_next = false;
            let tail_read = reader
                .visit_last(table, &mut |key, _| {
                    has_next = match start {
                        Bound::Unbounded => true,
                        Bound::Included(lower) => key >= lower,
                        Bound::Excluded(lower) => key > lower,
                    };
                    ControlFlow::Break(())
                })
                .is_ok();
            let exhausted = tail_read && !has_next;
            let retired = cursor.shrink(FIXED_KEY_TAIL_FRAME);
            debug_assert!(retired);
            if projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            // A failed tail read leaves the ordinary range visit authoritative.
            if exhausted {
                return Ok(ControlFlow::Continue(()));
            }
        }
        let ControlFlow::Continue((attempt, (visited, next))) = prepare_next(
            reader,
            table,
            (start, Bound::Unbounded),
            memory,
            0,
            |key, _| {
                let prefix = key.first_chunk::<PREFIX>().ok_or(key.len())?;
                let selected = if skip(prefix) {
                    FixedKey::Prefix {
                        bytes: *prefix,
                        width: PREFIX,
                    }
                } else {
                    let exact = <&[u8; KEY]>::try_from(key).map_err(|_| key.len())?;
                    FixedKey::Exact(*exact)
                };
                Ok(ControlFlow::Continue(Some(selected)))
            },
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        visited?;
        let Some(next) = next else {
            return Ok(ControlFlow::Continue(()));
        };
        let ControlFlow::Continue(mut next) = next.map_err(&invalid)? else {
            return Ok(ControlFlow::Break(()));
        };
        let _ = previous.take();
        drop(attempt);
        if let FixedKey::Prefix { bytes, width } = &mut next {
            let Some(next) = prefix_end_in_place(bytes) else {
                return Ok(ControlFlow::Continue(()));
            };
            *width = next.len();
        }
        let accepted = previous.insert(next);
        if let FixedKey::Exact(key) = accepted
            && consume(key)?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
    }
}
