//! Power cuts on the storage backend: whatever the disk keeps, a transaction is all there or not there at all,
//! and a commit that returned is on the disk.

use std::collections::BTreeMap;

use precision_store::{KeyValue, Store, StoreError, StoreRead, StoreWriter, TableName};
use precision_store_redb::{PowerCutDisk, RedbStore, SurvivalPolicy};

const TABLE: TableName<'static> = precision_store::table_name!("journal");

type State = BTreeMap<Vec<u8>, Vec<u8>>;

const POLICIES: [SurvivalPolicy; 7] = [
    SurvivalPolicy::SyncedOnly,
    SurvivalPolicy::Everything,
    SurvivalPolicy::FirstUnsynced(1),
    SurvivalPolicy::FirstUnsynced(2),
    SurvivalPolicy::FirstUnsynced(5),
    SurvivalPolicy::FirstUnsynced(12),
    SurvivalPolicy::AlternatingUnsynced,
];

fn key(index: usize) -> Vec<u8> {
    format!("key-{index:03}").into_bytes()
}

fn dump(store: &RedbStore) -> State {
    store
        .read()
        .unwrap()
        .scan_from(TABLE, b"", usize::MAX)
        .unwrap()
        .into_iter()
        .map(KeyValue::into_parts)
        .collect()
}

fn open(disk: &PowerCutDisk) -> RedbStore {
    RedbStore::open_with_backend(disk.backend()).unwrap()
}

#[test]
fn a_caller_supplied_backend_does_not_attest_across_transactions() {
    let store = open(&PowerCutDisk::new());
    let reader = store.read().unwrap();
    assert!(reader.has_stable_read_view());
    assert_eq!(reader.committed_snapshot(), None);
}

/// The first transaction: a base of entries, committed before any cut.
fn first_transaction(store: &RedbStore) {
    let mut writer = store.write().unwrap();
    for index in 0..6 {
        writer.put(TABLE, &key(index), b"first").unwrap();
    }
    writer.commit().unwrap();
}

/// The transaction the cuts interrupt: it adds, replaces and deletes entries, so it touches many pages.
fn stage_second_transaction(store: &RedbStore) -> impl StoreWriter {
    let mut writer = store.write().unwrap();
    for index in 6..40 {
        writer.put(TABLE, &key(index), &vec![7_u8; 900]).unwrap();
    }
    writer.put(TABLE, &key(1), b"second").unwrap();
    writer.delete(TABLE, &key(0)).unwrap();
    writer
}

fn disk_after_first_transaction() -> (Vec<u8>, State) {
    let disk = PowerCutDisk::new();
    let store = open(&disk);
    first_transaction(&store);
    let state = dump(&store);
    drop(store);
    (disk.surviving_image(SurvivalPolicy::SyncedOnly), state)
}

fn expected_after_second_transaction() -> State {
    let (image, _) = disk_after_first_transaction();
    let disk = PowerCutDisk::from_image(image);
    let store = open(&disk);
    stage_second_transaction(&store).commit().unwrap();
    dump(&store)
}

#[test]
fn what_the_first_transaction_committed_is_on_the_disk_without_any_unsynced_write() {
    let (image, expected) = disk_after_first_transaction();
    let store = open(&PowerCutDisk::from_image(image));
    assert_eq!(dump(&store), expected);
    assert_eq!(expected.len(), 6);
}

#[test]
fn a_transaction_is_all_there_or_not_there_at_every_cut_point_and_for_every_survival_policy() {
    let (image, before) = disk_after_first_transaction();
    let after = expected_after_second_transaction();
    assert_ne!(before, after);

    let counting = PowerCutDisk::from_image(image.clone());
    let store = open(&counting);
    let started = counting.operations();
    stage_second_transaction(&store).commit().unwrap();
    let commit_operations = counting.operations() - started;
    drop(store);
    assert!(
        commit_operations > 2,
        "a commit performs several writes and syncs: {commit_operations}"
    );

    let mut interrupted = 0;
    for cut in 0..=commit_operations {
        for policy in POLICIES {
            let disk = PowerCutDisk::from_image(image.clone());
            let store = open(&disk);
            let writer = stage_second_transaction(&store);
            disk.cut_power_at_operation(disk.operations() + cut);
            let committed = writer.commit();
            drop(store);
            if disk.lost_power() {
                interrupted += 1;
            }

            let recovered = open(&PowerCutDisk::from_image(disk.surviving_image(policy)));
            let state = dump(&recovered);
            assert!(
                state == before || state == after,
                "cut {cut} with {policy:?} left a mix of the two states"
            );
            if committed.is_ok() && policy == SurvivalPolicy::SyncedOnly {
                assert_eq!(state, after, "a commit that returned must be on the disk");
            }
        }
    }
    assert!(interrupted > 0, "the sweep interrupted no commit");
}

#[test]
fn a_cut_after_the_last_operation_leaves_the_transaction_committed() {
    let (image, _) = disk_after_first_transaction();
    let after = expected_after_second_transaction();
    let disk = PowerCutDisk::from_image(image);
    let store = open(&disk);
    stage_second_transaction(&store).commit().unwrap();
    drop(store);
    let recovered = open(&PowerCutDisk::from_image(
        disk.surviving_image(SurvivalPolicy::SyncedOnly),
    ));
    assert_eq!(dump(&recovered), after);
}

#[test]
fn a_failed_commit_makes_the_store_refuse_writes_until_it_is_reopened() {
    let (image, before) = disk_after_first_transaction();
    let disk = PowerCutDisk::from_image(image);
    let store = open(&disk);
    let writer = stage_second_transaction(&store);
    disk.cut_power_at_operation(disk.operations());

    assert!(writer.commit().is_err());

    assert!(matches!(store.write(), Err(StoreError::ReopenRequired)));
    drop(store);
    let reopened = open(&PowerCutDisk::from_image(
        disk.surviving_image(SurvivalPolicy::SyncedOnly),
    ));
    assert_eq!(dump(&reopened), before);
    assert!(reopened.write().is_ok());
}

#[test]
fn a_reserved_transaction_is_all_there_or_not_there_at_every_cut_point() {
    let (image, before) = disk_after_first_transaction();
    let disk = PowerCutDisk::from_image(image.clone());
    let store = open(&disk);
    let mut writer = store.write().unwrap();
    writer
        .reserve(TABLE, &key(1), 900, |fill| {
            std::io::Write::write_all(fill, &[7_u8; 900]).map(std::ops::ControlFlow::Continue)
        })
        .unwrap()
        .continue_value()
        .expect("reservation completed");
    writer.commit().unwrap();
    let after = dump(&store);
    assert_ne!(before, after);
    let mut committed_cuts = 0;
    for offset in 0..400 {
        let disk = PowerCutDisk::from_image(image.clone());
        let store = open(&disk);
        let mut writer = store.write().unwrap();
        disk.cut_power_at_operation(disk.operations() + offset);
        let staged = writer.reserve(TABLE, &key(1), 900, |fill| {
            std::io::Write::write_all(fill, &[7_u8; 900]).map(std::ops::ControlFlow::Continue)
        });
        let committed =
            matches!(staged, Ok(std::ops::ControlFlow::Continue(()))) && writer.commit().is_ok();
        drop(store);
        let reopened = open(&PowerCutDisk::from_image(
            disk.surviving_image(SurvivalPolicy::SyncedOnly),
        ));
        let state = dump(&reopened);
        if committed {
            committed_cuts += 1;
            assert_eq!(
                state, after,
                "offset {offset}: a committed reservation is complete"
            );
        } else {
            assert_eq!(
                state, before,
                "offset {offset}: an unfinished reservation is absent"
            );
        }
        if committed && offset > 0 {
            break;
        }
    }
    assert!(committed_cuts > 0);
}
