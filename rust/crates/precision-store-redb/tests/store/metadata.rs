use std::ops::ControlFlow;

use precision_store::{Store, StoreRead, TableInspection, TableKind, TableName, VisitOutcome};
use precision_store_redb::RedbStore;
use redb::{Database, MultimapTableDefinition, TableDefinition};

const LARGE_METADATA_BYTES: usize = 1_048_576;
const METADATA_ALLOWANCE_BYTES: usize = 256;

#[derive(Debug)]
struct HugeType;

impl redb::Value for HugeType {
    type SelfType<'value> = Self;
    type AsBytes<'value> = &'value [u8];

    fn fixed_width() -> Option<usize> {
        Some(0)
    }

    fn from_bytes<'value>(_: &'value [u8]) -> Self::SelfType<'value>
    where
        Self: 'value,
    {
        Self
    }

    fn as_bytes<'value, 'source: 'value>(
        _: &'value Self::SelfType<'source>,
    ) -> Self::AsBytes<'value>
    where
        Self: 'source,
    {
        &[]
    }

    fn type_name() -> redb::TypeName {
        redb::TypeName::new(&"x".repeat(LARGE_METADATA_BYTES))
    }
}

impl redb::Key for HugeType {
    fn compare(left: &[u8], right: &[u8]) -> std::cmp::Ordering {
        left.cmp(right)
    }
}

fn open() -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("metadata.redb");
    (directory, path)
}

#[test]
fn both_table_kinds_are_borrowed_and_early_stop_does_not_visit_another_name() {
    let (_directory, path) = open();
    {
        let database = Database::create(&path).unwrap();
        let writer = database.begin_write().unwrap();
        drop(
            writer
                .open_table(TableDefinition::<&[u8], &[u8]>::new("normal"))
                .unwrap(),
        );
        drop(
            writer
                .open_multimap_table(MultimapTableDefinition::<&[u8], &[u8]>::new("multimap"))
                .unwrap(),
        );
        writer.commit().unwrap();
    }
    let store = RedbStore::open(&path).unwrap();
    let reader = store.read().unwrap();
    let writer = store.write().unwrap();
    for view in [&reader as &dyn StoreRead, &writer as &dyn StoreRead] {
        let mut kinds = Vec::new();
        assert_eq!(
            view.visit_table_metadata(&mut |raw| {
                assert!(raw.name_bytes().len() <= METADATA_ALLOWANCE_BYTES);
                assert!(raw.definition_length() <= METADATA_ALLOWANCE_BYTES);
                let validated = raw.validate().unwrap();
                assert_eq!(validated.entries, 0);
                assert_ne!(validated.key_type, b"");
                assert_ne!(validated.value_type, b"");
                kinds.push(validated.kind);
                ControlFlow::Continue(())
            })
            .unwrap(),
            VisitOutcome::Exhausted
        );
        assert!(kinds.contains(&TableKind::Normal));
        assert!(kinds.contains(&TableKind::Multimap));
        let mut visits = 0;
        assert_eq!(
            view.visit_table_metadata(&mut |_| {
                visits += 1;
                ControlFlow::Break(())
            })
            .unwrap(),
            VisitOutcome::Stopped
        );
        assert_eq!(visits, 1);
    }
}

#[test]
fn huge_names_are_refused_from_raw_framing_before_validation_or_retention() {
    for multimap in [false, true] {
        let (_directory, path) = open();
        let huge = "x".repeat(LARGE_METADATA_BYTES);
        {
            let database = Database::create(&path).unwrap();
            let writer = database.begin_write().unwrap();
            if multimap {
                drop(
                    writer
                        .open_multimap_table(MultimapTableDefinition::<&[u8], &[u8]>::new(&huge))
                        .unwrap(),
                );
            } else {
                drop(
                    writer
                        .open_table(TableDefinition::<&[u8], &[u8]>::new(&huge))
                        .unwrap(),
                );
            }
            writer.commit().unwrap();
        }
        let store = RedbStore::open(&path).unwrap();
        let reader = store.read().unwrap();
        let writer = store.write().unwrap();
        for view in [&reader as &dyn StoreRead, &writer as &dyn StoreRead] {
            let mut refused_length = None;
            assert_eq!(
                view.visit_table_metadata(&mut |raw| {
                    assert_eq!(raw.name_bytes().len(), LARGE_METADATA_BYTES);
                    refused_length = Some(raw.name_bytes().len());
                    ControlFlow::Break(())
                })
                .unwrap(),
                VisitOutcome::Stopped
            );
            assert_eq!(refused_length, Some(LARGE_METADATA_BYTES));
            let name = TableName::new(&huge).unwrap();
            assert_eq!(
                view.inspect_table(name).unwrap(),
                if multimap {
                    TableInspection::Mismatched
                } else {
                    TableInspection::Empty
                }
            );
        }
    }
}

#[test]
fn huge_key_and_value_type_definitions_refuse_before_owned_type_decoding() {
    for multimap in [false, true] {
        for key_type in [false, true] {
            let (_directory, path) = open();
            {
                let database = Database::create(&path).unwrap();
                let writer = database.begin_write().unwrap();
                match (multimap, key_type) {
                    (false, false) => drop(
                        writer
                            .open_table(TableDefinition::<&[u8], HugeType>::new("typed"))
                            .unwrap(),
                    ),
                    (false, true) => drop(
                        writer
                            .open_table(TableDefinition::<HugeType, &[u8]>::new("typed"))
                            .unwrap(),
                    ),
                    (true, false) => drop(
                        writer
                            .open_multimap_table(MultimapTableDefinition::<&[u8], HugeType>::new(
                                "typed",
                            ))
                            .unwrap(),
                    ),
                    (true, true) => drop(
                        writer
                            .open_multimap_table(MultimapTableDefinition::<HugeType, &[u8]>::new(
                                "typed",
                            ))
                            .unwrap(),
                    ),
                }
                writer.commit().unwrap();
            }
            let store = RedbStore::open(&path).unwrap();
            let reader = store.read().unwrap();
            let writer = store.write().unwrap();
            for view in [&reader as &dyn StoreRead, &writer as &dyn StoreRead] {
                let mut refused = false;
                assert_eq!(
                    view.visit_table_metadata(&mut |raw| {
                        assert_eq!(raw.name_bytes(), b"typed");
                        assert!(raw.definition_length() > LARGE_METADATA_BYTES);
                        refused = true;
                        ControlFlow::Break(())
                    })
                    .unwrap(),
                    VisitOutcome::Stopped
                );
                assert!(refused);
                assert_eq!(
                    view.inspect_table(precision_store::table_name!("typed"))
                        .unwrap(),
                    TableInspection::Mismatched
                );
            }
        }
    }
}
