use precision_store::{Store, StoreRead, StoreWriter, TableName};

pub(crate) fn discard_catalog(directory: &precision_fixtures::ProjectDirectory) {
    let path = directory
        .root()
        .join(precision_project::constants::LOCAL_STATE_DIRECTORY)
        .join(precision_project::constants::STORE_FILE_NAME);
    let store = precision_store_redb::RedbStore::open(&path).unwrap();
    let mut writer = store.write().unwrap();
    for (table, key) in [
        (
            TableName::new("derived-catalog-g1").unwrap(),
            b"current".as_slice(),
        ),
        (
            TableName::new("state").unwrap(),
            b"derived-initialized".as_slice(),
        ),
    ] {
        assert!(writer.get(table, key).unwrap().is_some());
    }
    let discarded = precision_journal::DerivedDiscard::purge(&mut writer).unwrap();
    assert_eq!(discarded.catalog, 1);
    assert!(discarded.attestations > 0);
    assert!(discarded.initialized_marker);
    for (table, key) in [
        (
            TableName::new("derived-catalog-g1").unwrap(),
            b"current".as_slice(),
        ),
        (
            TableName::new("state").unwrap(),
            b"derived-initialized".as_slice(),
        ),
    ] {
        assert!(writer.get(table, key).unwrap().is_none());
    }
    for table in [
        "derived-namespaces-g1",
        "derived-items-g1",
        "derived-owners-g1",
        "derived-elements-g1",
    ] {
        assert!(
            writer
                .scan_from(TableName::new(table).unwrap(), &[], 1)
                .unwrap()
                .is_empty(),
            "a catalogue loss left rows of {table}"
        );
    }
    writer.commit().unwrap();
}
