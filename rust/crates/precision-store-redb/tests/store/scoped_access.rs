use std::ops::{Bound, ControlFlow};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Barrier};

use precision_store::{
    CommitError, ReserveError, SnapshotEntries, SnapshotEntryQuery, Store, StoreError, StoreRead,
    StoreWriter, TableName, VisitOutcome,
};
use precision_store_redb::RedbStore;

const ROWS: TableName<'static> = precision_store::table_name!("scoped-rows");
const MISSING: TableName<'static> = precision_store::table_name!("missing");

fn visit_entry(
    entries: &dyn SnapshotEntries,
    table: TableName<'_>,
    supply: impl FnMut(&mut dyn FnMut(&[u8])),
    receive: impl FnMut(&[u8], &[u8]),
) -> Result<(), StoreError> {
    struct Query<S, R> {
        supply: S,
        receive: R,
    }

    impl<S, R> SnapshotEntryQuery for Query<S, R>
    where
        S: FnMut(&mut dyn FnMut(&[u8])),
        R: FnMut(&[u8], &[u8]),
    {
        fn with_key(&mut self, lookup: &mut dyn FnMut(&[u8])) {
            (self.supply)(lookup);
        }

        fn found(&mut self, key: &[u8], value: &[u8]) {
            (self.receive)(key, value);
        }
    }

    entries.visit_entry_with_key(table, &mut Query { supply, receive })
}

fn open() -> (tempfile::TempDir, RedbStore) {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("scoped.redb")).unwrap();
    (directory, store)
}

#[test]
fn every_missing_read_preserves_physical_absence() {
    let (_directory, store) = open();
    let writer = store.write().unwrap();
    let erased: &dyn StoreRead = &writer;
    assert_eq!(erased.get(MISSING, b"key").unwrap(), None);
    assert_eq!(erased.scan_from(MISSING, b"", 1).unwrap(), Vec::new());
    assert_eq!(
        erased.scan_range(MISSING, b"", b"z", 1).unwrap(),
        Vec::new()
    );
    assert_eq!(erased.last(MISSING).unwrap(), None);
    let mut refused = |_: &[u8], _: &[u8]| panic!("absent tables have no entries");
    assert_eq!(
        erased.visit(MISSING, b"key", &mut refused).unwrap(),
        VisitOutcome::Absent
    );
    assert_eq!(
        erased.visit_last(MISSING, &mut refused).unwrap(),
        VisitOutcome::Absent
    );
    assert_eq!(
        erased
            .visit_range(MISSING, Bound::Unbounded, Bound::Unbounded, &mut refused)
            .unwrap(),
        VisitOutcome::Exhausted
    );
    assert_eq!(
        erased
            .visit_table_metadata(&mut |_| panic!("no table was created"))
            .unwrap(),
        VisitOutcome::Exhausted
    );
    writer.commit().unwrap();
    assert_eq!(
        store
            .read()
            .unwrap()
            .visit_table_metadata(&mut |_| panic!("no table was committed"))
            .unwrap(),
        VisitOutcome::Exhausted
    );
}

#[test]
fn writer_rows_and_snapshot_rows_bind_actual_staged_roots() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(ROWS, b"1", b"10").unwrap();
    writer.commit().unwrap();
    let old = store.read().unwrap();
    let mut writer = store.write().unwrap();
    writer.put(ROWS, b"2", b"20").unwrap();
    let erased: &dyn StoreRead = &writer;
    assert_eq!(erased.get(ROWS, b"2").unwrap(), Some(b"20".to_vec()));
    let mut rows = Vec::new();
    erased
        .visit_range(
            ROWS,
            Bound::Unbounded,
            Bound::Unbounded,
            &mut |key, value| {
                rows.push((key.to_vec(), value.to_vec()));
                ControlFlow::Continue(())
            },
        )
        .unwrap();
    assert_eq!(
        rows,
        vec![
            (b"1".to_vec(), b"10".to_vec()),
            (b"2".to_vec(), b"20".to_vec())
        ]
    );
    assert_eq!(old.get(ROWS, b"2").unwrap(), None);
    writer.commit().unwrap();
    assert_eq!(old.get(ROWS, b"2").unwrap(), None);
    assert_eq!(
        store.read().unwrap().get(ROWS, b"2").unwrap(),
        Some(b"20".to_vec())
    );
}

struct SuppliedKey<'scope> {
    bytes: [u8; 3],
    retired: &'scope std::cell::Cell<bool>,
}
impl Drop for SuppliedKey<'_> {
    fn drop(&mut self) {
        self.retired.set(true);
    }
}

#[test]
fn exact_value_visits_belong_to_the_original_snapshot() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    assert!(writer.snapshot_values().is_none());
    writer.put(ROWS, b"key", b"original").unwrap();
    writer.commit().unwrap();
    let original = store.read().unwrap();
    let mut writer = store.write().unwrap();
    writer.put(ROWS, b"key", b"updated").unwrap();
    writer.put(ROWS, b"key-extra", b"added").unwrap();
    writer.commit().unwrap();

    let snapshot = original.snapshot_values().unwrap();
    let mut count = 0;
    snapshot
        .visit_value(ROWS, b"key", &mut |value| {
            assert_eq!(value, b"original");
            assert_eq!(
                original.get(ROWS, b"key").unwrap().as_deref(),
                Some(b"original".as_slice()),
            );
            count += 1;
        })
        .unwrap();
    assert_eq!(count, 1);
    let retired = std::cell::Cell::new(false);
    snapshot
        .visit_value_with_key(
            ROWS,
            &mut |lookup| {
                let key = SuppliedKey {
                    bytes: *b"key",
                    retired: &retired,
                };
                lookup(&key.bytes);
                lookup(b"key-extra");
            },
            &mut |value| {
                assert!(retired.get());
                assert_eq!(value, b"original");
                count += 1;
            },
        )
        .unwrap();
    assert_eq!(count, 2);
    snapshot
        .visit_value_with_key(ROWS, &mut |_| {}, &mut |_| panic!("no key was supplied"))
        .unwrap();
    snapshot
        .visit_value(ROWS, b"ke", &mut |_| panic!("prefix matched"))
        .unwrap();
    snapshot
        .visit_value(ROWS, b"key-extra", &mut |_| panic!("new key matched"))
        .unwrap();
    snapshot
        .visit_value(MISSING, b"key", &mut |_| panic!("missing table matched"))
        .unwrap();

    let entries = snapshot.entries().unwrap();
    retired.set(false);
    visit_entry(
        entries,
        ROWS,
        |lookup| {
            let key = SuppliedKey {
                bytes: *b"key",
                retired: &retired,
            };
            lookup(&key.bytes);
        },
        |key, value| {
            assert!(retired.get());
            assert_eq!(key, b"key");
            assert_eq!(value, b"original");
            count += 1;
        },
    )
    .unwrap();
    assert_eq!(count, 3);
    visit_entry(
        entries,
        ROWS,
        |lookup| {
            lookup(b"ke");
            lookup(b"key");
        },
        |_, _| panic!("the missing first offer delivered an entry"),
    )
    .unwrap();
    visit_entry(
        entries,
        MISSING,
        |lookup| lookup(b"key"),
        |_, _| panic!("missing table delivered an entry"),
    )
    .unwrap();
}

#[test]
fn reentry_returns_busy_without_stopping_the_outer_visit() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(ROWS, b"key", b"value").unwrap();
    let erased: &dyn StoreRead = &writer;
    assert_eq!(
        erased
            .visit(ROWS, b"key", &mut |_, value| {
                assert_eq!(value, b"value");
                assert!(matches!(erased.get(ROWS, b"key"), Err(StoreError::Busy)));
                assert!(matches!(
                    erased.visit_table_metadata(&mut |_| panic!("busy metadata never visits")),
                    Err(StoreError::Busy)
                ));
                ControlFlow::Continue(())
            })
            .unwrap(),
        VisitOutcome::Exhausted
    );
    assert!(erased.snapshot_values().is_none());
    let exact = erased.exact_value_reads().unwrap();
    let supplier_returned = std::cell::Cell::new(false);
    let mut deliveries = 0;
    exact
        .visit_value_with_key(
            ROWS,
            &mut |lookup| {
                lookup(b"key");
                supplier_returned.set(true);
            },
            &mut |value| {
                assert!(supplier_returned.get());
                assert_eq!(value, b"value");
                assert!(matches!(
                    exact.visit_value(ROWS, b"key", &mut |_| panic!("busy read delivered")),
                    Err(StoreError::Busy)
                ));
                deliveries += 1;
            },
        )
        .unwrap();
    assert_eq!(deliveries, 1);
    assert_eq!(writer.get(ROWS, b"key").unwrap(), Some(b"value".to_vec()));
    writer.commit().unwrap();
}

#[test]
fn another_thread_holding_the_entrance_is_busy_and_releases_it() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(ROWS, b"key", b"value").unwrap();
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    std::thread::scope(|scope| {
        let task = scope.spawn(|| {
            writer
                .visit(ROWS, b"key", &mut |_, _| {
                    entered.wait();
                    release.wait();
                    ControlFlow::Continue(())
                })
                .unwrap()
        });
        entered.wait();
        assert!(matches!(writer.get(ROWS, b"key"), Err(StoreError::Busy)));
        release.wait();
        assert_eq!(task.join().unwrap(), VisitOutcome::Exhausted);
    });
    assert!(writer.get(ROWS, b"key").unwrap().is_some());
    writer.commit().unwrap();
}

#[test]
fn callback_unwind_permanently_refuses_read_write_and_commit_but_rolls_back() {
    for metadata in [false, true] {
        let (_directory, store) = open();
        let mut writer = store.write().unwrap();
        writer.put(ROWS, b"key", b"uncommitted").unwrap();
        let unwind = catch_unwind(AssertUnwindSafe(|| {
            if metadata {
                writer
                    .visit_table_metadata(&mut |_| panic!("visitor unwind"))
                    .unwrap();
            } else {
                writer
                    .visit(ROWS, b"key", &mut |_, _| panic!("visitor unwind"))
                    .unwrap();
            }
        }));
        assert!(unwind.is_err());
        assert!(matches!(
            writer.get(ROWS, b"key"),
            Err(StoreError::TransactionLockPoisoned)
        ));
        assert!(matches!(
            writer.visit_table_metadata(&mut |_| panic!("poison never visits")),
            Err(StoreError::TransactionLockPoisoned)
        ));
        assert!(matches!(
            writer.put(ROWS, b"key", b"later"),
            Err(StoreError::TransactionLockPoisoned)
        ));
        assert!(matches!(
            writer.reserve(ROWS, b"key", 0, |_| Ok::<_, std::io::Error>(
                std::ops::ControlFlow::Continue(())
            )),
            Err(ReserveError::Store(StoreError::TransactionLockPoisoned))
        ));
        assert!(matches!(
            writer.commit(),
            Err(CommitError::TransactionLockPoisoned)
        ));
        assert_eq!(store.read().unwrap().get(ROWS, b"key").unwrap(), None);
        let mut fresh = store.write().unwrap();
        fresh.put(ROWS, b"key", b"healthy").unwrap();
        fresh.commit().unwrap();
    }
}

#[test]
fn dropping_after_unwind_aborts_and_snapshot_unwind_remains_usable() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(ROWS, b"key", b"kept").unwrap();
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    assert!(
        catch_unwind(AssertUnwindSafe(
            || reader.visit_table_metadata(&mut |_| panic!("snapshot visitor unwind"))
        ))
        .is_err()
    );
    assert_eq!(reader.get(ROWS, b"key").unwrap(), Some(b"kept".to_vec()));
    let mut writer = store.write().unwrap();
    writer.put(ROWS, b"key", b"aborted").unwrap();
    assert!(
        catch_unwind(AssertUnwindSafe(|| writer.visit(
            ROWS,
            b"key",
            &mut |_, _| panic!("writer visitor unwind")
        )))
        .is_err()
    );
    drop(writer);
    assert_eq!(
        store.read().unwrap().get(ROWS, b"key").unwrap(),
        Some(b"kept".to_vec())
    );
    store.write().unwrap().commit().unwrap();
}

#[test]
fn partial_reserved_fill_unwind_cannot_commit() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            let _: Result<std::ops::ControlFlow<()>, ReserveError<std::io::Error>> = writer
                .reserve(ROWS, b"key", 2, |fill| {
                    std::io::Write::write_all(fill, b"x")?;
                    panic!("emitter unwind")
                });
        }))
        .is_err()
    );
    assert!(matches!(
        writer.commit(),
        Err(CommitError::TransactionLockPoisoned)
    ));
    assert_eq!(store.read().unwrap().get(ROWS, b"key").unwrap(), None);
    store.write().unwrap().commit().unwrap();
}
