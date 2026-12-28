//! The cache-key revision and the arbitration snapshot read only the rows their consumers need.

use std::ops::ControlFlow;

use precision_claims::{Producer, ProducerName, ProducerVersion};
use precision_journal::constants::{CACHE_RESULTS_TABLE, CACHE_STAMPS_TABLE, EVIDENCE_TABLE};
use precision_journal::{
    CacheConfiguration, CacheError, CacheKey, CacheWriteOutcome, Journal, JournalError,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreError, StoreRead, StoreWriter, TableName};

use super::counting_store::{
    CLAIM_KIND_TAG, CountingStore, REFERENCE_KIND_TAG, REFUSAL_KIND_TAG, RETURN_QUERY_KIND_TAG,
    RETURN_READ_KIND_TAG, any_row_read, item_kind_tags_copied, item_kind_tags_materialized,
    item_kind_tags_read, namespace_tables, row_read,
};
use super::support::{call_then_memory_code, publish_unselected};
use crate::common::{Project, input};

fn producer() -> Producer {
    Producer::builder()
        .name(ProducerName::new("derived-analysis").unwrap())
        .version(ProducerVersion::new("1.0.0").unwrap())
        .build()
}

fn report_key(journal: &Journal<impl Store>, configuration: &[u8]) -> CacheKey {
    journal
        .cache_key(
            input(),
            &producer(),
            CacheConfiguration::of(configuration),
            precision_binary_model::InputIdentity::of_content(b"no-return-witness"),
        )
        .unwrap()
        .continue_value()
        .expect("cache key projection must complete")
}

/// Large enough to distinguish a complete report copy from reading its key and stamp.
const REPORT_BYTES: usize = 1024 * 1024;

#[test]
fn a_cached_report_is_checked_before_copying_its_bytes() {
    let Project { directory, journal } = Project::new();
    let key = report_key(&journal, b"read-admission");
    let namespace = precision_project_format::encode_record(key.identity()).unwrap();
    let mut payload = vec![0x5a; REPORT_BYTES];
    assert_eq!(
        journal.cache_result(&key, &payload).unwrap(),
        ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    drop(journal);

    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let reads = store.read_keys.clone();
    let copies = store.copied_rows.clone();
    let tables = [CACHE_STAMPS_TABLE, CACHE_RESULTS_TABLE];
    let mut stored = 0;
    for table in tables {
        store
            .read()
            .unwrap()
            .visit(table, &namespace, &mut |key, value| {
                stored += (key.len() + value.len()) as u64;
                ControlFlow::Continue(())
            })
            .unwrap();
    }
    assert!(stored > REPORT_BYTES as u64);
    // Keep the length and stamp. The byte limit must win before the integrity refusal.
    payload[0] ^= 1;
    let mut writer = store.write().unwrap();
    writer
        .put(CACHE_RESULTS_TABLE, &namespace, &payload)
        .unwrap();
    writer.commit().unwrap();
    let mut journal =
        crate::common::open_journal(store, directory.path(), ResourceBounds::default())
            .unwrap()
            .continue_value()
            .expect("journal open must complete");
    for limit in [stored - 1, stored] {
        journal = journal.with_bounds(
            ResourceBounds::builder()
                .derived_cache_size_bytes(limit)
                .build(),
        );
        reads.lock().unwrap().clear();
        copies.lock().unwrap().clear();
        let mut failure = None;
        let allocation = allocation_counter::measure(|| {
            failure = Some(journal.cached_result(&key).unwrap_err());
        });
        let error = failure.unwrap();
        if limit < stored {
            assert!(
                matches!(
                    error,
                    JournalError::Cache(CacheError::Bound(ResourceBoundError::LimitReached {
                        bound: ResourceBound::DerivedCacheSize, limit: ceiling, attempted
                    })) if ceiling == limit && attempted == stored
                ),
                "{error:?}"
            );
        } else {
            assert!(
                matches!(
                    error,
                    JournalError::Cache(CacheError::ContentMismatch { content, .. })
                        if content == precision_binary_model::InputIdentity::of_content(&payload)
                ),
                "{error:?}"
            );
        }
        for table in tables {
            assert!(row_read(&reads, table, &namespace));
            assert!(
                !copies
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(name, _, _)| name == table.as_str()),
                "owned read of {table:?}"
            );
        }
        assert!(allocation.bytes_max < REPORT_BYTES as u64, "{allocation:?}");
    }
}

#[test]
fn comparing_and_retaining_reports_do_not_copy_their_payloads() {
    let Project { directory, journal } = Project::new();
    drop(journal);
    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let reads = store.read_keys.clone();
    let copies = store.copied_rows.clone();
    let failing = store.failing_table.clone();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("journal open must complete");
    let first = report_key(&journal, b"first");
    let second = report_key(&journal, b"second");
    let candidate = report_key(&journal, b"candidate");
    let payload = vec![0x5a; 1024];
    assert_eq!(
        journal.cache_result(&first, &payload).unwrap(),
        ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    for (target, expected) in [
        (&first, CacheWriteOutcome::Unchanged),
        (&second, CacheWriteOutcome::Stored),
    ] {
        reads.lock().unwrap().clear();
        copies.lock().unwrap().clear();
        assert_eq!(
            journal.cache_result(target, &payload).unwrap(),
            ControlFlow::Continue(expected)
        );
        assert!(any_row_read(&reads, CACHE_RESULTS_TABLE));
        assert!(
            !copies
                .lock()
                .unwrap()
                .iter()
                .any(|(table, _, _)| table == CACHE_RESULTS_TABLE.as_str())
        );
    }

    for table in [CACHE_STAMPS_TABLE, CACHE_RESULTS_TABLE] {
        *failing.lock().unwrap() = Some(table.as_str().to_owned());
        assert!(matches!(
            journal.cached_result(&first),
            Err(JournalError::Store(StoreError::Busy))
        ));
    }
    *failing.lock().unwrap() = Some(CACHE_RESULTS_TABLE.as_str().to_owned());
    // A repeat reads for equality. A new key reads the retained payloads while making room.
    for target in [&first, &candidate] {
        assert!(matches!(
            journal.cache_result(target, &payload),
            Err(JournalError::Store(StoreError::Busy))
        ));
    }
    *failing.lock().unwrap() = None;
    assert_eq!(
        journal.cached_result(&candidate).unwrap(),
        ControlFlow::Continue(None)
    );
    for target in [&first, &second] {
        assert_eq!(
            journal.cached_result(target).unwrap(),
            ControlFlow::Continue(Some(payload.clone()))
        );
    }
}

#[test]
fn a_cache_key_reads_the_catalogue_root_and_no_namespace_row() {
    let project = Project::new();
    let Project { directory, journal } = project;
    drop(journal);
    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let read_keys = store.read_keys.clone();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("journal open must complete");
    publish_unselected(&journal, &call_then_memory_code());
    publish_unselected(&journal, &[0x90, 0xc3]);
    read_keys.lock().unwrap().clear();
    journal
        .cache_key(
            input(),
            &producer(),
            CacheConfiguration::of(b"canonical-read-set"),
            precision_binary_model::InputIdentity::of_content(b"no-return-witness"),
        )
        .unwrap()
        .continue_value()
        .expect("cache key projection must complete");
    assert!(
        any_row_read(&read_keys, TableName::new("derived-catalog-g1").unwrap()),
        "the incarnation was not read from the catalogue root row"
    );
    for table in namespace_tables() {
        assert!(
            !any_row_read(&read_keys, table),
            "the revision read a row of {table:?}, which only a namespace consumer needs"
        );
    }
}

#[test]
fn an_arbitration_snapshot_reads_no_claim_or_qualification_row_of_an_unselected_namespace() {
    let project = Project::new();
    let Project { directory, journal } = project;
    drop(journal);
    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let read_keys = store.read_keys.clone();
    let copied_rows = store.copied_rows.clone();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("journal open completed");
    let (unselected, claim_count) = publish_unselected(&journal, &call_then_memory_code());
    assert!(
        claim_count > 0,
        "the fixture must hold claim rows, or the read-set assertion is vacuous"
    );
    read_keys.lock().unwrap().clear();
    copied_rows.lock().unwrap().clear();
    let (snapshot, materialized, parts) =
        precision_journal::item_materialization_probe::capture(|| journal.arbitration_snapshot());
    let snapshot = snapshot
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let digest = unselected.identity().digest().to_vec();
    assert!(
        row_read(
            &read_keys,
            TableName::new("derived-namespaces-g1").unwrap(),
            &digest
        ),
        "the snapshot did not read the header of the unselected namespace, so the read-set assertion is vacuous"
    );
    let read_tags = item_kind_tags_read(&read_keys, &digest);
    assert!(
        read_tags.contains(&CLAIM_KIND_TAG),
        "original claims were not validated"
    );
    let materialized_tags = item_kind_tags_materialized(&materialized, &digest);
    assert!(
        parts
            .iter()
            .any(|(namespace, _, _, _)| *namespace == unselected)
    );
    assert!(
        parts
            .iter()
            .filter(|(namespace, _, _, _)| *namespace == unselected)
            .all(|(_, claims, _, qualification)| !claims && !qualification)
    );
    let copied_tags = item_kind_tags_copied(&copied_rows, &digest);
    for forbidden in [
        CLAIM_KIND_TAG,
        REFERENCE_KIND_TAG,
        RETURN_READ_KIND_TAG,
        RETURN_QUERY_KIND_TAG,
        REFUSAL_KIND_TAG,
    ] {
        assert!(
            !materialized_tags.contains(&forbidden) && !copied_tags.contains(&forbidden),
            "the snapshot materialized rows of kind {forbidden} of an unselected namespace"
        );
    }
    let held = &snapshot.complete_catalog_for_tests().namespaces[&unselected];
    assert!(held.claims().is_none());
    assert!(held.qualification().is_none());
}

#[test]
fn evidence_windows_borrow_only_the_required_chunks_and_propagate_store_failures() {
    use precision_journal::EvidencePosition;
    use precision_project_format::constants::EVIDENCE_RECORDS_PER_CHUNK;

    let project = Project::new();
    let (records, encoded) = crate::evidence_files::import_chunks(&project);
    let Project { directory, journal } = project;
    drop(journal);
    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let reads = store.read_keys.clone();
    let copies = store.copied_rows.clone();
    let reopen_on = store.reopen_on.clone();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .unwrap();
    let root = encoded.root().address();
    let key = |index: usize| {
        encoded.chunks()[index]
            .address()
            .identity()
            .to_string()
            .into_bytes()
    };
    let after = EvidencePosition {
        chunk: 0,
        record: EVIDENCE_RECORDS_PER_CHUNK - 2,
    };
    reads.lock().unwrap().clear();
    copies.lock().unwrap().clear();
    let window = journal
        .namespace_evidence_window(root, Some(after), 2)
        .unwrap()
        .continue_value()
        .unwrap()
        .unwrap();
    assert_eq!(
        window,
        vec![
            (
                EvidencePosition {
                    chunk: 0,
                    record: EVIDENCE_RECORDS_PER_CHUNK - 1
                },
                records[EVIDENCE_RECORDS_PER_CHUNK - 1].clone()
            ),
            (
                EvidencePosition {
                    chunk: 1,
                    record: 0
                },
                records[EVIDENCE_RECORDS_PER_CHUNK].clone()
            ),
        ]
    );
    assert!(row_read(
        &reads,
        EVIDENCE_TABLE,
        root.identity().to_string().as_bytes()
    ));
    assert!(row_read(&reads, EVIDENCE_TABLE, &key(0)));
    assert!(row_read(&reads, EVIDENCE_TABLE, &key(1)));
    assert!(!row_read(&reads, EVIDENCE_TABLE, &key(2)));
    assert_eq!(journal.namespace_evidence(root).unwrap().unwrap(), records);
    assert!(
        journal
            .namespace_evidence_page(root, 1)
            .unwrap()
            .continue_value()
            .unwrap()
            .is_some()
    );
    assert!(
        !copies
            .lock()
            .unwrap()
            .iter()
            .any(|(table, _, _)| table == EVIDENCE_TABLE.as_str())
    );

    *reopen_on.lock().unwrap() = Some((EVIDENCE_TABLE, key(1)));
    assert!(
        journal
            .namespace_evidence_window(root, Some(after), 1)
            .unwrap()
            .continue_value()
            .unwrap()
            .is_some()
    );
    for failure in [
        journal.namespace_evidence(root).unwrap_err(),
        journal.namespace_evidence_page(root, 1).unwrap_err(),
        journal
            .namespace_evidence_window(root, Some(after), 2)
            .unwrap_err(),
    ] {
        assert!(failure.requires_store_reopen());
        assert!(matches!(
            failure,
            JournalError::Store(StoreError::ReopenRequired)
        ));
    }
}
