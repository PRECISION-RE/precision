//! The active catalogue as its routes list it: every namespace, in key order, with the header its route reaches.

use precision_claims::NamespaceId;
use precision_resource_bounds::{ResourceAdmission, ScopedMemory};
use precision_store::{
    PrefixSuccessorQuery, SnapshotRange, SnapshotRanges, StoreError, StoreRead, TableName,
    VisitOutcome,
};
use precision_wire_model::{ProjectionError, projection_checkpoint};
use std::ops::{Bound, ControlFlow};

use super::routes::{namespace_generation_for_digest, require_route_header, visit_routes_after};
use super::{ActiveFamilies, FenceRecord, Fences};
#[cfg(test)]
pub(crate) const ROUTE_CURSOR_BYTES: u64 =
    super::routes::RESUME_TAG_BYTES + size_of::<NamespaceId>() as u64;
#[cfg(test)]
use crate::constants::STATE_TABLE;
use crate::derived::storage::editions::location::{EDITION_KEY_BYTES, EditionKeyError};
#[cfg(test)]
use crate::derived::storage::keys;
use crate::derived::storage::keys::NAMESPACE_KEY_LEN;
use crate::derived::storage::prepared_range::{PreparedRow, visit_prepared_range};
use crate::derived::storage::stored_row::row_failure;
#[cfg(test)]
use crate::derived::storage::traversal;
use crate::derived::{DerivedError, FamilyTables};
#[cfg(test)]
use crate::schema::NamespaceRoute;
use crate::{JournalError, schema::FamilyGeneration};

const ROUTED_GENERATION_BYTES: u64 =
    (size_of::<(NamespaceId, FamilyGeneration)>() - size_of::<NamespaceId>()) as u64;

/// Visits routed namespaces after verifying their header presence, without copying header values.
/// Reverse header ownership and fence checks complete after visitation.
///
/// # Errors
/// Original route, family, header-ownership, counter, visitor or backend refusal.
#[cfg(test)]
pub(crate) fn visit_routed_namespaces<'families>(
    reader: &(impl StoreRead + ?Sized),
    families: &'families ActiveFamilies,
    fences: &Fences,
    mut visit: impl FnMut(NamespaceId, &'families FamilyTables) -> Result<(), JournalError>,
) -> Result<u64, JournalError> {
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let ControlFlow::Continue(completed) = visit_routed_namespaces_until(
        reader,
        families,
        fences,
        &memory,
        &|| Ok(()),
        |namespace, tables| {
            visit(namespace, tables).map(ControlFlow::<std::convert::Infallible>::Continue)
        },
    )?
    else {
        panic!("the test uses a continuing checkpoint");
    };
    Ok(traversal::complete(completed))
}

/// Visits routed namespaces until a consumer stops, preserving its typed break value.
///
/// Complete traversal includes reverse header ownership; a break never certifies a complete namespace count.
///
/// # Errors
/// Original route, family, header, counter, consumer or backend refusal.
pub(crate) fn visit_routed_namespaces_until<'families, Stopped>(
    reader: &(impl StoreRead + ?Sized),
    families: &'families ActiveFamilies,
    fences: &Fences<impl AsRef<[FenceRecord]>>,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut visit: impl FnMut(
        NamespaceId,
        &'families FamilyTables,
    ) -> Result<ControlFlow<Stopped>, JournalError>,
) -> Result<ControlFlow<(), ControlFlow<Stopped, u64>>, JournalError> {
    let mut routed: u64 = 0;
    let visited = visit_routes_after(
        reader,
        None,
        memory,
        checkpoint,
        |namespace, generation, admission| {
            let tables = require_route_header(reader, families, namespace, generation)?;
            // The resolved tables carry the generation across the census.
            let retired = admission.shrink(ROUTED_GENERATION_BYTES);
            debug_assert!(retired);
            routed = crate::derived::accounting::add(routed, 1)?;
            visit(namespace, tables)
        },
    )?;
    match visited {
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        ControlFlow::Continue(ControlFlow::Break(stopped)) => {
            return Ok(ControlFlow::Continue(ControlFlow::Break(stopped)));
        }
        ControlFlow::Continue(ControlFlow::Continue(())) => {}
    }
    // A header no route reaches is the raw evidence of a fenced namespace when a fence says so, damage otherwise.
    for tables in families {
        let generation = tables.generation();
        let check = |digest: &[u8; NAMESPACE_KEY_LEN]| {
            let reached = match namespace_generation_for_digest(reader, digest) {
                Ok(actual) => actual == generation,
                Err(JournalError::NamespaceRouteMissing) => false,
                Err(other) => return Err(other),
            };
            if reached || fences.contains_namespace_digest(generation, digest) {
                Ok(())
            } else {
                let namespace =
                    NamespaceId::new(precision_binary_model::InputIdentity::from_digest(*digest));
                Err(DerivedError::HeaderWithoutRoute { namespace }.into())
            }
        };
        let table = tables.namespaces()?;
        if let Some(ranges) = reader.snapshot_ranges() {
            if check_snapshot_headers(ranges, table, memory, checkpoint, |namespace| {
                check(namespace.identity_ref().digest())
            })?
            .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            continue;
        }
        if memory.admission().live_memory_admission_is_passive()
            && reader.supports_prefix_successors()
        {
            if check_native_headers(reader, table, memory, checkpoint, check)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            continue;
        }
        let checked = visit_prepared_range::<EDITION_KEY_BYTES, _, std::convert::Infallible, _>(
            reader,
            table,
            (Bound::Unbounded, Bound::Unbounded),
            memory,
            checkpoint,
            |key, _| {
                let namespace = crate::derived::storage::editions::namespace_of_source_key(key)?;
                Ok(PreparedRow::Deliver(namespace))
            },
            |namespace| {
                check(namespace.identity_ref().digest())?;
                Ok(ControlFlow::Continue(()))
            },
        )?;
        if checked.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(ControlFlow::Continue(routed)))
}

enum HeaderSeek {
    Key {
        bytes: [u8; EDITION_KEY_BYTES],
        length: usize,
        received: bool,
    },
    Stopped,
    InvalidWidth(usize),
    Projection(ProjectionError),
}

impl PrefixSuccessorQuery for HeaderSeek {
    fn previous_key(&self) -> Option<&[u8]> {
        match self {
            Self::Key { bytes, length, .. } if *length != 0 => bytes.get(..*length),
            _ => None,
        }
    }

    fn found(&mut self, original: &[u8], _value: &[u8]) {
        let Self::Key {
            bytes,
            length,
            received,
        } = self
        else {
            return;
        };
        if *received {
            return;
        }
        match projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => {
                *self = Self::Stopped;
                return;
            }
            Err(error) => {
                *self = Self::Projection(error);
                return;
            }
        }
        match original.len() {
            NAMESPACE_KEY_LEN | EDITION_KEY_BYTES => {
                if let Some(selected) = bytes.get_mut(..original.len()) {
                    selected.copy_from_slice(original);
                }
                *length = original.len();
                *received = true;
            }
            actual => *self = Self::InvalidWidth(actual),
        }
    }
}

fn check_native_headers<A>(
    reader: &(impl StoreRead + ?Sized),
    table: TableName<'_>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut check: impl FnMut(&[u8; NAMESPACE_KEY_LEN]) -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    use crate::derived::{checked_checkpoint, projection_entry};
    type SeekReply = Option<Result<VisitOutcome, StoreError>>;

    if checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = size_of::<HeaderSeek>() + size_of::<SeekReply>();
    let frame = memory.reserve(bytes as u64);
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(Into::<DerivedError>::into)?;
    let mut seek = HeaderSeek::Key {
        bytes: [0; EDITION_KEY_BYTES],
        length: 0,
        received: false,
    };
    loop {
        let visited = reader.visit_prefix_successor(table, &[], &mut seek);
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let visited = visited.ok_or(DerivedError::UnreportedSourceInspection)??;
        match &mut seek {
            HeaderSeek::Key {
                received: false, ..
            } if visited == VisitOutcome::Stopped => {
                return Err(DerivedError::UnreportedSourceInspection.into());
            }
            HeaderSeek::Key {
                received: false, ..
            } => return Ok(ControlFlow::Continue(())),
            HeaderSeek::Key {
                bytes, received, ..
            } => {
                let digest = bytes
                    .first_chunk()
                    .ok_or(DerivedError::UnreportedSourceInspection)?;
                check(digest)?;
                *received = false;
            }
            HeaderSeek::Stopped => return Ok(ControlFlow::Break(())),
            HeaderSeek::InvalidWidth(actual) => {
                return Err(row_failure(EditionKeyError::Length {
                    actual: *actual,
                    expected: EDITION_KEY_BYTES,
                })
                .into());
            }
            HeaderSeek::Projection(source) => return Err(DerivedError::from(*source).into()),
        }
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
}

fn check_snapshot_headers<A>(
    ranges: &dyn SnapshotRanges,
    table: TableName<'_>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut check: impl FnMut(NamespaceId) -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    use crate::derived::{checked_checkpoint, projection_entry};

    type RangeOpen<'snapshot> = Result<Option<Box<dyn SnapshotRange + 'snapshot>>, StoreError>;
    type KeyStep<'row> = Result<Option<&'row [u8]>, StoreError>;

    if checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let step = size_of::<KeyStep<'_>>().max(size_of::<NamespaceId>());
    let running = (size_of::<Box<dyn SnapshotRange>>() + step) as u64;
    let capacity = (size_of::<RangeOpen<'_>>() as u64).max(running);
    let frame = memory.reserve(capacity);
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(Into::<DerivedError>::into)?;
    let opened = ranges.range_shapes(table, Bound::Unbounded, Bound::Unbounded);
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let Some(mut range) = opened? else {
        return Ok(ControlFlow::Continue(()));
    };
    let released = frame.shrink(capacity - running);
    debug_assert!(released);
    loop {
        let next = range.next_key();
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let Some(key) = next? else {
            return Ok(ControlFlow::Continue(()));
        };
        check(crate::derived::storage::editions::namespace_of_source_key(
            key,
        )?)?;
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{FamilyDescriptor, FamilyGeneration, LAYOUT_SELECTOR_KEY, LayoutSelector};
    use precision_store::{Store, StoreWriter};
    use precision_store_redb::RedbStore;

    fn route_fixture(
        frozen_inputs: usize,
    ) -> (tempfile::TempDir, RedbStore, NamespaceId, FamilyTables) {
        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("routes.redb")).unwrap();
        let tables = FamilyTables::of(FamilyGeneration::FIRST);
        let header =
            crate::derived::tests::support::stored_header_with_frozen_inputs(frozen_inputs);
        let namespace = header.recipe.namespace().unwrap();
        let key = keys::namespace_key(namespace);
        let mut writer = store.write().unwrap();
        writer
            .put(
                STATE_TABLE,
                LAYOUT_SELECTOR_KEY,
                &LayoutSelector::first().encode(),
            )
            .unwrap();
        writer
            .put(
                STATE_TABLE,
                &FamilyDescriptor::key(FamilyGeneration::FIRST),
                &FamilyDescriptor::active(FamilyGeneration::FIRST).encode(),
            )
            .unwrap();
        writer
            .put(
                STATE_TABLE,
                &NamespaceRoute::key(&key),
                &NamespaceRoute::of(FamilyGeneration::FIRST).encode(),
            )
            .unwrap();
        writer
            .put(
                tables.namespaces().unwrap(),
                &key,
                &precision_project_format::encode_record(&header).unwrap(),
            )
            .unwrap();
        writer.commit().unwrap();
        (directory, store, namespace, tables)
    }

    #[test]
    fn a_typed_route_stop_does_not_run_reverse_checks_or_claim_a_completed_count() {
        let (_directory, store, namespace, tables) = route_fixture(0);
        let orphan = NamespaceId::new(precision_binary_model::InputIdentity::of_content(
            b"unrouted header",
        ));
        let mut writer = store.write().unwrap();
        writer
            .put(
                tables.namespaces().unwrap(),
                orphan.identity().digest(),
                b"opaque orphan evidence",
            )
            .unwrap();
        writer.commit().unwrap();
        for writing in [false, true] {
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(store.write().unwrap())
            } else {
                Box::new(store.read().unwrap())
            };
            let families = ActiveFamilies::read(&*reader).unwrap();
            let fences = Fences::read(&*reader).unwrap();
            let bounds = precision_resource_bounds::ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let mut delivered = 0;
            let stopped = visit_routed_namespaces_until(
                &*reader,
                &families,
                &fences,
                &memory,
                &|| Ok(()),
                |actual, _| {
                    delivered += 1;
                    assert_eq!(actual, namespace);
                    assert!(
                        reader
                            .get(STATE_TABLE, b"released backend guard")
                            .unwrap()
                            .is_none()
                    );
                    Ok(ControlFlow::Break(actual))
                },
            )
            .unwrap();
            assert_eq!(
                stopped,
                ControlFlow::Continue(ControlFlow::Break(namespace))
            );
            assert_eq!(delivered, 1);
            let completed = visit_routed_namespaces_until(
                &*reader,
                &families,
                &fences,
                &memory,
                &|| Ok(()),
                |_, _| Ok(ControlFlow::<NamespaceId>::Continue(())),
            );
            assert!(matches!(completed,
                Err(JournalError::Derived(DerivedError::HeaderWithoutRoute { namespace: actual })) if actual == orphan));
            assert_eq!(
                reader
                    .get(tables.namespaces().unwrap(), orphan.identity().digest())
                    .unwrap()
                    .unwrap(),
                b"opaque orphan evidence"
            );
        }
    }

    #[test]
    fn an_early_route_stop_does_not_copy_or_validate_the_next_route() {
        let (_directory, store, namespace, _) = route_fixture(0);
        let mut writer = store.write().unwrap();
        let next = [0xff; keys::NAMESPACE_KEY_LEN];
        assert!(namespace.identity().digest() < &next);
        let malformed = vec![0x7e; 256 * 1024];
        writer
            .put(STATE_TABLE, &NamespaceRoute::key(&next), &malformed)
            .unwrap();
        let families = ActiveFamilies::read(&writer).unwrap();
        let fences: Fences = Fences::default();
        let bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(17).unwrap();
        let checkpoint = || {
            // Both the caller and the visitor can use the same writer after the range guard ends.
            writer.visit(STATE_TABLE, LAYOUT_SELECTOR_KEY, &mut |_, _| {
                ControlFlow::Break(())
            })?;
            Ok(())
        };
        let allocations = allocation_counter::measure(|| {
            let stopped = visit_routed_namespaces_until(
                &writer,
                &families,
                &fences,
                &memory,
                &checkpoint,
                |actual, _| {
                    assert_eq!(actual, namespace);
                    assert_eq!(memory.retained_bytes(), 17 + ROUTE_CURSOR_BYTES);
                    Ok(ControlFlow::Break(actual))
                },
            )
            .unwrap();
            assert_eq!(
                stopped,
                ControlFlow::Continue(ControlFlow::Break(namespace))
            );
        });
        assert!(
            allocations.bytes_max < malformed.len() as u64,
            "{allocations:?}"
        );
        let refused = visit_routed_namespaces_until(
            &writer,
            &families,
            &fences,
            &memory,
            &checkpoint,
            |_, _| Ok(ControlFlow::<()>::Continue(())),
        );
        assert!(matches!(
            refused,
            Err(JournalError::NamespaceRouteRefused { .. })
        ));
        assert_eq!(memory.retained_bytes(), 17);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn route_enumeration_leaves_header_values_borrowed_and_releases_backend_guards() {
        for writing in [false, true] {
            let (_directory, store, namespace, tables) = route_fixture(10_000);
            let reader: Box<dyn StoreRead> = if writing {
                Box::new(store.write().unwrap())
            } else {
                Box::new(store.read().unwrap())
            };
            let families = ActiveFamilies::read(&*reader).unwrap();
            let mut calls = 0;
            let allocations = allocation_counter::measure(|| {
                let count = visit_routed_namespaces(
                    &*reader,
                    &families,
                    &Fences::default(),
                    |actual, family| {
                        calls += 1;
                        assert_eq!(actual, namespace);
                        assert_eq!(family.generation(), tables.generation());
                        assert_eq!(
                            reader.get(STATE_TABLE, LAYOUT_SELECTOR_KEY).unwrap_or_else(
                                |error| panic!("writer={writing} callback reentry: {error:?}")
                            ),
                            Some(LayoutSelector::first().encode().to_vec())
                        );
                        Ok(())
                    },
                )
                .unwrap();
                assert_eq!(count, 1);
            });
            assert_eq!(calls, 1);
            assert!(allocations.bytes_max <= 16 * 1024, "{allocations:?}");
            eprintln!(
                "writer={writing} route_enumeration_allocation_peak_bytes={}",
                allocations.bytes_max
            );
        }
    }

    #[test]
    fn a_fenced_header_without_a_route_is_retained_and_never_visited() {
        use crate::schema::NamespaceFence;
        let (_directory, store, namespace, tables) = route_fixture(0);
        let mut writer = store.write().unwrap();
        let key = keys::namespace_key(namespace);
        let original = writer
            .get(tables.namespaces().unwrap(), &key)
            .unwrap()
            .unwrap();
        writer
            .delete(STATE_TABLE, &NamespaceRoute::key(&key))
            .unwrap();
        writer
            .put(
                STATE_TABLE,
                &NamespaceFence::key(&key, tables.generation()),
                &NamespaceFence::of(
                    tables.generation(),
                    (key.len() + original.len()) as u64,
                    0,
                    0,
                    0,
                )
                .encode(),
            )
            .unwrap();
        let families = ActiveFamilies::read(&writer).unwrap();
        let fences = Fences::read(&writer).unwrap();
        let mut calls = 0;
        let count = visit_routed_namespaces(&writer, &families, &fences, |_, _| {
            calls += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(count, 0);
        assert_eq!(calls, 0);
        assert_eq!(
            writer.get(tables.namespaces().unwrap(), &key).unwrap(),
            Some(original)
        );
    }

    #[test]
    fn route_enumeration_preserves_exact_header_ownership_faults() {
        for fault in 0..3 {
            let (_directory, store, namespace, tables) = route_fixture(0);
            let mut writer = store.write().unwrap();
            let key = keys::namespace_key(namespace);
            match fault {
                0 => writer.delete(tables.namespaces().unwrap(), &key).unwrap(),
                1 => writer
                    .delete(STATE_TABLE, &NamespaceRoute::key(&key))
                    .unwrap(),
                2 => writer
                    .put(
                        STATE_TABLE,
                        &NamespaceRoute::key(&key),
                        &NamespaceRoute::of(FamilyGeneration::new(
                            std::num::NonZeroU64::new(2).unwrap(),
                        ))
                        .encode(),
                    )
                    .unwrap(),
                other => panic!("no fault {other}"),
            }
            let check_fault = |reader: &dyn StoreRead| {
                let families = ActiveFamilies::read(reader).unwrap();
                let mut calls = 0;
                let refused =
                    visit_routed_namespaces(reader, &families, &Fences::default(), |_, _| {
                        calls += 1;
                        Ok(())
                    })
                    .unwrap_err();
                assert_eq!(calls, 0);
                match (fault, refused) {
                    (
                        0,
                        JournalError::Derived(DerivedError::RouteWithoutHeader {
                            namespace: actual,
                        }),
                    )
                    | (
                        1,
                        JournalError::Derived(DerivedError::HeaderWithoutRoute {
                            namespace: actual,
                        }),
                    ) => assert_eq!(actual, namespace),
                    (
                        2,
                        JournalError::Derived(DerivedError::RouteToInactiveFamily {
                            namespace: actual,
                            generation,
                        }),
                    ) => {
                        assert_eq!(actual, namespace);
                        assert_eq!(generation, 2);
                    }
                    (_, other) => panic!("exact routed-header ownership fault required: {other:?}"),
                }
            };
            check_fault(&writer);
            writer.commit().unwrap();
            let snapshot = store.read().unwrap();
            assert!(snapshot.snapshot_ranges().is_some());
            check_fault(&snapshot);
        }
    }
}
