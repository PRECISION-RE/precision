use precision_binary_model::InputIdentity;
use precision_claims::{ReadObservation, ReadSelector};
use precision_project_format::encode_record;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::{Store, StoreWriter};
use precision_store_redb::RedbStore;

use super::*;
use crate::derived::FamilyTables;
use crate::derived::storage::RowKind;
use crate::schema::FamilyGeneration;

fn observation(witness: &[u8]) -> ReadObservation {
    ReadObservation::builder()
        .selector(ReadSelector::Policy)
        .witness(InputIdentity::of_content(witness))
        .build()
}

fn namespace() -> NamespaceId {
    NamespaceId::new(InputIdentity::of_content(b"read comparison namespace"))
}

fn prefix() -> Vec<u8> {
    let mut prefix = namespace().identity().digest().to_vec();
    prefix.push(RowKind::Read.tag());
    prefix
}

fn open(rows: &[(Vec<u8>, Vec<u8>)]) -> (tempfile::TempDir, RedbStore, FamilyTables) {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("read-comparison.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let mut writer = store.write().unwrap();
    for (suffix, bytes) in rows {
        let mut key = prefix();
        key.extend_from_slice(suffix);
        writer.put(tables.items().unwrap(), &key, bytes).unwrap();
    }
    writer.commit().unwrap();
    (directory, store, tables)
}

fn rows(reads: &ReadCertificate) -> Vec<(Vec<u8>, Vec<u8>)> {
    reads
        .observations()
        .iter()
        .enumerate()
        .map(|(ordinal, observation)| {
            (
                (ordinal as u64).to_be_bytes().to_vec(),
                encode_record(observation).unwrap(),
            )
        })
        .collect()
}

#[test]
fn exact_canonical_certificates_compare_without_materializing_stored_observations() {
    let reads = ReadCertificate::new(vec![observation(b"first"), observation(b"second")]);
    let (_directory, store, tables) = open(&rows(&reads));
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(store.write().unwrap())
        } else {
            Box::new(store.read().unwrap())
        };
        let compared = ReadComparison::builder()
            .namespace(namespace())
            .expected(2)
            .reads(&reads)
            .build();
        assert!(matches!(
            compared
                .compare_in(
                    &*reader,
                    tables.items().unwrap(),
                    &prefix(),
                    &memory,
                    &mut || Ok(())
                )
                .unwrap(),
            std::ops::ControlFlow::Continue(true)
        ));
        assert_eq!(memory.retained_bytes(), 32);
        let other = ReadCertificate::new(vec![observation(b"changed")]);
        assert!(matches!(
            ReadComparison::builder()
                .namespace(namespace())
                .expected(2)
                .reads(&other)
                .build()
                .compare_in(
                    &*reader,
                    tables.items().unwrap(),
                    &prefix(),
                    &memory,
                    &mut || Ok(())
                )
                .unwrap(),
            std::ops::ControlFlow::Continue(false)
        ));
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_valid_empty_partition_is_empty_while_an_adjacent_kind_remains_outside_it() {
    let (_directory, store, tables) = open(&[]);
    let mut next_kind = namespace().identity().digest().to_vec();
    next_kind.push(RowKind::Reference.tag());
    next_kind.extend_from_slice(&0_u64.to_be_bytes());
    let mut writer = store.write().unwrap();
    writer
        .put(tables.items().unwrap(), &next_kind, b"!")
        .unwrap();
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (reads, equal) in [
        (ReadCertificate::new(Vec::new()), true),
        (ReadCertificate::new(vec![observation(b"not empty")]), false),
    ] {
        assert_eq!(
            ReadComparison::builder()
                .namespace(namespace())
                .expected(0)
                .reads(&reads)
                .build()
                .compare_in(
                    &reader,
                    tables.items().unwrap(),
                    &prefix(),
                    &memory,
                    &mut || Ok(())
                )
                .unwrap(),
            std::ops::ControlFlow::Continue(equal)
        );
        assert_eq!(memory.retained_bytes(), 0);
    }
    assert_eq!(
        reader
            .get(tables.items().unwrap(), &next_kind)
            .unwrap()
            .unwrap(),
        b"!"
    );
}

#[test]
fn candidate_count_inequality_never_hides_a_short_or_long_stored_partition() {
    let reads = ReadCertificate::new(vec![observation(b"one")]);
    let (_directory, store, tables) = open(&rows(&reads));
    let reader = store.read().unwrap();
    let empty = ReadCertificate::new(Vec::new());
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for expected in [0, 2] {
        assert!(matches!(ReadComparison::builder()
            .namespace(namespace()).expected(expected).reads(&empty).build()
            .compare_in(&reader, tables.items().unwrap(), &prefix(), &memory, &mut || Ok(())),
            Err(JournalError::Derived(DerivedError::IncompleteNamespace { namespace: got })) if got == namespace()));
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn an_inequality_never_skips_later_malformed_or_noncanonical_original_rows() {
    let stored = ReadCertificate::new(vec![observation(b"one"), observation(b"two")]);
    let candidate = ReadCertificate::new(vec![observation(b"different")]);
    for trailing in [b"!".to_vec(), {
        let mut alternate = encode_record(&observation(b"later")).unwrap();
        alternate.push(b' ');
        alternate
    }] {
        let mut original = rows(&stored);
        original[1].1 = trailing;
        let (_directory, store, tables) = open(&original);
        let reader = store.read().unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let failure = ReadComparison::builder()
            .namespace(namespace())
            .expected(2)
            .reads(&candidate)
            .build()
            .compare_in(
                &reader,
                tables.items().unwrap(),
                &prefix(),
                &memory,
                &mut || Ok(()),
            )
            .unwrap_err();
        assert!(
            matches!(
                failure,
                JournalError::Derived(DerivedError::StoredSource(_) | DerivedError::NonCanonical)
            ),
            "{failure:?}"
        );
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn gaps_and_wrong_width_ordinals_are_refused_before_value_comparison() {
    let reads = ReadCertificate::new(vec![observation(b"one")]);
    for suffix in [1_u64.to_be_bytes().to_vec(), vec![0], vec![0; 9]] {
        let (_directory, store, tables) =
            open(&[(suffix, encode_record(&reads.observations()[0]).unwrap())]);
        let reader = store.read().unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        assert!(matches!(ReadComparison::builder()
            .namespace(namespace()).expected(1).reads(&reads).build()
            .compare_in(&reader, tables.items().unwrap(), &prefix(), &memory, &mut || Ok(())),
            Err(JournalError::Derived(DerivedError::RowKeyMismatch { namespace: got })) if got == namespace()));
    }
}

#[test]
fn original_checkpoint_mismatch_is_an_error_even_inside_emission() {
    let reads = ReadCertificate::new(vec![observation(b"one")]);
    let (_directory, store, tables) = open(&rows(&reads));
    let reader = store.read().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let comparison = ReadComparison::builder()
        .namespace(namespace())
        .expected(1)
        .reads(&reads)
        .build();
    let mut reached = 0;
    let std::ops::ControlFlow::Continue(_) = comparison
        .compare_in(
            &reader,
            tables.items().unwrap(),
            &prefix(),
            &memory,
            &mut || {
                reached += 1;
                Ok(())
            },
        )
        .unwrap()
    else {
        panic!("comparison stopped");
    };
    assert!(reached > 3);
    for stop in [1, 3, reached] {
        let mut calls = 0;
        let failure = comparison
            .compare_in(
                &reader,
                tables.items().unwrap(),
                &prefix(),
                &memory,
                &mut || {
                    calls += 1;
                    if calls == stop {
                        Err(JournalError::Emission(EmissionError::Mismatch))
                    } else {
                        Ok(())
                    }
                },
            )
            .unwrap_err();
        assert!(matches!(
            failure,
            JournalError::Emission(EmissionError::Mismatch)
        ));
        assert_eq!(calls, stop);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn comparison_frame_refusal_precedes_any_checkpoint_and_releases_all_grants() {
    let reads = ReadCertificate::new(Vec::new());
    let (_directory, store, tables) = open(&[]);
    let reader = store.read().unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let memory = ScopedMemory::new(&bounds);
    let mut calls = 0;
    let failure = ReadComparison::builder()
        .namespace(namespace())
        .expected(0)
        .reads(&reads)
        .build()
        .compare_in(
            &reader,
            tables.items().unwrap(),
            &prefix(),
            &memory,
            &mut || {
                calls += 1;
                Ok(())
            },
        )
        .unwrap_err();
    assert!(matches!(failure, JournalError::Derived(DerivedError::Bound(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit: 0, attempted
            })) if attempted > 0));
    assert_eq!(calls, 0);
    assert_eq!(memory.retained_bytes(), 0);
}
