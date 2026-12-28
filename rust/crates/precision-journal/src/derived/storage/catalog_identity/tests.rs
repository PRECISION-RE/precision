use super::*;
use precision_project_format::encode_identity;
use precision_store::{Store, StoreWriter};

#[test]
fn streaming_hash_admission_preserves_the_original_sibling_at_the_exact_boundary() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    let required = crate::derived::view_identity::CENSUS_HASH_BYTES;
    for sibling_bytes in [0, 1] {
        let limit = required - 1 + sibling_bytes;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(sibling_bytes).unwrap();
        let refused = crate::derived::view_identity::census_identity_with_checkpoint(
            &SelectedAnalysisSet::default(),
            &memory,
            &|| Ok(()),
            |_| panic!("unadmitted catalogue census"),
        );
        assert!(
            matches!(refused, Err(JournalError::Derived(DerivedError::Bound(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
        ))) if actual == limit && attempted == required + sibling_bytes)
        );
        assert_eq!(memory.retained_bytes(), sibling_bytes);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn metadata_and_revision_reads_share_the_empty_census_identity_on_readers_and_writers() {
    let (_directory, store, expected, _) =
        crate::derived::tests::support::pending_header_catalogue(0);
    for writing in [false, true] {
        if writing {
            assert_same_view(&store.write().unwrap(), &expected);
        } else {
            assert_same_view(&store.read().unwrap(), &expected);
        }
    }
}

fn assert_same_view(reader: &impl StoreRead, expected: &CatalogRoot) {
    let bounds = ResourceBounds::default();
    let selected = SelectedAnalysisSet::default();
    let ControlFlow::Continue(read) = super::super::catalog_view::read_catalog_view(
        reader,
        &crate::derived::header_only_parts(),
        &selected,
        &bounds,
    )
    .unwrap() else {
        panic!("catalogue view stopped");
    };
    let ControlFlow::Continue((root, identity, sole)) =
        read_catalog_identity(reader, &selected, &bounds).unwrap()
    else {
        panic!("catalogue census stopped")
    };
    assert_eq!(root, *expected);
    assert_eq!(sole.is_some(), reader.has_stable_read_view());
    assert_eq!(read.catalog.incarnation, root.incarnation);
    assert_eq!(read.catalog.revision, root.revision);
    assert_eq!(read.catalog.namespaces.len(), 1);
    assert!(read.catalog.unverified.is_empty());
    assert_eq!(read.view, identity);
    assert_eq!(
        identity,
        InputIdentity::of_content(
            &encode_identity(&Vec::<precision_claims::SelectedAnalysis>::new()).unwrap()
        )
    );
}

#[test]
fn neutral_census_stop_prevents_later_namespace_visits_and_releases_its_grants() {
    let (_directory, store, _, _) = crate::derived::tests::support::pending_header_catalogue(0);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut calls = 0;
    let outcome = census_identity_with_plan(
        &store.read().unwrap(),
        &SelectedAnalysisSet::default(),
        &memory,
        &|| Ok(()),
        true,
        &mut Some(&mut |_| Ok(ControlFlow::Continue(()))),
        &mut |_, _, verified| {
            assert!(verified);
            calls += 1;
            Ok(ControlFlow::Break(()))
        },
    )
    .unwrap();
    assert!(matches!(outcome, ControlFlow::Break(())));
    assert_eq!(calls, 1);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_selection_stop_precedes_singleton_route_admission() {
    let (_directory, store, root, _) = crate::derived::tests::support::pending_header_catalogue(0);
    let bounds = ResourceBounds::builder().pass_memory_bytes(128).build();
    let memory = ScopedMemory::new(&bounds);
    let checkpoints = std::cell::Cell::new(0);
    let mut observer = |_| panic!("unverified outcome after selection stopped");
    let refused = collect_single_catalogue(
        &store.read().unwrap(),
        &SelectedAnalysisSet::default(),
        root.namespace_count,
        &memory,
        &|| {
            checkpoints.set(checkpoints.get() + 1);
            if checkpoints.get() == 2 {
                return Err(DerivedError::RevisionExhausted.into());
            }
            Ok(())
        },
        &mut Some(&mut observer),
        &mut |_, _, _| panic!("namespace visited after selection stopped"),
    );
    assert!(matches!(
        refused,
        Err(JournalError::Derived(DerivedError::RevisionExhausted))
    ));
    assert_eq!(checkpoints.get(), 2);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn the_original_callback_error_releases_hash_and_root_frames_without_certifying_completion() {
    let (_directory, store, _, _) = crate::derived::tests::support::pending_header_catalogue(0);
    assert_callback_failure(&store.read().unwrap());
    assert_callback_failure(&store.write().unwrap());
}

fn assert_callback_failure(reader: &impl StoreRead) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut calls = 0;
    let refused = census_identity_in(
        reader,
        &SelectedAnalysisSet::default(),
        &memory,
        |entry| panic!("unexpected outcome: {entry:?}"),
        |_, _| {
            calls += 1;
            let live = 32
                + crate::derived::view_identity::CENSUS_HASH_BYTES
                + size_of::<ReservedCatalogRoot<'_, '_, ResourceBounds>>() as u64;
            assert!(memory.retained_bytes() >= live);
            Err(DerivedError::RevisionExhausted.into())
        },
    );
    assert!(matches!(
        refused,
        Err(JournalError::Derived(DerivedError::RevisionExhausted))
    ));
    assert_eq!(calls, 1);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn an_empty_outcome_stream_still_requires_the_final_root_count_check() {
    let (_directory, store, mut root, _) =
        crate::derived::tests::support::pending_header_catalogue(0);
    root.namespace_count = 2;
    let mut writer = store.write().unwrap();
    writer
        .put(
            crate::derived::DERIVED_CATALOG_TABLE,
            crate::derived::DERIVED_CATALOG_KEY,
            &precision_project_format::encode_record(&root).unwrap(),
        )
        .unwrap();
    assert!(matches!(
        read_catalog_identity(
            &writer,
            &SelectedAnalysisSet::default(),
            &ResourceBounds::default()
        ),
        Err(JournalError::Derived(
            DerivedError::NamespaceCountMismatch {
                expected: 2,
                actual: 1
            }
        ))
    ));
}

#[test]
fn a_numeric_emission_stop_never_visits_the_next_outcome() {
    let first = NamespaceUnverified {
        namespace: NamespaceId::new(InputIdentity::of_content(b"numeric-stop")),
        operation: crate::UnverifiedOperation::AttestationRow,
        limit: 100,
        figure: crate::UnverifiedFigure::Exact(u64::MAX),
    };
    let mut calls = 0;
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let refused = crate::derived::view_identity::census_identity_with_checkpoint(
        &SelectedAnalysisSet::default(),
        &memory,
        &|| Ok(()),
        |emit| {
            for entry in [first, first] {
                calls += 1;
                if emit(entry)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
            Ok(ControlFlow::Continue(()))
        },
    );
    assert!(matches!(
        refused,
        Err(JournalError::Emission(
            precision_project_format::EmissionError::UnsafeInteger {
                negative: false,
                magnitude: u64::MAX,
            }
        ))
    ));
    assert_eq!(calls, 1);
    assert_eq!(memory.retained_bytes(), 0);
}
