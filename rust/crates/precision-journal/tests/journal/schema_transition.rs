use std::error::Error;

mod resource_projection;
mod retained_catalogue;

use precision_claims::SourceClass;
use precision_journal::constants::{
    CACHE_RESULTS_TABLE, CACHE_SCAN_PAGE_SIZE, CACHE_STAMPS_TABLE, CHECKPOINTS_TABLE,
    ENTITIES_TABLE, JOURNAL_TABLE, MATERIALIZED_KEY, SCHEMA_KEY, STATE_TABLE,
};
use precision_journal::{
    CheckpointRecord, CheckpointState, DerivedDiscard, EntityChange, Journal, JournalEntry,
    JournalError, JournalRange, OperationKind, Sequence, StoreSchemaAdmission, StoreSchemaVersion,
};
use precision_project_format::{EntityFile, FormatVersion, encode_record};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::{CommitError, Store, StoreRead, StoreWriter};
use precision_store_redb::{PowerCutDisk, RedbStore, SurvivalPolicy};

use crate::common::{element, name_claim, person};

fn seed_shipped(store: &RedbStore) -> JournalEntry {
    let file = EntityFile::builder()
        .element(element(1))
        .claims([name_claim(1, "shipped", SourceClass::HumanDecision)])
        .build()
        .unwrap();
    let entry = JournalEntry::builder()
        .sequence(Sequence::new(1))
        .attribution(person())
        .operation(OperationKind::Edit)
        .changes(vec![EntityChange::between(
            &EntityFile::empty(element(1)),
            &file,
        )])
        .build();
    let address = element(1).as_address().unwrap();
    let mut key = address.input().digest().to_vec();
    key.push(1);
    key.extend_from_slice(&1_u64.to_be_bytes());
    let mut writer = store.write().unwrap();
    writer.put(STATE_TABLE, SCHEMA_KEY, b"0.0.1").unwrap();
    writer
        .put(STATE_TABLE, MATERIALIZED_KEY, &entry.sequence().key())
        .unwrap();
    writer
        .put(ENTITIES_TABLE, &key, &file.to_bytes().unwrap())
        .unwrap();
    writer
        .put(
            JOURNAL_TABLE,
            &entry.sequence().key(),
            &encode_record(&entry).unwrap(),
        )
        .unwrap();
    writer.commit().unwrap();
    entry
}

/// Turns a store written by this build into the store a schema 0.0.1 build left: the derived tables and the layout
/// records, which that build never wrote, are removed, and the schema marker names 0.0.1.
fn as_schema_one_store(store: &RedbStore) {
    let mut writer = store.write().unwrap();
    DerivedDiscard::purge(&mut writer).unwrap();
    DerivedDiscard::discard_layout_records(&mut writer).unwrap();
    writer.put(STATE_TABLE, SCHEMA_KEY, b"0.0.1").unwrap();
    writer.commit().unwrap();
}

fn open_target(
    store: RedbStore,
    root: &std::path::Path,
    bounds: ResourceBounds,
) -> Result<Journal<RedbStore>, JournalError> {
    Ok(crate::common::open_journal_for_versions(
        store,
        root,
        bounds,
        std::sync::Arc::new(precision_clock::SystemClock),
        &StoreSchemaVersion::current(),
        FormatVersion::current(),
    )?
    .continue_value()
    .expect("open completed"))
}

#[derive(Clone, Copy)]
enum LifecycleDefect {
    MalformedWatermark,
    MaterializedBeyondHistory,
    SequenceGap,
    CheckpointBeyondMaterialized,
    MissingCheckpointCommit,
}

#[test]
fn malformed_retained_lifecycle_never_advances_the_schema_marker() {
    use LifecycleDefect::{
        CheckpointBeyondMaterialized, MalformedWatermark, MaterializedBeyondHistory,
        MissingCheckpointCommit, SequenceGap,
    };
    for fixture in [
        MalformedWatermark,
        MaterializedBeyondHistory,
        SequenceGap,
        CheckpointBeyondMaterialized,
        MissingCheckpointCommit,
    ] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.redb");
        let store = RedbStore::open(&path).unwrap();
        let entry = seed_shipped(&store);
        let mut writer = store.write().unwrap();
        match fixture {
            MalformedWatermark => writer.put(STATE_TABLE, MATERIALIZED_KEY, b"bad").unwrap(),
            MaterializedBeyondHistory => writer
                .put(STATE_TABLE, MATERIALIZED_KEY, &Sequence::new(2).key())
                .unwrap(),
            SequenceGap => {
                writer
                    .delete(JOURNAL_TABLE, &entry.sequence().key())
                    .unwrap();
                let wrong = JournalEntry::builder()
                    .sequence(Sequence::new(2))
                    .attribution(person())
                    .operation(OperationKind::Edit)
                    .changes(entry.changes().to_vec())
                    .build();
                writer
                    .put(
                        JOURNAL_TABLE,
                        &wrong.sequence().key(),
                        &encode_record(&wrong).unwrap(),
                    )
                    .unwrap();
            }
            CheckpointBeyondMaterialized | MissingCheckpointCommit => {
                let record = CheckpointRecord::builder()
                    .number(Sequence::new(1))
                    .state(if matches!(fixture, CheckpointBeyondMaterialized) {
                        CheckpointState::Intent
                    } else {
                        CheckpointState::Recorded
                    })
                    .range(
                        JournalRange::builder()
                            .first(Sequence::new(1))
                            .last(Sequence::new(
                                if matches!(fixture, CheckpointBeyondMaterialized) {
                                    2
                                } else {
                                    1
                                },
                            ))
                            .build(),
                    )
                    .attribution(person())
                    .build();
                writer
                    .put(
                        CHECKPOINTS_TABLE,
                        &record.number().key(),
                        &encode_record(&record).unwrap(),
                    )
                    .unwrap();
            }
        }
        writer.commit().unwrap();
        let error = open_target(store, directory.path(), ResourceBounds::default()).unwrap_err();
        match fixture {
            MalformedWatermark => assert!(matches!(error, JournalError::WatermarkEncoding { .. })),
            MaterializedBeyondHistory => {
                assert!(matches!(error, JournalError::WatermarkBeyondHistory { .. }));
            }
            SequenceGap => assert!(matches!(error, JournalError::RetainedSequenceGap { .. })),
            CheckpointBeyondMaterialized => {
                assert!(matches!(error, JournalError::CheckpointRange { .. }));
            }
            MissingCheckpointCommit => {
                assert!(matches!(error, JournalError::CheckpointCommitState { .. }));
            }
        }
        let store = RedbStore::open(&path).unwrap();
        assert_eq!(
            store
                .read()
                .unwrap()
                .get(STATE_TABLE, SCHEMA_KEY)
                .unwrap()
                .unwrap(),
            b"0.0.1"
        );
    }
}

#[test]
fn unknown_newer_and_over_bound_retained_state_preserve_the_schema() {
    for marker in [b"0.0.0".as_slice(), b"9.0.0"] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.redb");
        let store = RedbStore::open(&path).unwrap();
        seed_shipped(&store);
        let mut writer = store.write().unwrap();
        writer.put(STATE_TABLE, SCHEMA_KEY, marker).unwrap();
        writer.commit().unwrap();
        let error = open_target(store, directory.path(), ResourceBounds::default()).unwrap_err();
        if marker == b"0.0.0" {
            assert!(matches!(
                error,
                JournalError::SchemaUpgradeUnavailable { .. }
            ));
        } else {
            assert!(matches!(error, JournalError::SchemaTooNew { .. }));
        }
        let store = RedbStore::open(&path).unwrap();
        assert_eq!(
            store
                .read()
                .unwrap()
                .get(STATE_TABLE, SCHEMA_KEY)
                .unwrap()
                .unwrap(),
            marker
        );
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.redb");
    let store = RedbStore::open(&path).unwrap();
    let entry = seed_shipped(&store);
    let canonical = encode_record(&entry).unwrap();
    let tight = ResourceBounds::builder()
        .pass_memory_bytes(canonical.len() as u64 - 1)
        .build();
    assert!(matches!(
        open_target(store, directory.path(), tight),
        Err(JournalError::ResourceAdmission(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                ..
            }
        ))
    ));
    let store = RedbStore::open(&path).unwrap();
    assert_eq!(
        store
            .read()
            .unwrap()
            .get(STATE_TABLE, SCHEMA_KEY)
            .unwrap()
            .unwrap(),
        b"0.0.1"
    );
    let journal = open_target(store, directory.path(), ResourceBounds::default()).unwrap();
    assert_eq!(
        encode_record(&journal.entry(Sequence::new(1)).unwrap().unwrap()).unwrap(),
        canonical
    );
}

#[test]
fn interrupted_schema_commit_preserves_atomic_markers_and_semantic_history() {
    let base = PowerCutDisk::new();
    let store = RedbStore::open_with_backend(base.backend()).unwrap();
    let original = seed_shipped(&store);
    let canonical = encode_record(&original).unwrap();
    drop(store);
    let image = base.surviving_image(SurvivalPolicy::SyncedOnly);
    let directory = tempfile::tempdir().unwrap();
    let counting = PowerCutDisk::from_image(image.clone());
    let store = RedbStore::open_with_backend(counting.backend()).unwrap();
    let started = counting.operations();
    drop(open_target(store, directory.path(), ResourceBounds::default()).unwrap());
    let operations = counting.operations() - started;
    let mut uncertain = 0;
    let mut completed = 0;
    for cut in 0..=operations {
        for policy in [
            SurvivalPolicy::SyncedOnly,
            SurvivalPolicy::Everything,
            SurvivalPolicy::AlternatingUnsynced,
        ] {
            let disk = PowerCutDisk::from_image(image.clone());
            let store = RedbStore::open_with_backend(disk.backend()).unwrap();
            disk.cut_power_at_operation(disk.operations() + cut);
            let outcome = open_target(store, directory.path(), ResourceBounds::default());
            if let Err(error @ JournalError::CommitUncertain { sequence: None, .. }) = &outcome {
                uncertain += 1;
                assert!(
                    error
                        .source()
                        .unwrap()
                        .downcast_ref::<CommitError>()
                        .is_some()
                );
            }
            let acknowledged = outcome.is_ok();
            if disk.lost_power() {
                assert!(!acknowledged, "cut {cut} {policy:?}");
            }
            drop(outcome);
            let recovered = PowerCutDisk::from_image(disk.surviving_image(policy));
            let store = RedbStore::open_with_backend(recovered.backend()).unwrap();
            let marker = store
                .read()
                .unwrap()
                .get(STATE_TABLE, SCHEMA_KEY)
                .unwrap()
                .unwrap();
            assert!(
                marker == b"0.0.1"
                    || marker == StoreSchemaVersion::current().to_string().as_bytes(),
                "cut {cut} {policy:?}"
            );
            if acknowledged && policy == SurvivalPolicy::SyncedOnly {
                assert_eq!(marker, StoreSchemaVersion::current().to_string().as_bytes());
            }
            if marker == StoreSchemaVersion::current().to_string().as_bytes() {
                completed += 1;
            }
            let journal = open_target(store, directory.path(), ResourceBounds::default()).unwrap();
            assert_eq!(
                encode_record(&journal.entry(Sequence::new(1)).unwrap().unwrap()).unwrap(),
                canonical
            );
            assert_eq!(
                journal.entity(element(1)).unwrap(),
                original.changes()[0].after_file().unwrap()
            );
        }
    }
    assert!(
        uncertain > 0,
        "the sweep must exercise the schema commit failure"
    );
    assert!(completed > 0, "the sweep must retain a completed migration");
}

#[test]
fn indexed_types_and_exact_review_provenance_survive_the_forward_schema() {
    use crate::common::{Project, assert_request};
    use crate::review_support::{conflicting_names, current_review, review_append};
    use precision_claims::{Claim, ClaimContent, Element};

    let project = conflicting_names(ResourceBounds::default());
    let review = current_review(&project);
    project
        .journal
        .append(&review_append(&review, person()))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let template = name_claim(1, "IndependentType", SourceClass::HumanDecision);
    let content = template.content();
    let subject = Element::Type {
        type_id: precision_types::TypeId::from_digest([7; 32]),
    };
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(subject)
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build()
            .unwrap(),
    );
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let exact_review = project
        .journal
        .conflict_file(review.conflict().id())
        .unwrap();
    let old_entries = project
        .journal
        .entries_from(Sequence::new(1), 10)
        .unwrap()
        .iter()
        .map(|entry| encode_record(entry).unwrap())
        .collect::<Vec<_>>();
    let Project { directory, journal } = project;
    drop(journal);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    as_schema_one_store(&store);
    let journal = open_target(store, directory.path(), ResourceBounds::default()).unwrap();
    assert_eq!(journal.entity(subject).unwrap().claims(), [claim]);
    assert_eq!(
        journal.conflict_file(review.conflict().id()).unwrap(),
        exact_review
    );
    assert_eq!(
        journal
            .entries_from(Sequence::new(1), 10)
            .unwrap()
            .iter()
            .map(|entry| encode_record(entry).unwrap())
            .collect::<Vec<_>>(),
        old_entries
    );
    let undo = journal
        .revert(Sequence::new(2), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed")
        .sequence()
        .unwrap();
    assert!(
        journal
            .conflict_file(review.conflict().id())
            .unwrap()
            .is_empty()
    );
    journal
        .revert(undo, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(
        journal.conflict_file(review.conflict().id()).unwrap(),
        exact_review
    );
}

/// Store saved under the store schema 0.0.2, whose derived rows hold resource bounds as JSON numbers.
const PREVIOUS_REPRESENTATION_STORE: &[u8] =
    include_bytes!("../fixtures/store-schema-0.0.2/state.redb");

fn open_upgrade_target(
    store: RedbStore,
    root: &std::path::Path,
) -> Result<Journal<RedbStore>, JournalError> {
    Ok(crate::common::open_journal_for_versions(
        store,
        root,
        ResourceBounds::default(),
        std::sync::Arc::new(precision_clock::SystemClock),
        &StoreSchemaVersion::current(),
        FormatVersion::current(),
    )?
    .continue_value()
    .expect("open completed"))
}

fn derived_table_rows(store: &RedbStore) -> [usize; 3] {
    let reader = store.read().unwrap();
    let rows = |table| {
        reader
            .scan_from(table, &[], CACHE_SCAN_PAGE_SIZE)
            .unwrap()
            .len()
    };
    [
        rows(CACHE_RESULTS_TABLE),
        rows(CACHE_STAMPS_TABLE),
        rows(crate::common::LEGACY_CACHE_GENERATIONS_TABLE)
            + rows(crate::common::LEGACY_CACHE_REVISIONS_TABLE),
    ]
}

#[test]
fn a_store_of_the_previous_representation_discards_its_derived_rows_on_upgrade() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.redb");
    std::fs::write(&path, PREVIOUS_REPRESENTATION_STORE).unwrap();
    let store = RedbStore::open(&path).unwrap();
    let mut writer = store.write().unwrap();
    for table in [
        CACHE_RESULTS_TABLE,
        crate::common::LEGACY_CACHE_GENERATIONS_TABLE,
        crate::common::LEGACY_CACHE_REVISIONS_TABLE,
    ] {
        writer
            .put(table, b"previous-representation", b"cached")
            .unwrap();
    }
    writer.commit().unwrap();
    let held = derived_table_rows(&store);
    assert_eq!(held, [1, 0, 2]);

    let journal = open_upgrade_target(store, directory.path()).unwrap();
    let StoreSchemaAdmission::Upgraded { from, discarded } = journal.schema_admission().clone()
    else {
        panic!("a store of the previous representation must be upgraded");
    };
    assert_eq!(from, StoreSchemaVersion::previous_representation());
    assert_eq!(
        [
            discarded.cache_results,
            discarded.cache_stamps,
            discarded.legacy_cache_stamps
        ],
        held
    );
    assert_eq!(discarded.catalog, 1);
    assert!(discarded.initialized_marker);
    drop(journal);

    let store = RedbStore::open(&path).unwrap();
    assert_eq!(derived_table_rows(&store), [0, 0, 0]);
    assert_eq!(
        store
            .read()
            .unwrap()
            .get(STATE_TABLE, SCHEMA_KEY)
            .unwrap()
            .as_deref(),
        Some(StoreSchemaVersion::current().to_string().as_bytes())
    );
    let reopened = open_upgrade_target(store, directory.path()).unwrap();
    assert_eq!(reopened.schema_admission(), &StoreSchemaAdmission::Current);
}
