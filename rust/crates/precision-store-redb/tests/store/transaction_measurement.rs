//! Compare insert and commit time for the same total length of keys and values.
//! Supply the observed row count and byte count as two numbers in `CATALOGUE_WRITE_MEASUREMENT`.
//! Each ignored case runs in a separate process so its peak memory belongs to that case.

use std::ops::{Bound, ControlFlow};
use std::path::Path;
use std::time::{Duration, Instant};

use precision_store::{Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

const DEFAULT_ROWS: usize = 25_000;
const DEFAULT_BYTES_PER_ENTRY: usize = 1_024;
const TABLE: TableName<'static> = precision_store::table_name!("measurement");
const KEY_BYTES: usize = size_of::<u64>();
const FILL: u8 = 0x5a;

/// The catalogue counters include keys. Spread any remainder over the first entries.
struct Workload {
    rows: usize,
    bytes: usize,
}

impl Workload {
    fn observed() -> Self {
        match std::env::var("CATALOGUE_WRITE_MEASUREMENT") {
            Ok(value) => {
                let (rows, bytes) = value
                    .split_once(' ')
                    .expect("expected the rows and bytes of one write");
                Self::new(rows.parse().unwrap(), bytes.parse().unwrap())
            }
            Err(std::env::VarError::NotPresent) => {
                Self::new(DEFAULT_ROWS, DEFAULT_ROWS * DEFAULT_BYTES_PER_ENTRY)
            }
            Err(error) => panic!("cannot read the transaction measurement: {error}"),
        }
    }

    fn new(rows: usize, bytes: usize) -> Self {
        assert!(
            rows > 0 && bytes / rows > KEY_BYTES,
            "every entry needs a key and a value"
        );
        Self { rows, bytes }
    }

    fn value_bytes(&self, index: usize) -> usize {
        self.bytes / self.rows - KEY_BYTES + usize::from(index < self.bytes % self.rows)
    }

    fn payload(&self) -> Vec<u8> {
        vec![FILL; self.value_bytes(0)]
    }

    fn insert(&self, payload: &[u8], mut put: impl FnMut(&[u8], &[u8])) {
        for index in 0..self.rows {
            let key = u64::try_from(index).unwrap().to_be_bytes();
            put(&key, &payload[..self.value_bytes(index)]);
        }
    }

    fn verify(&self, path: &Path) {
        let store = RedbStore::open(path).unwrap();
        let mut rows = 0;
        let mut bytes = 0;
        store
            .read()
            .unwrap()
            .visit_range(
                TABLE,
                Bound::Unbounded,
                Bound::Unbounded,
                &mut |key, value| {
                    assert_eq!(key, u64::try_from(rows).unwrap().to_be_bytes());
                    assert_eq!(value.len(), self.value_bytes(rows));
                    assert!(value.iter().all(|&byte| byte == FILL));
                    bytes += key.len() + value.len();
                    rows += 1;
                    ControlFlow::Continue(())
                },
            )
            .unwrap();
        assert_eq!((rows, bytes), (self.rows, self.bytes));
    }

    fn measure(&self, mode: &str, write: impl FnOnce(&Path, &[u8]) -> Duration) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.redb");
        let duration = write(&path, &self.payload());
        self.verify(&path);
        println!(
            "mode={mode} rows={} bytes={} commit_inclusive_ns={}",
            self.rows,
            self.bytes,
            duration.as_nanos()
        );
    }

    fn through_store(&self, path: &Path, payload: &[u8]) -> Duration {
        let store = RedbStore::open(path).unwrap();
        let started = Instant::now();
        let mut writer = store.write().unwrap();
        self.insert(payload, |key, value| writer.put(TABLE, key, value).unwrap());
        writer.commit().unwrap();
        started.elapsed()
    }
}

#[test]
fn the_insert_comparison_counts_every_key_byte_and_distributes_the_remainder() {
    let workload = Workload::new(3, 32);
    let mut lengths = Vec::new();
    workload.insert(&workload.payload(), |key, value| {
        lengths.push((key.len(), value.len()));
    });
    assert_eq!(lengths, [(8, 3), (8, 3), (8, 2)]);
    let single = Workload::new(1, workload.bytes);
    assert_eq!(single.payload().len(), 24);
}

#[test]
#[ignore = "measurement, run explicitly in the delivery lot"]
fn one_transaction_of_row_inserts() {
    let workload = Workload::observed();
    workload.measure("rows", |path, payload| {
        workload.through_store(path, payload)
    });
}

#[test]
#[ignore = "measurement, run explicitly in the delivery lot"]
fn a_single_put_of_the_same_total_bytes() {
    let workload = Workload::new(1, Workload::observed().bytes);
    workload.measure("single", |path, payload| {
        workload.through_store(path, payload)
    });
}

#[test]
#[ignore = "measurement, run explicitly in the delivery lot"]
fn one_table_handle_for_all_row_inserts() {
    let workload = Workload::observed();
    workload.measure("one-handle", |path, payload| {
        let database = redb::Database::create(path).unwrap();
        let definition: redb::TableDefinition<'_, &[u8], &[u8]> =
            redb::TableDefinition::new(TABLE.as_str());
        let started = Instant::now();
        let mut transaction = database.begin_write().unwrap();
        // Keep the durability and repair settings of RedbStore::write in this comparison.
        transaction
            .set_durability(redb::Durability::Immediate)
            .unwrap();
        transaction.set_two_phase_commit(true);
        transaction.set_quick_repair(true);
        {
            let mut table = transaction.open_table(definition).unwrap();
            workload.insert(payload, |key, value| {
                table.insert(key, value).unwrap();
            });
        }
        transaction.commit().unwrap();
        started.elapsed()
    });
}
