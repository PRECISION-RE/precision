use std::{
    cell::Cell,
    convert::Infallible,
    ops::{Bound, ControlFlow},
};

use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{PrefixSuccessorQuery, StoreError, StoreRead, TableName, VisitOutcome};

use super::assessment::NamespaceCensus;
use super::request::{scoped, scoped_fields};
use crate::derived::FamilyTables;
use crate::derived::accounting::{add, row_shape_bytes};
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::derived::storage::editions::control::NamespaceControl;
use crate::derived::storage::editions::identity::EditionIdentity;
use crate::derived::storage::editions::item_inventory::{InventoryState, can_replay_inventory};
use crate::derived::storage::editions::item_key::{
    EditionItemKey, EditionItemKeyError, EditionItemShapeError, MAX_ITEM_KEY_BYTES,
};
use crate::derived::storage::editions::item_partition::{
    RecordedInventory, verify_recorded_item_source, verify_unowned_item_source,
};
use crate::derived::storage::editions::location::{EDITION_KEY_BYTES, EditionLocation};
use crate::derived::storage::editions::ownership::{
    read_original_owned_measures_at_key, read_owned_measures_at_key, unowned,
};
use crate::derived::storage::editions::resolve::{
    measure_original_production, with_rechecked_original_production,
};
use crate::derived::storage::keys::NAMESPACE_KEY_LEN;
use crate::derived::storage::namespace_measures::{
    NamespaceMetadataMeasures, ProductionDigest, ReservedNamespaceMeasures,
};
use crate::derived::storage::prepared_range::{
    PreparedAttempt, PreparedRow, prepare_next, visit_prefix_shapes, visit_raw_prefix,
    visit_snapshot_keys, visit_snapshot_shapes, with_prefix,
};
use crate::derived::storage::stored_row::row_failure;
use crate::derived::storage::{AccountedRows, RowKind, UnverifiedOperation};
use crate::service::CheckpointSource;
use crate::{DerivedError, JournalError, OpeningCheckpoint};

enum CensusItemKeyError {
    Namespace,
    Shape(EditionItemShapeError),
}

pub(super) type VerifiedEditions<'memory, 'resources, A> = (
    [Option<EditionIdentity>; 2],
    MemoryReservation<'memory, 'resources, A>,
);

impl CensusItemKeyError {
    fn with_namespace(self, namespace: NamespaceId) -> JournalError {
        match self {
            Self::Namespace => DerivedError::RowKeyMismatch { namespace }.into(),
            Self::Shape(source) => row_failure(EditionItemKeyError::from(source)).into(),
        }
    }
}

fn census_item_kind(
    key: &[u8],
    namespace: &[u8; NAMESPACE_KEY_LEN],
) -> Result<RowKind, CensusItemKeyError> {
    if key.len() < EDITION_KEY_BYTES || !key.starts_with(namespace) {
        return Err(CensusItemKeyError::Namespace);
    }
    EditionItemKey::shape_after_source(key).map_err(CensusItemKeyError::Shape)
}

/// Exact original namespace-prefix rows, retaining unknown ownership as a scoped refusal.
pub(super) fn assess_rows<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace: &NamespaceId,
    memory: &'memory ScopedMemory<'resources, A>,
    verified: VerifiedEditions<'_, '_, A>,
    (mut census, mut census_frame): (
        NamespaceCensus<'_, '_, '_, '_, '_, A>,
        MemoryReservation<'memory, 'resources, A>,
    ),
    opening: &OpeningCheckpoint<'_>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let namespace_key = namespace.identity_ref().digest();
    let items = tables.items()?;
    let ranges = reader.snapshot_ranges();
    {
        let mut verified = verified;
        let walked = if let Some(ranges) = ranges {
            visit_snapshot_keys(
                ranges,
                items,
                Some(namespace_key),
                EDITION_KEY_BYTES,
                memory,
                &|| opening.check(),
                |(key, continued_group)| {
                    let kind = census_item_kind(key, namespace_key)
                        .map_err(|cause| cause.with_namespace(*namespace))?;
                    if !continued_group
                        && assess_census_source(
                            reader,
                            tables,
                            (namespace, key),
                            memory,
                            &mut census,
                            &mut verified,
                            opening,
                        )?
                        .is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                    census.count_item(kind)?;
                    Ok(ControlFlow::Continue(()))
                },
            )
        } else if memory.admission().live_memory_admission_is_passive() {
            let ControlFlow::Continue(mut original) = count_raw_item_keys::<A, true, true>(
                reader,
                (tables, items, namespace),
                memory,
                Some(census_frame),
                (&mut census, &mut verified),
                opening,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            // The raw cursor and its reply have retired. The admitted
            // census survives into metadata counting.
            let census_bytes = size_of::<NamespaceCensus<'_, '_, '_, '_, '_, A>>() as u64;
            let released = original.shrink(original.retained_bytes() - census_bytes);
            debug_assert!(released);
            census_frame = original;
            Ok(ControlFlow::Continue(()))
        } else {
            count_raw_item_keys::<A, false, false>(
                reader,
                (tables, items, namespace),
                memory,
                None,
                (&mut census, &mut verified),
                opening,
            )
            .map(|flow| flow.map_continue(drop))
        };
        if walked?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    // Metadata only updates the raw count. The borrowed assessment is no
    // longer part of the scan, while its stored outcomes remain admitted.
    let NamespaceCensus { rows, outcomes: _ } = census;
    let metadata_bytes = size_of::<Option<&mut AccountedRows>>();
    let retired = census_frame
        .shrink((size_of::<NamespaceCensus<'_, '_, '_, '_, '_, A>>() - metadata_bytes) as u64);
    debug_assert!(retired);
    count_metadata_rows(reader, tables, namespace_key, memory, opening, ranges, rows)
}

fn count_metadata_rows<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    namespace_key: &[u8; NAMESPACE_KEY_LEN],
    memory: &ScopedMemory<'_, A>,
    opening: &OpeningCheckpoint<'_>,
    ranges: Option<&dyn precision_store::SnapshotRanges>,
    mut rows: Option<&mut AccountedRows>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut count_metadata = move |key: &[u8], length: usize| -> Result<(), JournalError> {
        let bytes = row_shape_bytes(key, length);
        if let Some(rows) = &mut rows {
            rows.metadata_bytes = add(rows.metadata_bytes, bytes)?;
        }
        Ok(())
    };
    let checkpoint = &|| opening.check();
    if let Some(ranges) = ranges {
        return visit_snapshot_shapes(
            ranges,
            tables.namespaces()?,
            Some(namespace_key),
            0,
            memory,
            checkpoint,
            |row| {
                count_metadata(row.key, row.value_len)?;
                Ok(ControlFlow::Continue(()))
            },
        );
    }
    if memory.admission().live_memory_admission_is_passive() && reader.supports_prefix_successors()
    {
        return visit_prefix_shapes::<EDITION_KEY_BYTES, A>(
            reader,
            tables.namespaces()?,
            namespace_key,
            memory,
            checkpoint,
            count_metadata,
        );
    }
    // The namespace table's control and production keys fit this width.
    // Unrecognized longer keys still use the exact raw resume backing.
    let outcome =
        visit_raw_prefix::<NAMESPACE_KEY_LEN, EDITION_KEY_BYTES, _, std::convert::Infallible, _>(
            reader,
            tables.namespaces()?,
            namespace_key,
            memory,
            checkpoint,
            |_, value| Ok(PreparedRow::Deliver(value.len())),
            |key, length| {
                count_metadata(key, length)?;
                Ok(ControlFlow::Continue(()))
            },
        )?;
    if outcome.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(()))
}

fn assess_census_source<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, key): (&NamespaceId, &[u8]),
    memory: &ScopedMemory<'_, A>,
    census: &mut NamespaceCensus<'_, '_, '_, '_, '_, A>,
    verified: &mut VerifiedEditions<'_, '_, A>,
    opening: &OpeningCheckpoint<'_>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let original = key
        .first_chunk()
        .ok_or(DerivedError::UnreportedSourceInspection)?;
    let (_, edition) = EditionLocation::key_digests(original).map_err(row_failure)?;
    if retire_verified_editions(verified, edition) {
        return Ok(ControlFlow::Continue(()));
    }
    assess_item_source(
        reader,
        tables,
        (namespace, original),
        memory,
        census,
        opening,
    )
}

fn retire_verified_editions<A: ResourceAdmission + ?Sized>(
    verified: &mut VerifiedEditions<'_, '_, A>,
    edition: &[u8; NAMESPACE_KEY_LEN],
) -> bool {
    let (editions, keys) = verified;
    let mut already_verified = false;
    // This is a new, ordered group. The earlier keys cannot be used again.
    for saved in editions {
        if let Some(known) = saved
            && known.digest() <= edition
        {
            already_verified |= known.digest() == edition;
            *saved = None;
            let retired = keys.shrink(size_of::<EditionIdentity>() as u64);
            debug_assert!(retired);
        }
    }
    already_verified
}

enum CensusScanError<Admission> {
    Key(CensusItemKeyError),
    Admission(Admission),
    Projection(precision_wire_model::ProjectionError),
}

const ITEM_TAIL_BYTES: usize = MAX_ITEM_KEY_BYTES - NAMESPACE_KEY_LEN;
type ItemKeyTail = [u8; ITEM_TAIL_BYTES];

/// One native resume bound, with the original namespace adjacent to the
/// selected suffix. The two arrays move into this owner without a second copy.
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable)]
struct RawItemKey {
    namespace: [u8; NAMESPACE_KEY_LEN],
    tail: ItemKeyTail,
}

impl RawItemKey {
    fn for_kind(&self, kind: RowKind) -> Result<&[u8], JournalError> {
        use zerocopy::IntoBytes;

        let length = EDITION_KEY_BYTES + size_of::<u8>() + kind.item_width();
        self.as_bytes()
            .get(..length)
            .ok_or_else(|| DerivedError::UnreportedSourceInspection.into())
    }
}

trait CensusKeyBytes: Sized {
    fn empty() -> Self;
    fn copy_original(&mut self, key: &[u8]) -> Option<()>;
}

impl CensusKeyBytes for ItemKeyTail {
    fn empty() -> Self {
        [0; ITEM_TAIL_BYTES]
    }

    fn copy_original(&mut self, key: &[u8]) -> Option<()> {
        let tail = key.get(NAMESPACE_KEY_LEN..)?;
        self.get_mut(..tail.len())?.copy_from_slice(tail);
        Some(())
    }
}

impl CensusKeyBytes for RawItemKey {
    fn empty() -> Self {
        Self {
            namespace: [0; NAMESPACE_KEY_LEN],
            tail: ItemKeyTail::empty(),
        }
    }

    fn copy_original(&mut self, key: &[u8]) -> Option<()> {
        self.namespace = *key.first_chunk()?;
        self.tail.copy_original(key)
    }
}

type CensusKey<Key> = (Key, RowKind);
type CensusKeyReply<Key> = Result<ControlFlow<(), Option<CensusKey<Key>>>, JournalError>;

impl<Admission> CensusScanError<Admission> {
    fn original(
        self,
        namespace: NamespaceId,
        refusal: impl FnOnce(Admission) -> DerivedError,
    ) -> JournalError {
        match self {
            Self::Key(cause) => cause.with_namespace(namespace),
            Self::Admission(cause) => refusal(cause).into(),
            Self::Projection(cause) => DerivedError::from(cause).into(),
        }
    }
}

fn check_census_item<Admission>(
    key: &[u8],
    prefix: &[u8; NAMESPACE_KEY_LEN],
) -> Result<ControlFlow<(), RowKind>, CensusScanError<Admission>> {
    if precision_wire_model::projection_checkpoint()
        .map_err(CensusScanError::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    census_item_kind(key, prefix)
        .map(ControlFlow::Continue)
        .map_err(CensusScanError::Key)
}

fn copy_census_key<Key: CensusKeyBytes, Admission>(
    copy: &mut Key,
    key: &[u8],
) -> Result<(), CensusScanError<Admission>> {
    copy.copy_original(key).ok_or_else(|| {
        CensusScanError::Projection(precision_wire_model::ProjectionError::UnreportedTypedFailure)
    })
}

fn next_item_key_from_reply<'resources, Key: CensusKeyBytes, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    bounds: (Bound<&[u8]>, Bound<&[u8]>),
    namespace: &NamespaceId,
    memory: &ScopedMemory<'resources, A>,
    retained: &mut MemoryReservation<'_, 'resources, A>,
) -> CensusKeyReply<Key>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let prefix = namespace.identity_ref().digest();
    let scanned = prepare_next(
        reader,
        table,
        bounds,
        memory,
        0,
        |key, _| -> Result<_, CensusScanError<A::Error>> {
            let ControlFlow::Continue(kind) = check_census_item(key, prefix)? else {
                return Ok(ControlFlow::Break(()));
            };
            if precision_wire_model::projection_checkpoint()
                .map_err(CensusScanError::Projection)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let mut copied = Key::empty();
            copy_census_key(&mut copied, key)?;
            Ok(ControlFlow::Continue(Some((copied, kind))))
        },
    );
    let ControlFlow::Continue((mut attempt, (visited, next))) = scanned? else {
        return Ok(ControlFlow::Break(()));
    };
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    visited?;
    let Some(next) = next else {
        return Ok(ControlFlow::Continue(None));
    };
    let ControlFlow::Continue(key) =
        next.map_err(|cause| cause.original(*namespace, Into::into))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    // The returned buffer replaces the retired portion of the native reply.
    // Its bytes stay admitted as they move into the census cursor.
    retained
        .grow_from(
            &mut attempt,
            size_of::<Key>() as u64,
            size_of::<Key>() as u64,
        )
        .map_err(Into::<DerivedError>::into)?;
    Ok(ControlFlow::Continue(Some(key)))
}

fn next_item_key<'resources, Key: CensusKeyBytes, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    bounds: (Bound<&[u8]>, Bound<&[u8]>),
    namespace: &NamespaceId,
    memory: &ScopedMemory<'resources, A>,
    retained: &mut MemoryReservation<'_, 'resources, A>,
) -> CensusKeyReply<Key>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    use crate::derived::projection_entry;

    let reply_bytes = size_of::<PreparedAttempt<CensusKey<Key>, CensusScanError<A::Error>>>();
    if memory.admission().live_memory_admission_is_passive()
        && std::ptr::eq(memory, retained.workspace())
        && memory
            .retained_bytes()
            .checked_add(reply_bytes as u64)
            .and_then(|extent| memory.admission().check_pass_memory_extent(extent))
            .is_some_and(|checked| checked.is_ok())
    {
        return next_item_key_from_reply::<Key, A>(
            reader, table, bounds, namespace, memory, retained,
        );
    }

    // EOF needs only the native result and the compact item verdict. In the
    // callback the old bound is still borrowed, so any copy gets its own debit.
    let mut bytes = None;
    let prefix = namespace.identity_ref().digest();
    let scanned = prepare_next(reader, table, bounds, memory, 0, |key, _| {
        let ControlFlow::Continue(kind) = check_census_item::<A::Error>(key, prefix)? else {
            return Ok(ControlFlow::Break(()));
        };
        let admitted = retained.grow(size_of::<Key>() as u64);
        let checkpoint =
            precision_wire_model::projection_checkpoint().map_err(CensusScanError::Projection);
        if !matches!(&checkpoint, Ok(ControlFlow::Continue(()))) {
            if admitted.is_ok() {
                let released = retained.shrink(size_of::<Key>() as u64);
                debug_assert!(released);
            }
            return checkpoint.map(|_| ControlFlow::Break(()));
        }
        admitted.map_err(CensusScanError::Admission)?;
        copy_census_key(bytes.insert(Key::empty()), key)?;
        Ok(ControlFlow::Continue(Some(kind)))
    });
    // The native read can still fail after the callback proposed a key.
    // Preserve its error ahead of the proposed item result.
    let ControlFlow::Continue((_attempt, (visited, next))) = scanned? else {
        return Ok(ControlFlow::Break(()));
    };
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    visited?;
    let Some(next) = next else {
        return Ok(ControlFlow::Continue(None));
    };
    let ControlFlow::Continue(kind) =
        next.map_err(|cause| cause.original(*namespace, Into::into))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let copied = bytes.ok_or(DerivedError::UnreportedSourceInspection)?;
    Ok(ControlFlow::Continue(Some((copied, kind))))
}

#[cfg(test)]
fn visit_item_key_tails<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    namespace: &NamespaceId,
    memory: &'memory ScopedMemory<'resources, A>,
    original: Option<MemoryReservation<'memory, 'resources, A>>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    receive: impl FnMut(&[u8], RowKind, bool) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), MemoryReservation<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if memory.admission().live_memory_admission_is_passive()
        && original
            .as_ref()
            .is_none_or(|frame| std::ptr::eq(memory, frame.workspace()))
    {
        if original.is_some() {
            return visit_item_keys::<A, true, true>(
                reader, table, namespace, memory, original, checkpoint, receive,
            );
        }
        return visit_item_keys::<A, true, false>(
            reader, table, namespace, memory, original, checkpoint, receive,
        );
    }
    visit_item_keys::<A, false, false>(
        reader, table, namespace, memory, original, checkpoint, receive,
    )
}

#[cfg(test)]
fn visit_item_keys<'memory, 'resources, A, const REUSE_BOUND: bool, const MANAGED_CENSUS: bool>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    namespace: &NamespaceId,
    memory: &'memory ScopedMemory<'resources, A>,
    original: Option<MemoryReservation<'memory, 'resources, A>>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut receive: impl FnMut(&[u8], RowKind, bool) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), MemoryReservation<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let ControlFlow::Continue((mut frame, first)) = open_item_keys::<A, REUSE_BOUND, MANAGED_CENSUS>(
        reader,
        table,
        namespace,
        memory,
        original,
        checkpoint,
        size_of_val(&receive),
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let Some((mut key, mut kind)) = first else {
        return Ok(ControlFlow::Continue(frame));
    };
    if receive(key.for_kind(kind)?, kind, true)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    loop {
        let changed = match advance_item_key::<A, REUSE_BOUND, MANAGED_CENSUS>(
            reader,
            table,
            namespace,
            &mut frame,
            checkpoint,
            (&mut key, &mut kind),
        )? {
            ControlFlow::Continue(Some(changed)) => changed,
            ControlFlow::Continue(None) => return Ok(ControlFlow::Continue(frame)),
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        };
        let stop = receive(key.for_kind(kind)?, kind, changed)?;
        if REUSE_BOUND && !MANAGED_CENSUS {
            let retired = frame.shrink(size_of::<bool>() as u64);
            debug_assert!(retired);
        }
        if stop.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
}

fn count_raw_item_keys<
    'memory,
    'resources,
    A,
    const REUSE_BOUND: bool,
    const MANAGED_CENSUS: bool,
>(
    reader: &(impl StoreRead + ?Sized),
    (tables, table, namespace): (&FamilyTables, TableName<'_>, &NamespaceId),
    memory: &'memory ScopedMemory<'resources, A>,
    original: Option<MemoryReservation<'memory, 'resources, A>>,
    (census, verified): (
        &mut NamespaceCensus<'_, '_, '_, '_, '_, A>,
        &mut VerifiedEditions<'_, '_, A>,
    ),
    opening: &OpeningCheckpoint<'_>,
) -> Result<ControlFlow<(), MemoryReservation<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let checkpoint = || opening.check();
    let ControlFlow::Continue((mut frame, first)) = open_item_keys::<A, REUSE_BOUND, MANAGED_CENSUS>(
        reader,
        table,
        namespace,
        memory,
        original,
        &checkpoint,
        0,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let Some((key, mut kind)) = first else {
        return Ok(ControlFlow::Continue(frame));
    };
    let mut key = Some(key);
    let mut changed = true;
    let compact_role = MANAGED_CENSUS
        && !reader.has_stable_read_view()
        && reader.snapshot_values().is_none()
        && memory.admission().live_memory_admission_is_passive()
        && memory.admission().local_source_checkpoint_is_inert();
    loop {
        // The native read has returned its verdict. Only here is source
        // inspection assembled, with no pending receiver in the raw scan.
        if changed {
            if compact_role {
                // This group's change flag has been consumed. The original
                // role recheck can return its current flag in that slot.
                let original = key.take().ok_or(DerivedError::UnreportedSourceInspection)?;
                let ControlFlow::Continue(original) = assess_managed_original_source(
                    reader,
                    tables,
                    (namespace, original),
                    &mut frame,
                    (census, verified),
                    opening,
                )?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                key = Some(original);
            } else {
                let original = key
                    .as_ref()
                    .ok_or(DerivedError::UnreportedSourceInspection)?
                    .for_kind(kind)?;
                if assess_census_source(
                    reader,
                    tables,
                    (namespace, original),
                    memory,
                    census,
                    verified,
                    opening,
                )?
                .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
            }
        }
        census.count_item(kind)?;
        let next = if MANAGED_CENSUS && reader.supports_prefix_successors() {
            advance_prefix_item_key(
                (reader, StoreRead::visit_prefix_successor),
                table,
                namespace,
                &mut frame,
                &checkpoint,
                (&mut key, &mut kind),
            )
        } else {
            let key = key
                .as_mut()
                .ok_or(DerivedError::UnreportedSourceInspection)?;
            advance_item_key::<A, REUSE_BOUND, MANAGED_CENSUS>(
                reader,
                table,
                namespace,
                &mut frame,
                &checkpoint,
                (key, &mut kind),
            )
        };
        changed = match next? {
            ControlFlow::Continue(Some(changed)) => changed,
            ControlFlow::Continue(None) => return Ok(ControlFlow::Continue(frame)),
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        };
    }
}

fn assess_managed_original_source<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, key): (&NamespaceId, RawItemKey),
    cursor: &mut MemoryReservation<'_, '_, A>,
    (census, verified): (
        &mut NamespaceCensus<'_, '_, '_, '_, '_, A>,
        &mut VerifiedEditions<'_, '_, A>,
    ),
    opening: &OpeningCheckpoint<'_>,
) -> Result<ControlFlow<(), RawItemKey>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    use zerocopy::IntoBytes;

    let edition = key
        .tail
        .first_chunk::<NAMESPACE_KEY_LEN>()
        .ok_or(DerivedError::UnreportedSourceInspection)?;
    if retire_verified_editions(verified, edition) {
        return Ok(ControlFlow::Continue(key));
    }
    let RawItemKey { tail, .. } = key;
    let digest = namespace.identity_ref().digest();
    let edition = tail
        .first_chunk()
        .ok_or(DerivedError::UnreportedSourceInspection)?;
    // The provider already proved the namespace prefix at the cursor. Only
    // the original edition suffix is needed until a physical read resumes.
    let retired = cursor.shrink(NAMESPACE_KEY_LEN as u64);
    debug_assert!(retired);
    let memory = cursor.workspace();
    let selected =
        match NamespaceControl::read_original_role_in(reader, tables, (digest, edition), cursor) {
            Ok(ControlFlow::Continue(Some(role))) => {
                let rechecked = with_rechecked_original_production(
                    reader,
                    tables,
                    (digest, edition),
                    role,
                    memory,
                    |_, _, _, checked, _, _| Ok(ControlFlow::Continue(checked)),
                );
                match rechecked {
                    Ok(ControlFlow::Continue(checked)) => Ok(checked),
                    Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                    Err(cause) => Err(scoped_fields(
                        digest,
                        UnverifiedOperation::HeaderValidation,
                        cause,
                    )?),
                }
            }
            Ok(ControlFlow::Continue(None)) => return Err(unowned(digest, edition)),
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(cause) => Err(scoped_fields(
                digest,
                UnverifiedOperation::HeaderValidation,
                cause,
            )?),
        };
    if grow_projection_checked(cursor, NAMESPACE_KEY_LEN as u64)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // The returned namespace slot carries the scoped refusal until the
    // census admits it. Materialize the prefix only after that transfer.
    let selected = match selected {
        Ok(checked) => Some(checked),
        Err(scope) => {
            if census.retain(scope.with_namespace(*namespace))?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            None
        }
    };
    let key = RawItemKey {
        namespace: *digest,
        tail,
    };
    let original = key
        .as_bytes()
        .first_chunk()
        .ok_or(DerivedError::UnreportedSourceInspection)?;
    let ownership = if let Some(role) = selected {
        measure_original_production::<A, NamespaceMetadataMeasures>(
            reader, tables, digest, role, original, memory,
        )
        .map(|flow| flow.map_continue(Some))
    } else {
        Ok(ControlFlow::Continue(None))
    };
    Ok(assess_resolved_item_source(
        reader,
        tables,
        (namespace, original),
        memory,
        census,
        opening,
        ownership,
    )?
    .map_continue(|()| key))
}

type OpenedItemKeys<'memory, 'resources, A> = (
    MemoryReservation<'memory, 'resources, A>,
    Option<CensusKey<RawItemKey>>,
);

fn open_item_keys<'memory, 'resources, A, const REUSE_BOUND: bool, const MANAGED_CENSUS: bool>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    namespace: &NamespaceId,
    memory: &'memory ScopedMemory<'resources, A>,
    original: Option<MemoryReservation<'memory, 'resources, A>>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    receiver_bytes: usize,
) -> Result<ControlFlow<(), OpenedItemKeys<'memory, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    use crate::derived::{checked_checkpoint, projection_entry};

    if checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let item_tag = (size_of::<Option<RawItemKey>>() - size_of::<RawItemKey>())
        .max(size_of::<Option<ItemKeyTail>>() - ITEM_TAIL_BYTES);
    let delivery = const {
        if REUSE_BOUND && !MANAGED_CENSUS {
            size_of::<RowKind>()
        } else {
            size_of::<(RowKind, bool)>()
        }
    };
    let total = NAMESPACE_KEY_LEN + item_tag + receiver_bytes + delivery;
    let mut frame = if let Some(mut original) = original {
        if crate::derived::isolation_buffer::grow_projection_checked(&mut original, total as u64)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        original
    } else {
        let admitted = memory.reserve((total + size_of::<MemoryReservation<'_, '_, A>>()) as u64);
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(Into::<DerivedError>::into)?
    };
    let prefix = namespace.identity_ref().digest();
    let first = if REUSE_BOUND {
        let selected = with_prefix(prefix, |bounds| {
            next_item_key::<ItemKeyTail, A>(reader, table, bounds, namespace, memory, &mut frame)
        })?;
        // The native upper bound has retired. Its bytes now admit the
        // namespace portion of the same selected key.
        selected.map_continue(|found| {
            found.map(|(tail, kind)| {
                (
                    RawItemKey {
                        namespace: *prefix,
                        tail,
                    },
                    kind,
                )
            })
        })
    } else {
        with_prefix(prefix, |bounds| {
            next_item_key::<RawItemKey, A>(reader, table, bounds, namespace, memory, &mut frame)
        })?
    };
    let first = match first {
        ControlFlow::Continue(first) => first,
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
    };
    if first.is_some() && REUSE_BOUND && !MANAGED_CENSUS {
        // A standalone visitor can retain any spare bytes it observes.
        // Keep the next native upper bound funded before it receives a row.
        frame
            .grow(NAMESPACE_KEY_LEN as u64)
            .map_err(Into::<DerivedError>::into)?;
    }
    Ok(ControlFlow::Continue((frame, first)))
}

fn advance_item_key<A, const REUSE_BOUND: bool, const MANAGED_CENSUS: bool>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    namespace: &NamespaceId,
    frame: &mut MemoryReservation<'_, '_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    (key, kind): (&mut RawItemKey, &mut RowKind),
) -> Result<ControlFlow<(), Option<bool>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // The next native read alone needs the upper bound. The first bound's
    // original slot already backs the namespace portion of the lower key.
    if MANAGED_CENSUS {
        frame
            .grow(NAMESPACE_KEY_LEN as u64)
            .map_err(Into::<DerivedError>::into)?;
    }
    let next = with_prefix(namespace.identity_ref().digest(), |(_, end)| {
        let lower = Bound::Excluded(key.for_kind(*kind)?);
        next_item_key::<ItemKeyTail, A>(
            reader,
            table,
            (lower, end),
            namespace,
            frame.workspace(),
            frame,
        )
    });
    if MANAGED_CENSUS {
        let retired = frame.shrink(NAMESPACE_KEY_LEN as u64);
        debug_assert!(retired);
    }
    let (tail, next_kind) = match next? {
        ControlFlow::Continue(Some(next)) => next,
        ControlFlow::Continue(None) => return Ok(ControlFlow::Continue(None)),
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
    };
    let changed =
        key.tail.first_chunk::<NAMESPACE_KEY_LEN>() != tail.first_chunk::<NAMESPACE_KEY_LEN>();
    *kind = next_kind;
    key.tail = tail;
    let marker = const {
        if REUSE_BOUND && !MANAGED_CENSUS {
            size_of::<bool>()
        } else {
            0
        }
    };
    let retired = frame.shrink((ITEM_TAIL_BYTES - marker) as u64);
    debug_assert!(retired);
    Ok(ControlFlow::Continue(Some(changed)))
}

enum PrefixItemStep {
    Key {
        key: RawItemKey,
        kind: RowKind,
        changed: Option<bool>,
    },
    Stopped,
    Refused(CensusScanError<Infallible>),
}

impl PrefixSuccessorQuery for PrefixItemStep {
    fn previous_key(&self) -> Option<&[u8]> {
        match self {
            Self::Key { key, kind, .. } => key.for_kind(*kind).ok(),
            Self::Stopped | Self::Refused(_) => None,
        }
    }

    fn found(&mut self, original: &[u8], _value: &[u8]) {
        let Self::Key { key, kind, changed } = self else {
            return;
        };
        if changed.is_some() {
            return;
        }
        let next_kind = match check_census_item::<Infallible>(original, &key.namespace) {
            Ok(ControlFlow::Continue(kind)) => kind,
            Ok(ControlFlow::Break(())) => {
                *self = Self::Stopped;
                return;
            }
            Err(error) => {
                *self = Self::Refused(error);
                return;
            }
        };
        let previous_group = key.tail.first_chunk::<NAMESPACE_KEY_LEN>();
        let source_group = original
            .get(NAMESPACE_KEY_LEN..)
            .and_then(<[u8]>::first_chunk::<NAMESPACE_KEY_LEN>);
        let next_group = previous_group != source_group;
        // The seek has released the previous key. Its backing now holds
        // the next exact key or the callback's original refusal.
        if let Err(error) = copy_census_key::<_, Infallible>(&mut key.tail, original) {
            *self = Self::Refused(error);
            return;
        }
        *kind = next_kind;
        *changed = Some(next_group);
    }
}

type NativePrefixReply = Option<Result<VisitOutcome, StoreError>>;

fn advance_prefix_item_key<A, Reader: ?Sized>(
    (reader, seek): (
        &Reader,
        impl FnOnce(&Reader, TableName<'_>, &[u8], &mut dyn PrefixSuccessorQuery) -> NativePrefixReply,
    ),
    table: TableName<'_>,
    namespace: &NamespaceId,
    frame: &mut MemoryReservation<'_, '_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    (key, kind): (&mut Option<RawItemKey>, &mut RowKind),
) -> Result<ControlFlow<(), Option<bool>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    use crate::derived::{
        checked_checkpoint, isolation_buffer::grow_projection_checked, projection_entry,
    };

    if checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // The existing option keeps its tag. Its live key moves into the
    // native reply and occupies the same debit until the backend returns.
    let bytes = (size_of::<PrefixItemStep>() - size_of::<RawItemKey>()
        + size_of::<NativePrefixReply>()
        + size_of_val(&seek)) as u64;
    if grow_projection_checked(frame, bytes)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let outcome = (|| {
        let previous = key.take().ok_or(DerivedError::UnreportedSourceInspection)?;
        previous.for_kind(*kind)?;
        let mut step = PrefixItemStep::Key {
            key: previous,
            kind: *kind,
            changed: None,
        };
        let visited = seek(reader, table, namespace.identity_ref().digest(), &mut step);
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let visited = visited.ok_or(DerivedError::UnreportedSourceInspection)??;
        match step {
            PrefixItemStep::Stopped => Ok(ControlFlow::Break(())),
            PrefixItemStep::Refused(source) => {
                Err(source.original(*namespace, |never| match never {}))
            }
            PrefixItemStep::Key { changed: None, .. } if visited == VisitOutcome::Stopped => {
                Err(DerivedError::UnreportedSourceInspection.into())
            }
            PrefixItemStep::Key {
                key: selected,
                kind: selected_kind,
                changed,
            } => {
                *key = Some(selected);
                *kind = selected_kind;
                Ok(ControlFlow::Continue(changed))
            }
        }
    })();
    let retired = frame.shrink(bytes);
    debug_assert!(retired);
    outcome
}

fn assess_item_source<A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, original): (&NamespaceId, &[u8; EDITION_KEY_BYTES]),
    memory: &ScopedMemory<'_, A>,
    census: &mut NamespaceCensus<'_, '_, '_, '_, '_, A>,
    checkpoint: &OpeningCheckpoint<'_>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let key = (namespace, original);
    let bytes = (size_of_val(&key) + size_of::<MemoryReservation<'_, '_, A>>()) as u64;
    let frame = memory.reserve(bytes);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = match frame {
        Ok(frame) => frame,
        Err(cause) => {
            return census.retain(scoped(
                *namespace,
                UnverifiedOperation::RowValidation,
                Into::<DerivedError>::into(cause).into(),
            )?);
        }
    };
    if can_replay_inventory(reader, memory) {
        let owned = read_original_owned_measures_at_key::<A, NamespaceMetadataMeasures>(
            reader, tables, key, frame,
        )
        .map(|flow| flow.map_continue(Some));
        return assess_resolved_item_source(reader, tables, key, memory, census, checkpoint, owned);
    }
    let owned =
        read_owned_measures_at_key(reader, tables, key, frame).map(|flow| flow.map_continue(Some));
    assess_resolved_item_source(reader, tables, key, memory, census, checkpoint, owned)
}

fn assess_resolved_item_source<'memory, 'resources, A, M>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    (namespace, original): (&NamespaceId, &[u8; EDITION_KEY_BYTES]),
    memory: &'memory ScopedMemory<'resources, A>,
    census: &mut NamespaceCensus<'_, '_, '_, '_, '_, A>,
    checkpoint: &OpeningCheckpoint<'_>,
    ownership: Result<
        ControlFlow<(), Option<ReservedNamespaceMeasures<'memory, 'resources, A, M>>>,
        JournalError,
    >,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionDigest,
{
    let ControlFlow::Continue(recorded) = assess_header_source(namespace, census, ownership)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let outcome = {
        let checkpoint_refused = Cell::new(false);
        let inventory_state = Cell::new(InventoryState::Available);
        let staged = recorded
            .as_ref()
            .is_some_and(|owned| owned.measures().inventory().is_none());
        let bytes = size_of_val(&checkpoint_refused)
            + if staged {
                size_of_val(&inventory_state)
            } else {
                0
            };
        let frame = memory.reserve(bytes as u64);
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = match frame {
            Ok(frame) => frame,
            Err(cause) => {
                drop(recorded);
                return census.retain(scoped(
                    *namespace,
                    UnverifiedOperation::RowValidation,
                    Into::<DerivedError>::into(cause).into(),
                )?);
            }
        };
        let mut check = || {
            let result = checkpoint.check();
            if result.is_err() {
                checkpoint_refused.set(true);
            }
            result
        };
        let mut outcome = recorded.map(|measures| {
            verify_recorded_item_source(
                reader,
                tables,
                original,
                RecordedInventory {
                    measures,
                    state: &inventory_state,
                },
                memory,
                |cause| {
                    census.retain(scoped(
                        *namespace,
                        UnverifiedOperation::HeaderValidation,
                        cause,
                    )?)
                },
                &mut check,
            )
            .and_then(|flow| match flow {
                ControlFlow::Continue(verified) => verified.into_outcome(namespace),
                ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
            })
        });
        if inventory_state.get() == InventoryState::PreparationRefused {
            let Some(Err(cause)) = outcome.take() else {
                return Err(DerivedError::UnreportedSourceInspection.into());
            };
            if census
                .retain(scoped(
                    *namespace,
                    UnverifiedOperation::HeaderValidation,
                    cause,
                )?)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
        }
        let outcome = outcome.unwrap_or_else(|| {
            assess_unowned_inventory(
                reader,
                tables,
                original,
                memory,
                checkpoint,
                &checkpoint_refused,
                &mut check,
            )
        });
        if checkpoint_refused.get() || inventory_state.get() == InventoryState::RetentionRefused {
            return crate::derived::refused_inspection(outcome);
        }
        outcome
    };
    retain_item_source(namespace, census, outcome)
}

fn assess_header_source<'memory, 'resources, A, M>(
    namespace: &NamespaceId,
    census: &mut NamespaceCensus<'_, '_, '_, '_, '_, A>,
    ownership: Result<
        ControlFlow<(), Option<ReservedNamespaceMeasures<'memory, 'resources, A, M>>>,
        JournalError,
    >,
) -> Result<
    ControlFlow<(), Option<ReservedNamespaceMeasures<'memory, 'resources, A, M>>>,
    JournalError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    M: ProductionDigest,
{
    let recorded = match ownership {
        Ok(ControlFlow::Continue(measures)) => measures,
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(cause) => {
            if census
                .retain(scoped(
                    *namespace,
                    UnverifiedOperation::HeaderValidation,
                    cause,
                )?)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            None
        }
    };
    Ok(ControlFlow::Continue(recorded))
}

fn retain_item_source<A>(
    namespace: &NamespaceId,
    census: &mut NamespaceCensus<'_, '_, '_, '_, '_, A>,
    outcome: Result<
        ControlFlow<(), super::super::item_measures::ReservedItemOutcome<'_, '_, A>>,
        JournalError,
    >,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    match outcome {
        Ok(ControlFlow::Continue(verified)) => {
            let (outcome, grant) = verified.into_parts();
            match outcome {
                Some(outcome) => census.retain_granted(outcome, grant),
                None => Ok(ControlFlow::Continue(())),
            }
        }
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(cause) => census.retain(scoped(
            *namespace,
            UnverifiedOperation::RowValidation,
            cause,
        )?),
    }
}

fn assess_unowned_inventory<'memory, 'resources, A>(
    reader: &(impl StoreRead + ?Sized),
    tables: &FamilyTables,
    original: &[u8; EDITION_KEY_BYTES],
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &OpeningCheckpoint<'_>,
    checkpoint_refused: &Cell<bool>,
    check: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<
    ControlFlow<(), super::super::item_measures::ReservedItemOutcome<'memory, 'resources, A>>,
    JournalError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    match checkpoint.source {
        CheckpointSource::Journal(_) => {
            verify_unowned_item_source(reader, tables, original, memory, check)
        }
        CheckpointSource::Pass(context) => {
            verify_unowned_item_source(reader, tables, original, memory, &mut || {
                let result = checkpoint.observe(context.checkpoint());
                if result.is_err() {
                    checkpoint_refused.set(true);
                }
                result
            })
        }
        CheckpointSource::Infallible => {
            verify_unowned_item_source(reader, tables, original, memory, &mut || {
                Ok::<(), std::convert::Infallible>(())
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use precision_store::{Store, StoreWriter};
    use precision_store_redb::RedbStore;

    use super::*;

    #[test]
    fn a_prefix_successor_keeps_the_stop_selected_inside_its_backend() {
        use precision_binary_model::InputIdentity;
        use precision_wire_model::{TypedFailureBoundaryError, with_typed_failure_scope};

        struct ScopedRead<'key> {
            candidate: &'key [u8],
            backend_refuses: bool,
        }

        impl ScopedRead<'_> {
            #[expect(
                clippy::unnecessary_wraps,
                reason = "the reply has the shape of the store trait"
            )]
            fn visit_prefix_successor(
                &self,
                _table: TableName<'_>,
                _prefix: &[u8],
                query: &mut dyn PrefixSuccessorQuery,
            ) -> NativePrefixReply {
                let result = with_typed_failure_scope(|capture| {
                    assert_eq!(capture.capture(), Ok(true));
                    query.found(self.candidate, b"");
                    Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
                });
                assert!(
                    matches!(result, Err(TypedFailureBoundaryError::Operation(ref cause))
                    if cause.kind() == std::io::ErrorKind::Interrupted)
                );
                Some(if self.backend_refuses {
                    Err(StoreError::Busy)
                } else {
                    Ok(VisitOutcome::Stopped)
                })
            }
        }

        let namespace = NamespaceId::new(InputIdentity::from_digest([0; NAMESPACE_KEY_LEN]));
        let table = precision_store::table_name!("namespace-items");
        let mut candidate = [0; MAX_ITEM_KEY_BYTES];
        candidate[EDITION_KEY_BYTES] = RowKind::Claim.tag();
        let previous = candidate;
        let mut kind = RowKind::Claim;
        candidate[MAX_ITEM_KEY_BYTES - 1] = 1;

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let mut frame = memory
            .reserve(size_of::<Option<RawItemKey>>() as u64)
            .unwrap();
        let original = frame.retained_bytes();
        for backend_refuses in [false, true] {
            let source = ScopedRead {
                candidate: &candidate,
                backend_refuses,
            };
            let mut key = RawItemKey::empty();
            key.copy_original(&previous).unwrap();
            let mut original_key = Some(key);
            let flow = advance_prefix_item_key(
                (&source, ScopedRead::visit_prefix_successor),
                table,
                &namespace,
                &mut frame,
                &|| Ok(()),
                (&mut original_key, &mut kind),
            );
            if backend_refuses {
                assert!(matches!(flow, Err(JournalError::Store(StoreError::Busy))));
            } else {
                assert!(flow.unwrap().is_break());
            }
            assert!(original_key.is_none());
            assert_eq!(kind, RowKind::Claim);
            assert_eq!(frame.retained_bytes(), original);
        }
    }

    #[test]
    fn generic_item_census_finishes_without_financing_a_second_key_at_eof() {
        use precision_binary_model::InputIdentity;

        const LIMIT: u64 = 512;
        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("last-item.redb")).unwrap();
        let table = precision_store::table_name!("item-census");
        let namespace = NamespaceId::new(InputIdentity::from_digest([0x17; NAMESPACE_KEY_LEN]));
        let mut key = [0; MAX_ITEM_KEY_BYTES];
        key[..NAMESPACE_KEY_LEN].copy_from_slice(namespace.identity_ref().digest());
        key[EDITION_KEY_BYTES] = RowKind::Claim.tag();
        let mut writer = store.write().unwrap();
        writer.put(table, &key, b"unread payload").unwrap();
        writer.commit().unwrap();
        let reader = store.read().unwrap();

        let bounds = ResourceBounds::builder().pass_memory_bytes(LIMIT).build();
        let memory = ScopedMemory::new(&bounds);
        let empty_attempt =
            size_of::<PreparedAttempt<RowKind, CensusScanError<ResourceBoundError>>>() as u64;
        let mut occupied = None;
        let walked = visit_item_key_tails(
            &reader,
            table,
            &namespace,
            &memory,
            None,
            &|| Ok(()),
            |seen, kind, first| {
                assert_eq!(seen, &key);
                assert_eq!(kind, RowKind::Claim);
                assert!(first);
                assert!(occupied.is_none());
                occupied = Some(
                    memory
                        .reserve(LIMIT - memory.retained_bytes() - empty_attempt)
                        .unwrap(),
                );
                Ok(ControlFlow::Continue(()))
            },
        )
        .unwrap();
        let ControlFlow::Continue(frame) = walked else {
            panic!("raw item walk stopped")
        };
        drop(frame);
        let occupied = occupied.expect("the original key reached its consumer");
        assert_eq!(memory.retained_bytes(), occupied.retained_bytes());
        drop(occupied);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn an_unadmitted_item_request_keeps_the_header_visible() {
        use crate::UnverifiedFigure;
        use crate::derived::storage::editions::namespace_read::assessment::NamespaceAssessment;
        use crate::derived::storage::editions::tests::item_fixture::item_fixture;

        let fixture = item_fixture();
        let reader = fixture.store.read().unwrap();
        let namespace = &fixture.source.namespace;
        let original_key = fixture.source.key();
        let ample = ResourceBounds::default();
        let probe = ScopedMemory::new(&ample);
        let assessment = NamespaceAssessment::new(&probe, namespace).unwrap();
        let baseline = probe.retained_bytes();
        drop(assessment);

        let key_bytes = (size_of_val(&(namespace, &original_key))
            + size_of::<MemoryReservation<'_, '_, ResourceBounds>>())
            as u64;
        let limit = baseline + key_bytes - 1;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let mut assessment = NamespaceAssessment::new(&memory, namespace).unwrap();
        let mut census = NamespaceCensus {
            rows: None,
            outcomes: &mut assessment,
        };
        let checked = assess_item_source(
            &reader,
            &fixture.tables,
            (namespace, &original_key),
            &memory,
            &mut census,
            &OpeningCheckpoint::journal(&|| {
                panic!("the unadmitted request cannot reach another checkpoint")
            }),
        )
        .unwrap();
        assert!(checked.is_continue());
        assert!(assessment.metadata_verified());

        let mut outcomes = Vec::new();
        assert!(
            assessment
                .drain_scopes(&mut |named, scopes| {
                    assert_eq!(named, namespace);
                    outcomes.extend(
                        scopes
                            .iter()
                            .map(crate::derived::storage::editions::ScopedOutcome::fields),
                    );
                    Ok(ControlFlow::Continue(()))
                })
                .unwrap()
                .is_continue()
        );
        assert_eq!(
            outcomes,
            [(
                UnverifiedOperation::RowValidation,
                limit,
                UnverifiedFigure::LowerBound(limit + 1)
            )]
        );
    }

    type FullShape<'row> = precision_store::SnapshotRowShape<'row>;
    type KeyShape<'row> = (&'row [u8], bool);

    #[test]
    fn a_reentrant_physical_census_checks_the_next_row_after_the_previous_consumer() {
        let directory = tempfile::tempdir().unwrap();
        let store =
            RedbStore::open(&directory.path().join("reentrant-physical-census.redb")).unwrap();
        let table = precision_store::table_name!("borrowed-census");
        let prefix = [2; NAMESPACE_KEY_LEN];
        let key = seed_census_rows(&store, table);

        let reader = store.read().unwrap();
        let ranges = reader.snapshot_ranges().unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(96).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(17).unwrap();
        let checkpoints = Cell::new(0);
        let consumed = Cell::new(0);
        let checked = || {
            checkpoints.set(checkpoints.get() + 1);
            reader.visit(table, &key, &mut |_, _| ControlFlow::Break(()))?;
            if consumed.get() == 1 {
                return Err(JournalError::ResourceAdmission(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassTimeBudget,
                        limit: 17,
                        attempted: 18,
                    },
                ));
            }
            Ok(())
        };
        let group_prefix = NAMESPACE_KEY_LEN + 1;
        let refusal = visit_snapshot_shapes(
            ranges,
            table,
            Some(&prefix),
            group_prefix,
            &memory,
            &checked,
            |row| {
                assert_eq!(row.key[NAMESPACE_KEY_LEN], 0);
                assert_eq!(row.value_len, 3);
                assert!(!row.continued_group);
                consumed.set(consumed.get() + 1);
                Ok(ControlFlow::Continue(()))
            },
        )
        .unwrap_err();
        assert_second_census_row_refused(&refusal, consumed.get(), checkpoints.get());
        assert_eq!(memory.retained_bytes(), 17);
        let mut groups = Vec::new();
        let mut shaped = None;
        assert!(
            visit_snapshot_shapes(
                ranges,
                table,
                Some(&prefix),
                group_prefix,
                &memory,
                &|| Ok(()),
                |row| {
                    shaped.get_or_insert(memory.retained_bytes());
                    groups.push((
                        row.key[NAMESPACE_KEY_LEN],
                        row.value_len,
                        row.continued_group,
                    ));
                    Ok(ControlFlow::Continue(()))
                }
            )
            .unwrap()
            .is_continue()
        );
        assert_eq!(groups, [(0, 3, false), (0, 3, true), (1, 3, false)]);
        let mut identified = Vec::new();
        let (shape_bytes, key_bytes) = census_row_bytes();
        assert!(
            visit_snapshot_keys(
                ranges,
                table,
                Some(&prefix),
                group_prefix,
                &memory,
                &|| Ok(()),
                |(key, continued)| {
                    assert_eq!(
                        memory.retained_bytes() - key_bytes,
                        shaped.unwrap() - shape_bytes
                    );
                    identified.push((key[NAMESPACE_KEY_LEN], continued));
                    Ok(ControlFlow::Continue(()))
                }
            )
            .unwrap()
            .is_continue()
        );
        assert_eq!(identified, [(0, false), (0, true), (1, false)]);
        assert_eq!(memory.retained_bytes(), 17);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    fn assert_second_census_row_refused(
        refusal: &JournalError,
        consumed: usize,
        checkpoints: usize,
    ) {
        assert!(matches!(
            refusal,
            JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 17,
                attempted: 18,
            })
        ));
        assert_eq!(consumed, 1);
        assert_eq!(checkpoints, 2);
    }

    fn seed_census_rows(store: &RedbStore, table: TableName<'_>) -> [u8; NAMESPACE_KEY_LEN + 2] {
        let mut key = [2; NAMESPACE_KEY_LEN + 2];
        let mut writer = store.write().unwrap();
        for (group, version) in [(0, 0), (0, 1), (1, 0)] {
            key[NAMESPACE_KEY_LEN] = group;
            key[NAMESPACE_KEY_LEN + 1] = version;
            writer.put(table, &key, b"row").unwrap();
        }
        let mut outside = key;
        outside[0] += 1;
        writer.put(table, &outside, b"outside").unwrap();
        writer.commit().unwrap();
        key
    }

    fn census_row_bytes() -> (u64, u64) {
        let full = size_of::<FullShape<'_>>();
        let step = size_of::<Result<Option<FullShape<'_>>, precision_store::StoreError>>();
        let key = if step > full {
            size_of::<KeyShape<'_>>()
        } else {
            size_of::<Result<Option<KeyShape<'_>>, precision_store::StoreError>>()
        };
        (full as u64, key as u64)
    }
}
