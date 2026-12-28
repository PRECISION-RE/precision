use std::cell::Cell;
use std::collections::BTreeMap;
use std::ops::{Bound, ControlFlow};

use precision_resource_bounds::{
    ResourceBound, ResourceBoundError, ResourceBounds, RunAttestation, ScopedMemory,
};
use precision_store::{
    CommitError, EntryVisitor, KeyValue, ReserveError, ReservedFill, Store, StoreError, StoreRead,
    StoreWriter, TableInspection, TableMetadataVisitor, TableName, VisitOutcome,
};

use super::*;
use crate::derived::storage::editions::tests::item_fixture::all_kinds_candidate;
use crate::derived::storage::editions::tests::raw_tables::snapshot;
use crate::derived::storage::namespace_rows::namespace_parts;
use crate::derived::storage::{WriteIntent, advance, read_root, selected_tables};
use crate::derived::tests::support::{RecordingAdmission, project, store};
use crate::derived::{
    CatalogFigure, CatalogNamespace, DERIVED_CATALOG_KEY, DerivedCatalog, DerivedError,
};
use crate::{DerivedNamespace, JournalError, NamespaceState, PendingCause};

#[cfg(feature = "native-storage-measurements")]
mod native_residency;

fn commit(writer: impl StoreWriter) -> Result<(), JournalError> {
    writer
        .commit()
        .map_err(|source| JournalError::CommitUncertain {
            sequence: None,
            source,
        })
}

fn proposed(before: &DerivedCatalog, candidate: DerivedNamespace) -> DerivedCatalog {
    let namespace = candidate.recipe.namespace().unwrap();
    let mut after = before.clone();
    let baseline = before
        .namespaces
        .get(&namespace)
        .and_then(CatalogNamespace::confirmed_content_digest);
    let mut held = CatalogNamespace::from_full(namespace, candidate).unwrap();
    if let Some(baseline) = baseline {
        held.set_confirmed_content_digest(baseline);
    }
    after.namespaces.insert(namespace, held);
    advance(&mut after).unwrap();
    after
}

#[test]
fn prior_typed_stop_prevents_catalogue_preparation_and_completion() {
    let (_directory, store, before, candidate) = baseline_catalog();
    let after = proposed(&before, divergent(&candidate));
    let original = snapshot(&store.read().unwrap());
    let bounds = ResourceBounds::default();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        let stopped = with_catalog_changes(
            store.write().unwrap(),
            CatalogWrite::builder()
                .before(&before)
                .after(&after)
                .bounds(&bounds)
                .admission(&bounds)
                .intent(WriteIntent::optional())
                .build(),
            &mut || panic!("checkpoint after the earlier stop"),
            |_writer| -> Result<(), JournalError> { panic!("completion after the earlier stop") },
        )
        .unwrap();
        assert!(stopped.is_break());
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(matches!(
        outcome,
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted
    ));
    assert_eq!(snapshot(&store.read().unwrap()), original);
}

/// The write of a divergent candidate over the stored catalogue, whose checkpoints a test stops.
struct DivergentWrite {
    _directory: tempfile::TempDir,
    store: precision_store_redb::RedbStore,
    before: DerivedCatalog,
    after: DerivedCatalog,
    namespace: precision_claims::NamespaceId,
    attestation: RunAttestation,
    bounds: ResourceBounds,
}

impl DivergentWrite {
    fn new() -> Self {
        let (directory, store, before, candidate) = baseline_catalog();
        Self {
            _directory: directory,
            store,
            after: proposed(&before, divergent(&candidate)),
            before,
            namespace: candidate.recipe.namespace().unwrap(),
            attestation: RunAttestation::default(),
            bounds: ResourceBounds::default(),
        }
    }

    fn rows(&self) -> BTreeMap<String, Vec<KeyValue>> {
        snapshot(&self.store.read().unwrap())
    }

    /// Runs the write, which commits nothing, with `checkpoint` and `complete`.
    fn run(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
        complete: impl FnOnce(),
    ) -> ControlFlow<()> {
        with_catalog_changes(
            self.store.write().unwrap(),
            CatalogWrite::builder()
                .before(&self.before)
                .after(&self.after)
                .bounds(&self.bounds)
                .admission(&self.bounds)
                .intent(WriteIntent::optional())
                .publication((self.namespace, &self.attestation))
                .build(),
            checkpoint,
            |_writer| {
                complete();
                Ok::<_, JournalError>(())
            },
        )
        .unwrap()
    }

    /// Stops the projection at the checkpoint `stop_at` and expects neither a later one, nor a completion, nor a row.
    fn assert_stopped_at(&self, stop_at: usize, original: &BTreeMap<String, Vec<KeyValue>>) {
        let reached = Cell::new(0_usize);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let stopped = self.run(
                &mut || {
                    let current = reached.get() + 1;
                    reached.set(current);
                    assert!(current <= stop_at, "checkpoint after the first stop");
                    if current == stop_at {
                        assert_eq!(capture.capture(), Ok(true));
                    }
                    Ok(())
                },
                || panic!("completion after the first stop"),
            );
            assert!(stopped.is_break());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
        assert_eq!(reached.get(), stop_at);
        assert_eq!(&self.rows(), original);
    }
}

/// The write has thousands of checkpoints and each stop runs it again, so the stops are shared between threads.
#[test]
fn each_checkpoint_stop_prevents_catalogue_completion_and_commit() {
    let write = DivergentWrite::new();
    let original = write.rows();
    let checkpoints = Cell::new(0_usize);
    let completed = write.run(
        &mut || {
            checkpoints.set(checkpoints.get() + 1);
            Ok(())
        },
        || {},
    );
    assert!(completed.is_continue());
    assert_eq!(write.rows(), original);

    let stops = 1..=checkpoints.get();
    let workers = std::thread::available_parallelism().unwrap().get();
    std::thread::scope(|scope| {
        for first in 0..workers {
            let stops = stops.clone();
            scope.spawn(move || {
                let write = DivergentWrite::new();
                let original = write.rows();
                for stop_at in stops.skip(first).step_by(workers) {
                    write.assert_stopped_at(stop_at, &original);
                }
            });
        }
    });
}

fn baseline_catalog() -> (
    tempfile::TempDir,
    precision_store_redb::RedbStore,
    DerivedCatalog,
    DerivedNamespace,
) {
    baseline_catalog_with(all_kinds_candidate())
}

fn baseline_catalog_with(
    a: DerivedNamespace,
) -> (
    tempfile::TempDir,
    precision_store_redb::RedbStore,
    DerivedCatalog,
    DerivedNamespace,
) {
    let (directory, journal) = project();
    drop(journal);
    let store = store(&directory);
    let bounds = ResourceBounds::default();
    let std::ops::ControlFlow::Continue(root) = read_root(&store.read().unwrap(), &bounds).unwrap()
    else {
        panic!("catalogue root read stopped");
    };
    let before = DerivedCatalog::builder()
        .incarnation(root.incarnation)
        .revision(root.revision)
        .namespaces(BTreeMap::new())
        .build();
    let after = proposed(&before, a.clone());
    let attestation = RunAttestation::default();
    let std::ops::ControlFlow::Continue(()) = with_catalog_changes(
        store.write().unwrap(),
        CatalogWrite::builder()
            .before(&before)
            .after(&after)
            .bounds(&bounds)
            .admission(&bounds)
            .intent(WriteIntent::optional())
            .publication((a.recipe.namespace().unwrap(), &attestation))
            .build(),
        &mut || Ok(()),
        commit,
    )
    .unwrap() else {
        panic!("catalogue fixture stopped");
    };
    (directory, store, after, a)
}

fn divergent(a: &DerivedNamespace) -> DerivedNamespace {
    divergent_without(a, a.claims.len() - 1)
}

fn divergent_without(a: &DerivedNamespace, index: usize) -> DerivedNamespace {
    let namespace = a.recipe.namespace().unwrap();
    let mut b = a.clone();
    b.claims.remove(index);
    let confirmed = namespace_parts(namespace, a).unwrap().0.content_digest;
    let observed = namespace_parts(namespace, &b).unwrap().0.content_digest;
    b.state = NamespaceState::Pending {
        cause: PendingCause::Drift {
            confirmed,
            observed,
        },
    };
    b
}

#[test]
fn changed_namespace_plan_refuses_before_allocation_or_writer_effects() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    let (_directory, store, before, candidate) = baseline_catalog();
    let after = proposed(&before, divergent(&candidate));
    let original = snapshot(&store.read().unwrap());
    let bounds = ResourceBounds::default();
    let frame = size_of::<Vec<precision_claims::NamespaceId>>() as u64;
    let admission = ResourceBounds::builder()
        .pass_memory_bytes(frame - 1)
        .build();
    let memory = precision_resource_bounds::ScopedMemory::new(&admission);
    let mut completed = false;
    let refused = with_catalog_changes_in(
        store.write().unwrap(),
        CatalogWrite::builder()
            .before(&before)
            .after(&after)
            .bounds(&bounds)
            .admission(&admission)
            .intent(WriteIntent::optional())
            .build(),
        &memory,
        &mut || Ok(()),
        |_writer| {
            completed = true;
            Ok(())
        },
    );
    assert!(
        matches!(refused, Err(JournalError::Derived(DerivedError::Bound(
        ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit, attempted }
    ))) if limit == frame - 1 && attempted == frame)
    );
    assert!(!completed);
    assert_eq!(memory.retained_bytes(), 0);
    assert_eq!(snapshot(&store.read().unwrap()), original);
}

#[test]
fn changed_namespace_traversal_orders_union_and_preserves_first_stop() {
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    let (_directory, _store, mut before, _candidate) = baseline_catalog();
    let held = before.namespaces.values().next().unwrap().clone();
    let keys = ["first", "second", "third"]
        .map(|text| NamespaceId::new(InputIdentity::of_content(text.as_bytes())));
    let mut ordered = keys;
    ordered.sort_unstable();
    before.namespaces.clear();
    before.namespaces.insert(ordered[0], held.clone());
    before.namespaces.insert(ordered[1], held.clone());
    let mut after = before.clone();
    after.namespaces.remove(&ordered[0]);
    after.namespaces.insert(ordered[2], held);
    let mut visited = Vec::new();
    assert!(
        super::changed_namespaces::visit_changed_namespaces(
            &before,
            &after,
            &mut || Ok(()),
            |namespace| {
                visited.push(namespace);
                Ok(())
            },
        )
        .unwrap()
        .is_continue()
    );
    assert_eq!(visited, [ordered[0], ordered[2]]);

    let mut checkpoints = 0;
    let mut stopped = Vec::new();
    let refusal = super::changed_namespaces::visit_changed_namespaces(
        &before,
        &after,
        &mut || {
            checkpoints += 1;
            if checkpoints == 2 {
                Err(JournalError::ResourceAdmission(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassTimeBudget,
                        limit: 1,
                        attempted: 2,
                    },
                ))
            } else {
                Ok(())
            }
        },
        |namespace| {
            stopped.push(namespace);
            Ok(())
        },
    )
    .unwrap_err();
    assert!(matches!(
        refusal,
        JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassTimeBudget,
            limit: 1,
            attempted: 2,
        })
    ));
    assert_eq!(stopped, [ordered[0]]);
}

#[test]
fn constructed_and_reloaded_metadata_measure_the_same_original_physical_payload() {
    let (_directory, store, proposed, candidate) = baseline_catalog();
    let namespace = candidate.recipe.namespace().unwrap();
    let reader = store.read().unwrap();
    let tables = super::super::tables_of(&reader, namespace).unwrap();
    let bounds = ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let ControlFlow::Continue(reloaded) =
        super::super::editions::read_namespace_metadata(&reader, &tables, namespace, &memory)
            .unwrap()
    else {
        panic!("unexpected stop")
    };
    let raw = snapshot(&reader);
    let mut physical_bytes = 0_u64;
    for table in [
        tables.items().unwrap(),
        tables.owners().unwrap(),
        tables.elements().unwrap(),
    ] {
        for row in raw.get(table.as_str()).unwrap() {
            physical_bytes += (row.key().len() + row.value().len()) as u64;
        }
    }
    assert!(physical_bytes > 0);
    assert_eq!(reloaded.bytes, physical_bytes);
    let constructed = proposed.namespaces.get(&namespace).unwrap().header();
    assert_eq!(constructed.content_digest, reloaded.content_digest);
    assert_eq!(constructed.counts, reloaded.counts);
    assert_eq!(constructed.memory, reloaded.memory);
    assert_eq!(
        constructed.bytes, physical_bytes,
        "constructed metadata must use the same physical edition keys as stored metadata"
    );
    assert_eq!(memory.retained_bytes(), 0);
}

/// Pass memory a write takes before its first effect, and in all.
struct WritePeaks {
    before_effects: u64,
    complete: u64,
}

/// Measures the publication of `namespace` that turns `before` into `after`, and abandons it.
fn write_peaks(
    store: &precision_store_redb::RedbStore,
    (before, after): (&DerivedCatalog, &DerivedCatalog),
    namespace: precision_claims::NamespaceId,
) -> WritePeaks {
    let admission = RecordingAdmission {
        bounds: ResourceBounds::builder().derived_cache_count(2).build(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let _sibling = memory.reserve(32).unwrap();
    let tables = selected_tables(&store.read().unwrap()).unwrap();
    let (inside_root, effects, before_effects) = (Cell::new(false), Cell::new(0), Cell::new(0));
    let completed = with_catalog_changes_in(
        WriteObserver {
            inner: store.write().unwrap(),
            root_table: tables.catalog().unwrap(),
            inside_root: &inside_root,
            census_tap: None,
            successor_staged: None,
            writes: &effects,
            #[cfg(feature = "native-storage-measurements")]
            reserve_probe: None,
        },
        CatalogWrite::builder()
            .before(before)
            .after(after)
            .bounds(&admission.bounds)
            .admission(&admission)
            .intent(WriteIntent::optional())
            .publication((namespace, &RunAttestation::default()))
            .build(),
        &memory,
        &mut || {
            if effects.get() == 0 {
                before_effects.set(admission.peak.get());
            }
            Ok(())
        },
        |_abandoned| Ok(()),
    );
    assert!(completed.unwrap().is_continue());
    assert!(effects.get() > 0);
    WritePeaks {
        before_effects: before_effects.get(),
        complete: admission.peak.get(),
    }
}

fn assert_second_production_refused(
    writer: impl StoreWriter,
    before: &DerivedCatalog,
    after: &DerivedCatalog,
    namespace: precision_claims::NamespaceId,
) {
    let bounds = ResourceBounds::builder().derived_cache_count(1).build();
    let completion = Cell::new(false);
    let refused = with_catalog_changes(
        writer,
        CatalogWrite::builder()
            .before(before)
            .after(after)
            .bounds(&bounds)
            .admission(&bounds)
            .intent(WriteIntent::optional())
            .publication((namespace, &RunAttestation::default()))
            .build(),
        &mut || Ok(()),
        |writer| {
            completion.set(true);
            commit(writer)
        },
    );
    assert!(
        matches!(refused, Err(JournalError::Derived(DerivedError::CatalogOverLimit(refusal)))
        if refusal.figure == CatalogFigure::Namespaces && refusal.before == 1 && refusal.attempted == 2)
    );
    assert!(!completion.get());
}

#[test]
fn physical_count_one_refuses_the_second_production_before_any_effect_and_two_admits_it() {
    let (_directory, store, before, a) = baseline_catalog();
    let b = divergent(&a);
    let after = proposed(&before, b);
    let original = snapshot(&store.read().unwrap());
    let attestation = RunAttestation::default();
    let tables = selected_tables(&store.read().unwrap()).unwrap();
    let inside_root = Cell::new(false);
    let write_count = Cell::new(0);
    let observe = |writer| WriteObserver {
        inner: writer,
        root_table: tables.catalog().unwrap(),
        inside_root: &inside_root,
        census_tap: None,
        successor_staged: None,
        writes: &write_count,
        #[cfg(feature = "native-storage-measurements")]
        reserve_probe: None,
    };
    assert_second_production_refused(
        observe(store.write().unwrap()),
        &before,
        &after,
        a.recipe.namespace().unwrap(),
    );
    assert_eq!(write_count.get(), 0);
    assert_eq!(snapshot(&store.read().unwrap()), original);

    let peaks = write_peaks(&store, (&before, &after), a.recipe.namespace().unwrap());
    assert_eq!(snapshot(&store.read().unwrap()), original);
    for (pass_limit, fits) in [(peaks.before_effects - 1, false), (peaks.complete, true)] {
        let admission = RecordingAdmission {
            bounds: ResourceBounds::builder()
                .derived_cache_count(2)
                .pass_memory_bytes(pass_limit)
                .build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let outcome = with_catalog_changes_in(
            observe(store.write().unwrap()),
            CatalogWrite::builder()
                .before(&before)
                .after(&after)
                .bounds(&admission.bounds)
                .admission(&admission)
                .intent(WriteIntent::optional())
                .publication((a.recipe.namespace().unwrap(), &attestation))
                .build(),
            &memory,
            &mut || Ok(()),
            |writer| {
                assert!(fits, "completion after the pass-memory refusal");
                let staged = snapshot(&writer);
                commit(writer)?;
                Ok(staged)
            },
        );
        let reader = store.read().unwrap();
        if fits {
            let ControlFlow::Continue(staged) = outcome.unwrap() else {
                panic!("catalogue publication stopped");
            };
            let ControlFlow::Continue(root) = read_root(&reader, &admission.bounds).unwrap() else {
                panic!("catalogue root read stopped");
            };
            assert_eq!(root.namespace_count, 1);
            assert_eq!(root.revision, after.revision);
            assert_ne!(staged, original);
            assert_eq!(snapshot(&reader), staged);
            assert!(write_count.get() > 0);
            assert!(admission.peak.get() <= pass_limit);
            eprintln!(
                "complete_catalogue_workspace_peak={} limit={pass_limit}",
                admission.peak.get()
            );
        } else {
            assert!(
                matches!(
                    &outcome,
                    Err(JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit,
                        attempted,
                    }))) if (*limit, *attempted) == (pass_limit, peaks.before_effects)
                ),
                "{outcome:?}"
            );
            assert_eq!(write_count.get(), 0);
            assert_eq!(snapshot(&reader), original);
            eprintln!(
                "catalogue_prewrite_memory_refusal={:?} limit={pass_limit}",
                outcome.map(|_| ())
            );
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

/// Physical measures of the store `reader` sees.
fn physical(reader: &impl StoreRead) -> crate::derived::usage::Measures {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    crate::derived::usage::physical_measures(reader, &memory, &|| Ok(()), None, &[])
        .unwrap()
        .continue_value()
        .expect("the physical census completed")
}

/// Bytes of every key and value of `image`.
fn raw_bytes(image: &BTreeMap<String, Vec<KeyValue>>) -> u64 {
    image
        .values()
        .flatten()
        .map(|row| (row.key().len() + row.value().len()) as u64)
        .sum()
}

#[test]
fn drift_byte_admission_matches_the_staged_and_reopened_physical_catalogue() {
    let (directory, backend, before, a) = baseline_catalog();
    let after = proposed(&before, divergent(&a));
    let namespace = a.recipe.namespace().unwrap();
    let reader = backend.read().unwrap();
    let original = snapshot(&reader);
    let pre = physical(&reader);
    drop(reader);
    let attestation = RunAttestation::default();
    let bounds = ResourceBounds::default();
    let ControlFlow::Continue((post, staged)) = with_catalog_changes(
        backend.write().unwrap(),
        CatalogWrite::builder()
            .before(&before)
            .after(&after)
            .bounds(&bounds)
            .admission(&bounds)
            .intent(WriteIntent::optional())
            .publication((namespace, &attestation))
            .build(),
        &mut || Ok(()),
        |writer| Ok((physical(&writer), snapshot(&writer))),
    )
    .unwrap() else {
        panic!("the unrestricted witness stopped");
    };
    assert_eq!(snapshot(&backend.read().unwrap()), original);
    assert_eq!((pre.namespaces, post.namespaces), (1, 2));
    assert_eq!(
        post.bytes - pre.bytes,
        raw_bytes(&staged) - raw_bytes(&original)
    );
    let before_reserved = pre.output().unwrap() + pre.reserve;
    let after_reserved = post.output().unwrap() + post.reserve;
    assert!(after_reserved > before_reserved);

    let tables = selected_tables(&backend.read().unwrap()).unwrap();
    for (limit, fits) in [
        (0, false),
        (after_reserved - 1, false),
        (after_reserved, true),
    ] {
        let bounds = ResourceBounds::builder()
            .derived_cache_size_bytes(limit)
            .build();
        let inside_root = Cell::new(false);
        let write_count = Cell::new(0);
        let writer = WriteObserver {
            inner: backend.write().unwrap(),
            root_table: tables.catalog().unwrap(),
            inside_root: &inside_root,
            census_tap: None,
            successor_staged: None,
            writes: &write_count,
            #[cfg(feature = "native-storage-measurements")]
            reserve_probe: None,
        };
        let result = with_catalog_changes(
            writer,
            CatalogWrite::builder()
                .before(&before)
                .after(&after)
                .bounds(&bounds)
                .admission(&bounds)
                .intent(WriteIntent::optional())
                .publication((namespace, &attestation))
                .build(),
            &mut || Ok(()),
            |writer| {
                assert!(fits, "writer reached completion above the byte limit");
                assert_eq!(physical(&writer), post);
                assert_eq!(snapshot(&writer), staged);
                commit(writer)
            },
        );
        if fits {
            assert!(result.unwrap().is_continue());
            assert!(write_count.get() > 0);
        } else {
            let Err(JournalError::Derived(DerivedError::CatalogOverLimit(refusal))) = result else {
                panic!("expected the physical byte refusal at {limit}: {result:?}");
            };
            assert_eq!(refusal.figure, CatalogFigure::ReservedBytes);
            assert_eq!(refusal.configured_limit, limit);
            assert_eq!(refusal.ceiling, limit.max(before_reserved));
            assert_eq!(refusal.before, before_reserved);
            assert_eq!(refusal.attempted, after_reserved);
            assert_eq!(write_count.get(), 0);
            assert_eq!(snapshot(&backend.read().unwrap()), original);
        }
    }

    drop(backend);
    let reopened = store(&directory);
    let reader = reopened.read().unwrap();
    assert_eq!(physical(&reader), post);
    assert_eq!(snapshot(&reader), staged);
}

#[test]
fn the_result_of_a_borrowed_root_read_is_admitted_inside_the_store_visit() {
    use crate::derived::storage::catalog_root::ReservedCatalogRoot;

    let (_directory, store, _, _) = baseline_catalog();
    let inside = Cell::new(false);
    let tables = selected_tables(&store.read().unwrap()).unwrap();
    let reader = WriteObserver {
        inner: store.read().unwrap(),
        root_table: tables.catalog().unwrap(),
        inside_root: &inside,
        census_tap: None,
        successor_staged: None,
        writes: &Cell::new(0),
        #[cfg(feature = "native-storage-measurements")]
        reserve_probe: None,
    };
    let read = |limit| {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let entry = Cell::new(None);
        let result = ReservedCatalogRoot::read_stored_checked(&reader, &memory, &|| {
            if inside.get() && entry.get().is_none() {
                entry.set(Some(memory.retained_bytes()));
            }
            Ok(())
        })
        .map(|flow| flow.map_continue(|root| size_of_val(&root) as u64));
        assert_eq!(memory.retained_bytes(), 0);
        (
            entry.get().expect("a borrowed visit of the catalogue root"),
            result,
        )
    };
    let (entry, measured) = read(ResourceBounds::default().limit(ResourceBound::PassMemory));
    let bytes = measured
        .unwrap()
        .continue_value()
        .expect("root read completed");
    let limit = entry + bytes - 1;
    let (before, refused) = read(limit);
    assert_eq!(before, entry);
    assert!(matches!(
        refused,
        Err(JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: configured,
            attempted,
        }))) if (configured, attempted) == (limit, entry + bytes)
    ));
}

#[test]
fn committed_root_refusal_releases_the_original_account_before_any_write() {
    let (_directory, store, before, a) = baseline_catalog();
    let after = proposed(&before, divergent(&a));
    let original = snapshot(&store.read().unwrap());
    let writer = store.write().unwrap();
    let tables = selected_tables(&writer).unwrap();
    let inside_root = Cell::new(false);
    let first_root_checkpoint = Cell::new(None);
    let write_count = Cell::new(0);
    let observer = WriteObserver {
        inner: writer,
        root_table: tables.catalog().unwrap(),
        inside_root: &inside_root,
        census_tap: None,
        successor_staged: None,
        writes: &write_count,
        #[cfg(feature = "native-storage-measurements")]
        reserve_probe: None,
    };
    let attestation = RunAttestation::default();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let outcome = with_catalog_changes_in(
        observer,
        CatalogWrite::builder()
            .before(&before)
            .after(&after)
            .bounds(&bounds)
            .admission(&bounds)
            .intent(WriteIntent::optional())
            .publication((a.recipe.namespace().unwrap(), &attestation))
            .build(),
        &memory,
        &mut || {
            if inside_root.get() {
                let live = memory.retained_bytes();
                if let Some(entered) = first_root_checkpoint.get() {
                    if live > entered {
                        return Err(JournalError::ResourceAdmission(
                            ResourceBoundError::LimitReached {
                                bound: ResourceBound::PassTimeBudget,
                                limit: 17,
                                attempted: 18,
                            },
                        ));
                    }
                } else {
                    first_root_checkpoint.set(Some(live));
                }
            }
            Ok(())
        },
        |_| -> Result<(), JournalError> { panic!("completion after the committed root refused") },
    );
    assert!(matches!(
        outcome,
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 17,
                attempted: 18,
            }
        ))
    ));
    assert_eq!(write_count.get(), 0);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    assert_eq!(snapshot(&store.read().unwrap()), original);
}

#[test]
fn a_committed_census_refusal_wins_before_mutation() {
    let (_directory, store, before, baseline) = baseline_catalog();
    let after = proposed(&before, divergent(&baseline));
    let original = snapshot(&store.read().unwrap());
    let writer = store.write().unwrap();
    let tables = selected_tables(&writer).unwrap();
    let inside_root = Cell::new(false);
    let inside_census = Cell::new(false);
    let write_count = Cell::new(0);
    let observer = WriteObserver {
        inner: writer,
        root_table: tables.catalog().unwrap(),
        inside_root: &inside_root,
        census_tap: Some((tables.items().unwrap(), &inside_census)),
        successor_staged: None,
        writes: &write_count,
        #[cfg(feature = "native-storage-measurements")]
        reserve_probe: None,
    };
    let attestation = RunAttestation::default();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let refused = Cell::new(false);
    let result = with_catalog_changes_in(
        observer,
        CatalogWrite::builder()
            .before(&before)
            .after(&after)
            .bounds(&bounds)
            .admission(&bounds)
            .intent(WriteIntent::optional())
            .publication((baseline.recipe.namespace().unwrap(), &attestation))
            .build(),
        &memory,
        &mut || {
            assert!(!refused.get(), "checkpoint after the census refusal");
            if inside_census.get() {
                refused.set(true);
                return Err(JournalError::ResourceAdmission(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassTimeBudget,
                        limit: 19,
                        attempted: 20,
                    },
                ));
            }
            Ok(())
        },
        |_| -> Result<(), JournalError> { panic!("completion after the census refused") },
    );
    assert!(refused.get());
    assert!(matches!(
        result,
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 19,
                attempted: 20,
            }
        ))
    ));
    assert_eq!(write_count.get(), 0);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    assert_eq!(snapshot(&store.read().unwrap()), original);
}

#[test]
fn a_staged_isolation_census_refusal_rolls_back_the_successor() {
    let (directory, backend, _, _) = baseline_catalog();
    let original = snapshot(&backend.read().unwrap());
    let writer = backend.write().unwrap();
    let tables = selected_tables(&writer).unwrap();
    let inside_root = Cell::new(false);
    let inside_census = Cell::new(false);
    let successor_staged = Cell::new(false);
    let write_count = Cell::new(0);
    let mut observer = WriteObserver {
        inner: writer,
        root_table: tables.catalog().unwrap(),
        inside_root: &inside_root,
        census_tap: Some((tables.items().unwrap(), &inside_census)),
        successor_staged: Some(&successor_staged),
        writes: &write_count,
        #[cfg(feature = "native-storage-measurements")]
        reserve_probe: None,
    };
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let refused = Cell::new(false);
    let result = crate::derived::storage::isolate_generations(
        &mut observer,
        &[tables.generation()],
        &[],
        &bounds,
        &memory,
        &|| {
            assert!(!refused.get(), "checkpoint after the staged census refusal");
            if successor_staged.get() && inside_census.get() {
                refused.set(true);
                return Err(JournalError::ResourceAdmission(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassTimeBudget,
                        limit: 25,
                        attempted: 26,
                    },
                ));
            }
            Ok(())
        },
        None,
    );
    assert!(refused.get());
    assert!(matches!(
        result,
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 25,
                attempted: 26,
            }
        ))
    ));
    assert!(successor_staged.get());
    assert!(write_count.get() > 0);
    assert_ne!(snapshot(&observer.inner), original);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    drop(observer);
    drop(backend);
    assert_eq!(snapshot(&store(&directory).read().unwrap()), original);
}

struct WriteObserver<'a, W> {
    inner: W,
    root_table: TableName<'a>,
    inside_root: &'a Cell<bool>,
    census_tap: Option<(TableName<'a>, &'a Cell<bool>)>,
    successor_staged: Option<&'a Cell<bool>>,
    writes: &'a Cell<usize>,
    #[cfg(feature = "native-storage-measurements")]
    reserve_probe: Option<&'a native_residency::ReserveProbe>,
}

impl<W: StoreRead> StoreRead for WriteObserver<'_, W> {
    fn has_stable_read_view(&self) -> bool {
        self.inner.has_stable_read_view()
    }

    fn visit_table_metadata(
        &self,
        visitor: &mut TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit_table_metadata(visitor)
    }

    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        if table == self.root_table && key == DERIVED_CATALOG_KEY {
            return self.inner.visit(table, key, &mut |key, value| {
                self.inside_root.set(true);
                let outcome = visitor(key, value);
                self.inside_root.set(false);
                outcome
            });
        }
        self.inner.visit(table, key, visitor)
    }

    fn visit_range(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        if let Some((census_table, inside)) = self.census_tap
            && table == census_table
            && start == Bound::Included(&[][..])
            && end == Bound::Unbounded
        {
            let mut stopped = false;
            let outcome = self
                .inner
                .visit_range(table, start, end, &mut |key, value| {
                    inside.set(true);
                    let row = visitor(key, value);
                    inside.set(false);
                    stopped = row.is_break();
                    row
                })?;
            return if stopped {
                Err(StoreError::Busy)
            } else {
                Ok(outcome)
            };
        }
        self.inner.visit_range(table, start, end, visitor)
    }

    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.inner.visit_last(table, visitor)
    }

    fn get(&self, table: TableName<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(table, key)
    }

    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.inner.scan_from(table, start, limit)
    }

    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.inner.scan_range(table, start, end, limit)
    }

    fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        self.inner.last(table)
    }

    fn inspect_table(&self, table: TableName<'_>) -> Result<TableInspection, StoreError> {
        self.inner.inspect_table(table)
    }
}

impl<W: StoreWriter> StoreWriter for WriteObserver<'_, W> {
    fn put(&mut self, table: TableName<'_>, key: &[u8], value: &[u8]) -> Result<(), StoreError> {
        self.writes.set(self.writes.get() + 1);
        self.inner.put(table, key, value)?;
        if let Some(staged) = self.successor_staged
            && table != self.root_table
            && key == DERIVED_CATALOG_KEY
        {
            staged.set(true);
        }
        Ok(())
    }

    fn delete(&mut self, table: TableName<'_>, key: &[u8]) -> Result<(), StoreError> {
        self.writes.set(self.writes.get() + 1);
        self.inner.delete(table, key)
    }

    fn drop_table(&mut self, table: TableName<'_>) -> Result<(), StoreError> {
        self.writes.set(self.writes.get() + 1);
        self.inner.drop_table(table)
    }

    fn reserve<E: std::error::Error + 'static>(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
        length: usize,
        emit: impl FnOnce(&mut ReservedFill<'_>) -> Result<ControlFlow<()>, E>,
    ) -> Result<ControlFlow<()>, ReserveError<E>> {
        self.writes.set(self.writes.get() + 1);
        #[cfg(feature = "native-storage-measurements")]
        if let Some(probe) = self.reserve_probe {
            return probe.observe(length, || {
                self.inner.reserve(table, key, length, |fill| {
                    let mut result = None;
                    // The allocation probe surrounds the backend, excluding the application's emitter.
                    allocation_counter::opt_out(|| result = Some(emit(fill)));
                    result.expect("the emitter ran")
                })
            });
        }
        self.inner.reserve(table, key, length, emit)
    }

    fn commit(self) -> Result<(), CommitError> {
        self.writes.set(self.writes.get() + 1);
        self.inner.commit()
    }
}

#[test]
fn completion_failure_discards_source_roles_routes_and_root_of_the_global_proposal() {
    let (_directory, store, before, a) = baseline_catalog();
    let after = proposed(&before, divergent(&a));
    let original = snapshot(&store.read().unwrap());
    let attestation = RunAttestation::default();
    let bounds = ResourceBounds::default();
    let refused = with_catalog_changes(
        store.write().unwrap(),
        CatalogWrite::builder()
            .before(&before)
            .after(&after)
            .bounds(&bounds)
            .admission(&bounds)
            .intent(WriteIntent::optional())
            .publication((a.recipe.namespace().unwrap(), &attestation))
            .build(),
        &mut || Ok(()),
        |_writer| Err::<(), _>(JournalError::NamespaceRouteMissing),
    );
    assert!(matches!(refused, Err(JournalError::NamespaceRouteMissing)));
    assert_eq!(snapshot(&store.read().unwrap()), original);
}
