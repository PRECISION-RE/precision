use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use precision_store::{
    StoreError, StoreRead, StoreWriter, TableInspection, TableName, VisitOutcome,
};
use redb::{
    Database, MultimapTableDefinition, ReadableDatabase, TableDefinition, TableMetadataError,
};

use super::RedbWriter;

const BEFORE: TableName<'static> = precision_store::table_name!("before");
const AFTER: TableName<'static> = precision_store::table_name!("after");

fn names(writer: &RedbWriter) -> Vec<String> {
    let mut names = Vec::new();
    writer
        .visit_table_metadata(&mut |raw| {
            assert!(raw.name_bytes().len() <= "before".len());
            assert!(raw.definition_length() <= 256);
            names.push(raw.validate().unwrap().name.as_str().to_owned());
            ControlFlow::Continue(())
        })
        .unwrap();
    names
}

#[test]
fn current_metadata_tracks_closed_creation_rename_and_table_deletion() {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::create(directory.path().join("staged.redb")).unwrap();
    let mut writer = RedbWriter::new(database.begin_write().unwrap(), Arc::default());
    assert_eq!(names(&writer), Vec::<String>::new());
    writer.put(BEFORE, b"2", b"20").unwrap();
    assert_eq!(names(&writer), ["before"]);
    assert_eq!(writer.get(BEFORE, b"2").unwrap(), Some(b"20".to_vec()));
    {
        let entrance = writer.entrance().unwrap();
        entrance
            .transaction
            .rename_table(
                TableDefinition::<&[u8], &[u8]>::new("before"),
                TableDefinition::<&[u8], &[u8]>::new("after"),
            )
            .unwrap();
    }
    assert_eq!(names(&writer), ["after"]);
    assert_eq!(
        writer.inspect_table(BEFORE).unwrap(),
        TableInspection::Missing
    );
    assert_eq!(writer.get(AFTER, b"2").unwrap(), Some(b"20".to_vec()));
    {
        let entrance = writer.entrance().unwrap();
        assert!(
            entrance
                .transaction
                .delete_table(TableDefinition::<&[u8], &[u8]>::new("after"))
                .unwrap()
        );
    }
    assert_eq!(names(&writer), Vec::<String>::new());
    assert_eq!(
        writer.inspect_table(AFTER).unwrap(),
        TableInspection::Missing
    );
    assert_eq!(writer.get(AFTER, b"2").unwrap(), None);
    writer.commit().unwrap();
    let read = database.begin_read().unwrap();
    assert_eq!(
        read.visit_table_metadata(&mut |_| panic!("deleted tables stay absent"))
            .unwrap(),
        ControlFlow::Continue(())
    );
}

#[test]
fn actual_engine_transaction_poison_retains_its_distinct_typed_source() {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::create(directory.path().join("engine-poison.redb")).unwrap();
    let transaction = database.begin_write().unwrap();
    {
        let mut table = transaction
            .open_table(TableDefinition::<&[u8], &[u8]>::new("before"))
            .unwrap();
        table.insert(b"2".as_slice(), b"20".as_slice()).unwrap();
    }
    {
        let mut table = transaction
            .open_table(TableDefinition::<&[u8], &[u8]>::new("before"))
            .unwrap();
        assert!(
            catch_unwind(AssertUnwindSafe(
                || table.retain(|_, _| panic!("predicate unwind"))
            ))
            .is_err()
        );
    }
    let writer = RedbWriter::new(transaction, Arc::default());
    for error in [
        writer.inspect_table(BEFORE).unwrap_err(),
        writer.get(BEFORE, b"2").unwrap_err(),
        writer
            .visit_table_metadata(&mut |_| panic!("poison never visits"))
            .unwrap_err(),
    ] {
        let StoreError::Backend(source) = error else {
            panic!("engine source required")
        };
        assert!(matches!(
            std::error::Error::source(&source)
                .unwrap()
                .downcast_ref::<TableMetadataError>(),
            Some(TableMetadataError::TransactionPoisoned)
        ));
    }
}

#[test]
fn backend_poison_causes_are_never_collapsed_into_wrapper_poison() {
    for cause in [
        TableMetadataError::MetadataLockPoisoned,
        TableMetadataError::TransactionPoisoned,
    ] {
        let expected_metadata_lock = matches!(cause, TableMetadataError::MetadataLockPoisoned);
        let error = crate::access::backend(cause);
        let StoreError::Backend(source) = error else {
            panic!("engine source required")
        };
        let typed = std::error::Error::source(&source)
            .unwrap()
            .downcast_ref::<TableMetadataError>()
            .unwrap();
        assert_eq!(
            matches!(typed, TableMetadataError::MetadataLockPoisoned),
            expected_metadata_lock
        );
    }
}

#[test]
fn metadata_reentry_keeps_the_first_stop_and_the_entrance_healthy() {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::create(directory.path().join("reentry.redb")).unwrap();
    let mut writer = RedbWriter::new(database.begin_write().unwrap(), Arc::default());
    writer.put(BEFORE, b"2", b"20").unwrap();
    let mut visits = 0;
    assert_eq!(
        writer
            .visit_table_metadata(&mut |_| {
                visits += 1;
                assert!(matches!(
                    writer.inspect_table(BEFORE),
                    Err(StoreError::Busy)
                ));
                ControlFlow::Break(())
            })
            .unwrap(),
        VisitOutcome::Stopped
    );
    assert_eq!(visits, 1);
    assert_eq!(writer.get(BEFORE, b"2").unwrap(), Some(b"20".to_vec()));
}

#[test]
fn an_engine_refused_reservation_leaves_the_transaction_uncommittable() {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::create(directory.path().join("refused.redb")).unwrap();
    let mut writer = RedbWriter::new(database.begin_write().unwrap(), Arc::default());
    // The engine refuses a value longer than its limit before it allocates anything.
    let oversized = 3 * 1024 * 1024 * 1024 + 1;
    let refused = writer.reserve(BEFORE, b"1", oversized, |_| {
        Ok::<_, std::convert::Infallible>(std::ops::ControlFlow::Continue(()))
    });
    assert!(
        matches!(
            refused,
            Err(precision_store::ReserveError::Store(StoreError::Backend(_)))
        ),
        "the engine refuses the oversized reservation"
    );
    assert!(
        matches!(
            writer.commit(),
            Err(precision_store::CommitError::IncompleteReservation)
        ),
        "a refused reservation leaves the transaction uncommittable"
    );
    let read = database.begin_read().unwrap();
    assert!(
        read.open_table(TableDefinition::<&[u8], &[u8]>::new("before"))
            .is_err(),
        "nothing from the refused transaction is stored"
    );
}

#[test]
fn a_dropped_table_is_gone_with_its_rows_whatever_its_kind_and_types() {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::create(directory.path().join("dropped.redb")).unwrap();
    let mut writer = RedbWriter::new(database.begin_write().unwrap(), Arc::default());
    writer.put(BEFORE, b"1", b"10").unwrap();
    {
        let entrance = writer.entrance().unwrap();
        let mut typed = entrance
            .transaction
            .open_table(TableDefinition::<u64, u64>::new("typed"))
            .unwrap();
        typed.insert(1, 1).unwrap();
        drop(typed);
        let mut many = entrance
            .transaction
            .open_multimap_table(MultimapTableDefinition::<&[u8], &[u8]>::new("many"))
            .unwrap();
        many.insert(b"1".as_slice(), b"10".as_slice()).unwrap();
    }
    assert_eq!(names(&writer).len(), 3);
    for table in [
        BEFORE,
        precision_store::table_name!("typed"),
        precision_store::table_name!("many"),
    ] {
        writer.drop_table(table).unwrap();
        assert_eq!(
            writer.inspect_table(table).unwrap(),
            TableInspection::Missing,
            "{} is gone",
            table.as_str()
        );
    }
    assert_eq!(names(&writer), Vec::<String>::new());
    writer
        .drop_table(AFTER)
        .expect("a table that does not exist is already removed");
}

#[test]
fn a_dropped_table_returns_with_its_rows_when_the_transaction_rolls_back() {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::create(directory.path().join("rolled-back.redb")).unwrap();
    let mut first = RedbWriter::new(database.begin_write().unwrap(), Arc::default());
    first.put(BEFORE, b"1", b"10").unwrap();
    first.commit().unwrap();
    let mut second = RedbWriter::new(database.begin_write().unwrap(), Arc::default());
    second.drop_table(BEFORE).unwrap();
    assert_eq!(
        second.inspect_table(BEFORE).unwrap(),
        TableInspection::Missing
    );
    drop(second);
    let third = RedbWriter::new(database.begin_write().unwrap(), Arc::default());
    assert_eq!(third.get(BEFORE, b"1").unwrap(), Some(b"10".to_vec()));
}
