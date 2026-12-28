use std::cell::Cell;

use precision_binary_model::InputIdentity;
use precision_project_format::{GrammarError, encode_record};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};

use super::*;
use crate::Sequence;
use crate::derived::FamilyTables;
use crate::derived::tests::support::{RecordingAdmission, pending_header_catalogue};
use crate::schema::FamilyGeneration;

mod source_scratch_refusal;

fn root() -> CatalogRoot {
    CatalogRoot {
        incarnation: InputIdentity::of_content(b"retained scalar root"),
        revision: Sequence::new(u64::MAX),
        namespace_count: 7,
        cumulative_bytes: 4096,
    }
}

#[test]
fn census_root_keeps_exact_facts_at_compact_and_wide_boundaries() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let narrow = u64::from(u16::MAX);
    let wide_bytes = u64::from(u32::MAX);
    for (revision, count, bytes, fits) in [
        (narrow, narrow, wide_bytes, true),
        (narrow + 1, narrow, wide_bytes, false),
        (narrow, narrow + 1, wide_bytes, false),
        (narrow, narrow, wide_bytes + 1, false),
    ] {
        let expected = CatalogRoot {
            revision: Sequence::new(revision),
            namespace_count: count,
            cumulative_bytes: bytes,
            ..root()
        };
        let source = encode_record(&expected).unwrap();
        let ControlFlow::Continue(root) =
            ReservedCatalogRoot::read_source_checked(&source, &memory, &|| Ok(())).unwrap()
        else {
            panic!("the checked root stopped");
        };
        match root.into_small_census() {
            Ok(compact) => {
                assert!(fits);
                assert_eq!(memory.retained_bytes(), 32 + size_of_val(&compact) as u64);
                assert_eq!(
                    compact.into_inner().unwrap().continue_value(),
                    Some(expected)
                );
            }
            Err(wide) => {
                assert!(!fits);
                assert_eq!(memory.retained_bytes(), 32 + size_of_val(&wide) as u64);
                assert_eq!(wide.into_inner(), expected);
            }
        }
        assert_eq!(memory.retained_bytes(), 32);
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn checked_root_preserves_the_original_checkpoint_and_sibling_grant() {
    let bytes = encode_record(&root()).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let source_calls = Cell::new(0);
    assert!(
        precision_project_format::SourceDocument::parse_checked(&bytes, &memory, &|| {
            source_calls.set(source_calls.get() + 1);
            Ok::<(), JournalError>(())
        })
        .unwrap()
        .is_continue()
    );
    let actual_calls = Cell::new(0);
    assert!(
        ReservedCatalogRoot::read_source_checked(&bytes, &memory, &|| {
            actual_calls.set(actual_calls.get() + 1);
            Ok(())
        })
        .unwrap()
        .is_continue()
    );
    assert_eq!(actual_calls.get(), source_calls.get() + 2);
    assert_eq!(memory.retained_bytes(), 32);
    for stopped_at in [2, 3, 4, actual_calls.get() - 1, actual_calls.get()] {
        let calls = Cell::new(0);
        let failure = ReservedCatalogRoot::read_source_checked(&bytes, &memory, &|| {
            calls.set(calls.get() + 1);
            if calls.get() == stopped_at {
                Err(JournalError::ResourceAdmission(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassTimeBudget,
                        limit: 0,
                        attempted: 1,
                    },
                ))
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert!(matches!(
            failure,
            JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 0,
                attempted: 1,
            })
        ));
        assert_eq!(calls.get(), stopped_at);
        assert_eq!(memory.retained_bytes(), 32);
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_late_checkpoint_precedes_a_short_stored_root_syntax_error() {
    let bytes =
        b"{\"cumulative_bytes\":0,\"incarnation\":\"wrong\",\"namespace_count\":0,\"revision\":}";
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let calls = Cell::new(0);
    let failure = ReservedCatalogRoot::read_source_checked(bytes, &memory, &|| {
        calls.set(calls.get() + 1);
        if calls.get() == 3 {
            return Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 7,
                    attempted: 8,
                },
            ));
        }
        Ok(())
    })
    .unwrap_err();
    assert!(matches!(
        failure,
        JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassTimeBudget,
            limit: 7,
            attempted: 8,
        })
    ));
    assert_eq!(calls.get(), 3);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn the_checked_stored_root_fits_at_the_measured_original_account_boundary() {
    let (_directory, store, expected, _) = pending_header_catalogue(0);
    let reader = store.read().unwrap();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::builder().pass_memory_bytes(4096).build(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let ControlFlow::Continue(measured) =
        ReservedCatalogRoot::read_stored_checked(&reader, &memory, &|| Ok(())).unwrap()
    else {
        panic!("stored root stopped");
    };
    assert_eq!(measured.root(), &expected);
    assert_eq!(memory.retained_bytes(), 32 + size_of_val(&measured) as u64);
    drop(measured);
    assert_eq!(memory.retained_bytes(), 32);

    let minimum = admission.peak.get();
    assert!(minimum <= 432, "checked root peaked at {minimum} bytes");
    for limit in [minimum - 1, minimum] {
        let boundary = RecordingAdmission {
            bounds: ResourceBounds::builder().pass_memory_bytes(limit).build(),
            peak: Cell::new(0),
        };
        let memory = ScopedMemory::new(&boundary);
        let _sibling = memory.reserve(32).unwrap();
        match ReservedCatalogRoot::read_stored_checked(&reader, &memory, &|| Ok(())) {
            Ok(ControlFlow::Continue(root)) if limit == minimum => {
                assert_eq!(root.root(), &expected);
                assert_eq!(memory.retained_bytes(), 32 + size_of_val(&root) as u64);
            }
            Err(JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: actual,
                attempted,
            }))) if limit < minimum => {
                assert_eq!((actual, attempted), (limit, minimum));
            }
            other => panic!("unexpected checked root result at {limit} bytes: {other:?}"),
        }
        assert_eq!(memory.retained_bytes(), 32);
    }
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn nested_root_source_scratch_obeys_the_original_provider_stop() {
    use source_scratch_refusal::SourceScratchRefusal;

    let bytes = encode_record(&root()).unwrap();
    let fixed_bytes = (size_of::<ReservedCatalogRoot<'_, '_, SourceScratchRefusal>>()
        + size_of::<CatalogRoot>()) as u64;
    let admission = SourceScratchRefusal::builder()
        .fixed_bytes(fixed_bytes)
        .reached(Cell::new(false))
        .build();
    let memory = ScopedMemory::new(&admission);
    let refusal = ReservedCatalogRoot::read_source(&bytes, &memory).unwrap_err();
    assert!(admission.reached.get());
    assert!(
        matches!(
            refusal,
            DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 0,
                attempted: 1,
            })
        ),
        "{refusal:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn two_completed_root_results_keep_their_original_grants_with_a_live_sibling() {
    let expected = root();
    let bytes = encode_record(&expected).unwrap();
    let admission = RecordingAdmission {
        bounds: ResourceBounds::builder().pass_memory_bytes(4096).build(),
        peak: Cell::new(0),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let result_bytes = size_of::<ReservedCatalogRoot<'_, '_, RecordingAdmission>>() as u64;
    let allocations = allocation_counter::measure(|| {
        let ControlFlow::Continue(first) =
            ReservedCatalogRoot::read_source(&bytes, &memory).unwrap()
        else {
            panic!("first root projection stopped");
        };
        assert_eq!(first.root(), &expected);
        assert_eq!(memory.retained_bytes(), 32 + result_bytes);
        let ControlFlow::Continue(second) =
            ReservedCatalogRoot::read_source(&bytes, &memory).unwrap()
        else {
            panic!("second root projection stopped");
        };
        assert_eq!(second.root(), &expected);
        assert_eq!(memory.retained_bytes(), 32 + 2 * result_bytes);
        drop(first);
        assert_eq!(memory.retained_bytes(), 32 + result_bytes);
        assert_eq!(second.root().revision, Sequence::new(u64::MAX));
        drop(second);
        assert_eq!(memory.retained_bytes(), 32);
    });
    eprintln!(
        "retained_root_result_bytes={result_bytes} source_workspace_peak={} heap_peak={}",
        admission.peak.get(),
        allocations.bytes_max
    );
    assert!(allocations.bytes_max < 4096);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn exact_original_account_admission_and_malformed_source_keep_distinct_causes() {
    let bytes = encode_record(&root()).unwrap();
    let result_bytes = size_of::<ReservedCatalogRoot<'_, '_, ResourceBounds>>();
    let parse_bytes = super::super::literal_scratch_bytes()
        + size_of::<MemoryReservation<'_, '_, ResourceBounds>>();
    let minimum = (result_bytes + parse_bytes) as u64;
    for limit in [minimum - 1, minimum] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let attempted = ReservedCatalogRoot::read_source(&bytes, &memory);
        if limit == minimum {
            let ControlFlow::Continue(held) = attempted.unwrap() else {
                panic!("root projection stopped");
            };
            assert_eq!(held.root(), &root());
            assert_eq!(memory.retained_bytes(), result_bytes as u64);
        } else {
            assert!(matches!(attempted,
                Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit: actual_limit, attempted,
                })) if actual_limit == limit && attempted == minimum));
        }
        assert_eq!(memory.retained_bytes(), 0);
    }
    let bounds = ResourceBounds::builder().pass_memory_bytes(minimum).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(1).unwrap();
    assert!(matches!(ReservedCatalogRoot::read_source(&bytes, &memory),
        Err(DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit, attempted,
        })) if limit == minimum && attempted == minimum + 1));
    assert_eq!(memory.retained_bytes(), 1);
    drop(sibling);
    let failure = ReservedCatalogRoot::read_source(b"{", &memory).unwrap_err();
    assert!(
        matches!(failure, DerivedError::StoredSource(_)),
        "{failure:?}"
    );
    let mut cause: &(dyn std::error::Error + 'static) = &failure;
    loop {
        if let Some(grammar) = cause.downcast_ref::<GrammarError>() {
            assert_eq!(
                grammar,
                &GrammarError {
                    offset: 1,
                    expected: precision_project_format::Expectation::KeyOrObjectEnd,
                    found: precision_project_format::SourceKind::End,
                }
            );
            break;
        }
        cause = cause
            .source()
            .expect("the actual grammar cause remains walkable");
    }
    assert_eq!(memory.retained_bytes(), 0);
    eprintln!("retained_root_exact_source_workspace={minimum}");
}

fn assert_stored_root(reader: &impl StoreRead, expected: &CatalogRoot) {
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let ControlFlow::Continue(held) = ReservedCatalogRoot::read_stored(reader, &memory).unwrap()
    else {
        panic!("stored root projection stopped");
    };
    assert_eq!(held.root(), expected);
    assert_eq!(memory.retained_bytes(), 32 + size_of_val(&held) as u64);
    assert_eq!(
        reader
            .get(
                FamilyTables::of(FamilyGeneration::FIRST).catalog().unwrap(),
                DERIVED_CATALOG_KEY
            )
            .unwrap()
            .unwrap(),
        encode_record(expected).unwrap()
    );
    drop(held);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn checked_optional_root_keeps_the_physical_size_and_distinguishes_absence() {
    let (_directory, store, expected, _) = pending_header_catalogue(0);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut writer = store.write().unwrap();
    let ControlFlow::Continue(Some((held, bytes))) =
        ReservedCatalogRoot::read_optional_with_size(&writer, &memory, &|| Ok(())).unwrap()
    else {
        panic!("expected committed root");
    };
    assert_eq!(held.root(), &expected);
    assert_eq!(
        bytes,
        (DERIVED_CATALOG_KEY.len() + encode_record(&expected).unwrap().len()) as u64
    );
    drop(held);
    writer
        .delete(
            FamilyTables::of(FamilyGeneration::FIRST).catalog().unwrap(),
            DERIVED_CATALOG_KEY,
        )
        .unwrap();
    assert!(matches!(
        ReservedCatalogRoot::read_optional_with_size(&writer, &memory, &|| Ok(())).unwrap(),
        ControlFlow::Continue(None)
    ));
    assert!(matches!(
        ReservedCatalogRoot::read_stored_checked(&writer, &memory, &|| Ok(())),
        Err(JournalError::Derived(DerivedError::MissingCatalog))
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn actual_reader_and_writer_retain_the_root_after_releasing_the_backend_guard() {
    let (_directory, store, expected, _) = pending_header_catalogue(0);
    assert_stored_root(&store.read().unwrap(), &expected);
    assert_stored_root(&store.write().unwrap(), &expected);
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let mut writer = store.write().unwrap();
    writer
        .put(tables.catalog().unwrap(), DERIVED_CATALOG_KEY, b"{")
        .unwrap();
    writer.commit().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    assert!(matches!(
        ReservedCatalogRoot::read_stored(&store.read().unwrap(), &memory),
        Err(JournalError::Derived(DerivedError::StoredSource(_)))
    ));
    assert_eq!(memory.retained_bytes(), 0);
    assert_eq!(
        store
            .read()
            .unwrap()
            .get(tables.catalog().unwrap(), DERIVED_CATALOG_KEY)
            .unwrap()
            .unwrap(),
        b"{"
    );
    let mut writer = store.write().unwrap();
    writer
        .delete(tables.catalog().unwrap(), DERIVED_CATALOG_KEY)
        .unwrap();
    writer.commit().unwrap();
    assert!(matches!(
        ReservedCatalogRoot::read_stored(&store.read().unwrap(), &memory),
        Err(JournalError::Derived(DerivedError::MissingCatalog))
    ));
    assert_eq!(memory.retained_bytes(), 0);
}
