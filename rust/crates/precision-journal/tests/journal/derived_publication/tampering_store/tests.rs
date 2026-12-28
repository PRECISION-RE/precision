use super::*;
use precision_store::StoreWriter;

#[test]
fn every_row_read_entrance_substitutes_only_existing_values_and_keeps_keys_and_order() {
    let (_directory, store) = populated_store();
    let target = TableName::new("substituted-values").unwrap();
    let other = TableName::new("unchanged-values").unwrap();
    let original = vec![
        KeyValue::new(vec![1], b"first".to_vec()),
        KeyValue::new(vec![2], b"second".to_vec()),
    ];
    let reader = store.read().unwrap();
    assert!(!reader.has_stable_read_view());
    assert_read_entrances(&reader, target, &original);
    store.tamper.arm(target.as_str(), b"damaged".to_vec());
    let replaced = vec![
        KeyValue::new(vec![1], b"damaged".to_vec()),
        KeyValue::new(vec![2], b"damaged".to_vec()),
    ];
    assert_read_entrances(&reader, target, &replaced);
    assert_read_entrances(
        &reader,
        other,
        &[KeyValue::new(vec![1], b"untouched".to_vec())],
    );
}

fn assert_read_entrances(reader: &TamperingReader, table: TableName<'_>, expected: &[KeyValue]) {
    for entry in expected {
        assert_eq!(
            reader.get(table, entry.key()).unwrap().as_deref(),
            Some(entry.value())
        );
        let mut visited = 0;
        assert_eq!(
            reader
                .visit(table, entry.key(), &mut |key, value| {
                    visited += 1;
                    assert_eq!(key, entry.key());
                    assert_eq!(value, entry.value());
                    ControlFlow::Continue(())
                })
                .unwrap(),
            VisitOutcome::Exhausted
        );
        assert_eq!(visited, 1);
    }
    let mut ranged = Vec::new();
    assert_eq!(
        reader
            .visit_range(
                table,
                Bound::Included(&[1]),
                Bound::Excluded(&[3]),
                &mut |key, value| {
                    ranged.push(KeyValue::new(key.to_vec(), value.to_vec()));
                    ControlFlow::Continue(())
                }
            )
            .unwrap(),
        VisitOutcome::Exhausted
    );
    assert_eq!(ranged, expected);
    assert_eq!(reader.scan_from(table, &[1], 10).unwrap(), expected);
    assert_eq!(reader.scan_range(table, &[1], &[3], 10).unwrap(), expected);
    assert_eq!(reader.last(table).unwrap().as_ref(), expected.last());
    assert_eq!(
        reader
            .visit_last(table, &mut |key, value| {
                let last = expected.last().unwrap();
                assert_eq!(key, last.key());
                assert_eq!(value, last.value());
                ControlFlow::Continue(())
            })
            .unwrap(),
        VisitOutcome::Exhausted
    );
    assert!(reader.get(table, &[3]).unwrap().is_none());
    assert_eq!(
        reader
            .visit(table, &[3], &mut |_, _| panic!(
                "absent row was manufactured"
            ))
            .unwrap(),
        VisitOutcome::Absent
    );
    assert_eq!(
        reader
            .visit_range(
                table,
                Bound::Included(&[3]),
                Bound::Unbounded,
                &mut |_, _| panic!("empty range was manufactured")
            )
            .unwrap(),
        VisitOutcome::Exhausted
    );
}

#[test]
fn a_borrowed_replacement_keeps_its_value_across_rearm_and_preserves_the_first_stop() {
    let (_directory, store) = populated_store();
    let target = TableName::new("substituted-values").unwrap();
    store
        .tamper
        .arm(target.as_str(), b"first replacement".to_vec());
    let reader = store.read().unwrap();
    let mut visited = 0;
    assert_eq!(
        reader
            .visit_range(
                target,
                Bound::Unbounded,
                Bound::Unbounded,
                &mut |key, value| {
                    visited += 1;
                    assert_eq!(key, &[1]);
                    store
                        .tamper
                        .arm(target.as_str(), b"next replacement".to_vec());
                    assert_eq!(value, b"first replacement");
                    ControlFlow::Break(())
                }
            )
            .unwrap(),
        VisitOutcome::Stopped
    );
    assert_eq!(visited, 1);
    assert_eq!(
        reader.get(target, &[2]).unwrap().unwrap(),
        b"next replacement"
    );
}

fn populated_store() -> (tempfile::TempDir, TamperingStore) {
    let directory = tempfile::tempdir().unwrap();
    let store = TamperingStore::open(&directory.path().join("tampering.redb")).unwrap();
    let target = TableName::new("substituted-values").unwrap();
    let other = TableName::new("unchanged-values").unwrap();
    let mut writer = store.write().unwrap();
    writer.put(target, &[1], b"first").unwrap();
    writer.put(target, &[2], b"second").unwrap();
    writer.put(other, &[1], b"untouched").unwrap();
    writer.commit().unwrap();
    (directory, store)
}
