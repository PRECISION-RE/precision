//! The reserved write: exact emission into the engine, and the refusal to commit an incomplete one.

use std::io::{self, Write};
use std::ops::ControlFlow;

use precision_store::{
    CommitError, ReserveError, ReservedFillError, Store, StoreRead, StoreWriter, TableName,
};
use precision_store_redb::RedbStore;

const LETTERS: TableName<'static> = precision_store::table_name!("letters");

fn open() -> (tempfile::TempDir, RedbStore) {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("state.redb")).unwrap();
    (directory, store)
}

fn refused() -> io::Error {
    io::Error::other("the emitter refused the reservation")
}

#[test]
fn a_reserved_value_is_read_back_through_the_guarded_visitor_and_committed() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer
        .reserve(LETTERS, b"a", 5, |fill| {
            fill.write_all(b"hello").map(ControlFlow::Continue)
        })
        .unwrap()
        .continue_value()
        .expect("reservation completed");
    let mut seen = Vec::new();
    writer
        .visit(LETTERS, b"a", &mut |_, value| {
            seen.extend_from_slice(value);
            std::ops::ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(seen, b"hello");
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"a").unwrap(), Some(b"hello".to_vec()));
}

#[test]
fn a_reserved_write_replaces_the_existing_value() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(LETTERS, b"a", b"old value").unwrap();
    writer.commit().unwrap();
    let mut writer = store.write().unwrap();
    writer
        .reserve(LETTERS, b"a", 3, |fill| {
            fill.write_all(b"new").map(ControlFlow::Continue)
        })
        .unwrap()
        .continue_value()
        .expect("reservation completed");
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"a").unwrap(), Some(b"new".to_vec()));
}

#[test]
fn a_failed_emitter_blocks_the_commit_and_leaves_the_store_writable() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(LETTERS, b"a", b"kept").unwrap();
    writer.commit().unwrap();
    let mut writer = store.write().unwrap();
    let outcome = writer.reserve(LETTERS, b"a", 4, |fill| {
        fill.write_all(b"xy")?;
        Err::<ControlFlow<()>, io::Error>(refused())
    });
    assert!(matches!(outcome, Err(ReserveError::Emitter(_))));
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    let mut unrelated = store.write().unwrap();
    unrelated.put(LETTERS, b"b", b"fresh").unwrap();
    unrelated.commit().unwrap();
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"a").unwrap(), Some(b"kept".to_vec()));
    assert_eq!(reader.get(LETTERS, b"b").unwrap(), Some(b"fresh".to_vec()));
}

#[test]
fn a_stopped_emitter_blocks_commit_and_preserves_the_previous_value() {
    for emitted in [&b"xy"[..], &b"full"[..]] {
        let (_directory, store) = open();
        let mut writer = store.write().unwrap();
        writer.put(LETTERS, b"a", b"kept").unwrap();
        writer.commit().unwrap();

        let mut writer = store.write().unwrap();
        let outcome = writer.reserve(LETTERS, b"a", 4, |fill| {
            fill.write_all(emitted)?;
            Ok::<_, io::Error>(ControlFlow::Break(()))
        });
        assert!(matches!(outcome, Ok(ControlFlow::Break(()))));
        assert!(matches!(
            writer.commit(),
            Err(CommitError::IncompleteReservation)
        ));
        let reader = store.read().unwrap();
        assert_eq!(reader.get(LETTERS, b"a").unwrap(), Some(b"kept".to_vec()));
    }
}

#[test]
fn an_emitter_failure_after_exact_fill_blocks_commit() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(LETTERS, b"a", b"kept").unwrap();
    writer.commit().unwrap();
    let mut writer = store.write().unwrap();
    let outcome = writer.reserve(LETTERS, b"a", 4, |fill| {
        fill.write_all(b"full")?;
        Err::<ControlFlow<()>, _>(refused())
    });
    assert!(matches!(outcome, Err(ReserveError::Emitter(_))));
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"a").unwrap(), Some(b"kept".to_vec()));
}

#[test]
fn a_short_emission_is_refused_and_blocks_the_commit() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    let outcome = writer.reserve(LETTERS, b"a", 4, |fill| {
        fill.write_all(b"xy").map(ControlFlow::Continue)
    });
    assert!(matches!(
        outcome,
        Err(ReserveError::Fill(ReservedFillError::Short {
            expected: 4,
            written: 2
        }))
    ));
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"a").unwrap(), None);
}

#[test]
fn a_later_exact_reservation_does_not_lift_an_earlier_refusal() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    assert!(
        writer
            .reserve(LETTERS, b"a", 4, |fill| fill
                .write_all(b"xy")
                .map(ControlFlow::Continue))
            .is_err()
    );
    writer
        .reserve(LETTERS, b"b", 2, |fill| {
            fill.write_all(b"ok").map(ControlFlow::Continue)
        })
        .unwrap()
        .continue_value()
        .expect("reservation completed");
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"b").unwrap(), None);
}

#[test]
fn a_long_emission_is_refused_and_blocks_the_commit() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    let outcome = writer.reserve(LETTERS, b"a", 2, |fill| {
        fill.write_all(b"xyz").map(ControlFlow::Continue)
    });
    assert!(matches!(
        outcome,
        Err(ReserveError::Fill(ReservedFillError::Long {
            expected: 2,
            written: 0,
            additional: 3
        }))
    ));
    assert!(matches!(
        writer.commit(),
        Err(CommitError::IncompleteReservation)
    ));
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"a").unwrap(), None);
}

#[test]
fn a_reserved_write_replaces_a_value_written_earlier_in_the_same_transaction() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(LETTERS, b"a", b"first, longer value").unwrap();
    writer
        .reserve(LETTERS, b"a", 3, |fill| {
            fill.write_all(b"new").map(ControlFlow::Continue)
        })
        .unwrap()
        .continue_value()
        .expect("reservation completed");
    writer
        .reserve(LETTERS, b"a", 9, |fill| {
            fill.write_all(b"newer one").map(ControlFlow::Continue)
        })
        .unwrap()
        .continue_value()
        .expect("reservation completed");
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    assert_eq!(
        reader.get(LETTERS, b"a").unwrap(),
        Some(b"newer one".to_vec()),
        "the last write of the transaction is the stored value, whatever lengths came before"
    );
}

#[test]
fn a_reserved_write_in_one_table_leaves_the_other_keys_and_tables_alone() {
    const DIGITS: TableName<'static> = precision_store::table_name!("digits");
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(LETTERS, b"a", b"old").unwrap();
    writer.put(LETTERS, b"b", b"neighbour").unwrap();
    writer.put(DIGITS, b"a", b"other table").unwrap();
    writer.commit().unwrap();
    let mut writer = store.write().unwrap();
    writer
        .reserve(LETTERS, b"a", 5, |fill| {
            fill.write_all(b"fresh").map(ControlFlow::Continue)
        })
        .unwrap()
        .continue_value()
        .expect("reservation completed");
    writer.commit().unwrap();
    let reader = store.read().unwrap();
    assert_eq!(reader.get(LETTERS, b"a").unwrap(), Some(b"fresh".to_vec()));
    assert_eq!(
        reader.get(LETTERS, b"b").unwrap(),
        Some(b"neighbour".to_vec())
    );
    assert_eq!(
        reader.get(DIGITS, b"a").unwrap(),
        Some(b"other table".to_vec())
    );
}

#[test]
fn a_reserved_replacement_of_an_earlier_transaction_value_vanishes_with_a_dropped_writer() {
    let (_directory, store) = open();
    let mut writer = store.write().unwrap();
    writer.put(LETTERS, b"a", b"committed earlier").unwrap();
    writer.commit().unwrap();
    let mut writer = store.write().unwrap();
    writer
        .reserve(LETTERS, b"a", 4, |fill| {
            fill.write_all(b"gone").map(ControlFlow::Continue)
        })
        .unwrap()
        .continue_value()
        .expect("reservation completed");
    drop(writer);
    let reader = store.read().unwrap();
    assert_eq!(
        reader.get(LETTERS, b"a").unwrap(),
        Some(b"committed earlier".to_vec()),
        "the value of the earlier transaction is the committed one until a commit replaces it"
    );
}
