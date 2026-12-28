//! The layout reads of an admission all come before its first write.

use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory};
use precision_store::{Store, StoreRead, StoreWriter, TableInspection, TableName};
use precision_store_redb::RedbStore;

use super::journal::Journal;
use crate::constants::{SCHEMA_KEY, STATE_TABLE};
use crate::schema::{
    FamilyDescriptor, FamilyGeneration, FamilyRole, NamespaceRoute, StoreSchemaVersion,
    family_table_name,
};

/// A legacy derived table that holds no row: the content an admitted predecessor discards.
const LEGACY_TABLE: &str = "derived-namespaces";

fn admit_layout(
    writer: &mut <RedbStore as Store>::Writer,
    supported: &StoreSchemaVersion,
    family_layout: &StoreSchemaVersion,
) -> Result<crate::StoreSchemaAdmission, crate::JournalError> {
    let bounds = ResourceBounds::default();
    Journal::<RedbStore>::admit_layout(
        writer,
        supported,
        family_layout,
        &ScopedMemory::new(&bounds),
        &|| Ok(()),
    )
    .map(|admission| {
        admission
            .continue_value()
            .expect("fixture has no projection stop")
    })
}

#[test]
fn layout_checks_decode_invalid_routes_borrowed_and_admit_exact_header_probes_on_the_callers_account()
 {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("wide-route.redb")).unwrap();
    let generation = FamilyGeneration::FIRST;
    let name = family_table_name(FamilyRole::Namespaces, generation);
    let headers = TableName::new(&name).unwrap();
    let suffix = vec![0xa5; 64 * 1024];
    let route = NamespaceRoute::key(&suffix);
    let malformed = vec![0xff; 64 * 1024];
    let mut writer = store.write().unwrap();
    Journal::<RedbStore>::write_first_family_layout(&mut writer, &StoreSchemaVersion::current())
        .unwrap();
    writer.put(headers, &suffix, b"opaque header").unwrap();
    writer.put(STATE_TABLE, &route, &malformed).unwrap();
    writer.commit().unwrap();

    let limit = 4096;
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(123).unwrap();
    let failure =
        Journal::<RedbStore>::check_store_layout_in(&store, &memory, &|| Ok(())).unwrap_err();
    assert!(matches!(
        failure,
        crate::JournalError::NamespaceRouteRefused {
            source: crate::LayoutDirectoryError::UnknownVersion { version: 0xff },
        }
    ));
    assert_eq!(memory.retained_bytes(), 123);

    let mut writer = store.write().unwrap();
    let valid_route = NamespaceRoute::of(generation).encode();
    writer.put(STATE_TABLE, &route, &valid_route).unwrap();
    writer.commit().unwrap();
    let failure =
        Journal::<RedbStore>::check_store_layout_in(&store, &memory, &|| Ok(())).unwrap_err();
    assert!(
        matches!(failure, crate::JournalError::Derived(crate::DerivedError::Bound(
        ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
    )) if actual == limit && attempted >= route.len() as u64)
    );
    assert!(!failure.is_store_layout_refusal());
    assert_eq!(memory.retained_bytes(), 123);
    assert_eq!(
        store
            .read()
            .unwrap()
            .get(STATE_TABLE, &route)
            .unwrap()
            .as_deref(),
        Some(valid_route.as_slice())
    );
    drop(sibling);

    assert_eq!(
        Journal::<RedbStore>::check_store_layout(&store).unwrap(),
        crate::StoreSchemaAdmission::Current
    );
}

#[test]
fn the_returned_layout_refusal_keeps_the_original_charge_for_its_names() {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("reserved-tables.redb")).unwrap();
    let mut writer = store.write().unwrap();
    let names: Vec<_> = (0..12)
        .map(|index| format!("derived-items-reserved-{index:02}-{}", "x".repeat(32)))
        .collect();
    for name in &names {
        writer
            .put(TableName::new(name).unwrap(), b"key", b"unchanged")
            .unwrap();
    }
    writer.commit().unwrap();

    let bounds = ResourceBounds::builder().pass_memory_bytes(8192).build();
    let memory = ScopedMemory::new(&bounds);
    let _sibling = memory.reserve(123).unwrap();
    let mut anchor = memory.reserve(1).unwrap();
    let _detached_anchor = anchor.detach().unwrap();
    let before = memory.retained_bytes();
    let refusal =
        Journal::<RedbStore>::check_store_layout_in(&store, &memory, &|| Ok(())).unwrap_err();
    assert!(matches!(&refusal, crate::JournalError::StoreLayoutRefused {
        refusal: crate::StoreLayoutRefusal::ReservedTableName { names: reported },
        diagnostic_memory: Some(_), ..
    } if *reported == names));
    let name_bytes = names
        .iter()
        .map(|name| name.len() + size_of::<String>())
        .sum::<usize>();
    let custody_bytes = crate::derived::shared_allocation_size::<
        precision_resource_bounds::DetachedMemoryReservation,
    >()
    .unwrap();
    assert_eq!(
        memory.retained_bytes(),
        before + name_bytes as u64 + custody_bytes
    );
    drop(refusal);
    assert_eq!(memory.retained_bytes(), before);
}

#[test]
fn a_refusal_of_the_family_directory_comes_before_the_predecessor_purge() {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("admission.redb")).unwrap();
    let legacy = TableName::new(LEGACY_TABLE).unwrap();
    {
        let mut writer = store.write().unwrap();
        writer
            .put(
                STATE_TABLE,
                SCHEMA_KEY,
                StoreSchemaVersion::previous_representation()
                    .to_string()
                    .as_bytes(),
            )
            .unwrap();
        writer.put(legacy, b"row", b"value").unwrap();
        writer.delete(legacy, b"row").unwrap();
        writer
            .put(
                STATE_TABLE,
                &FamilyDescriptor::key(FamilyGeneration::FIRST),
                b"not a descriptor",
            )
            .unwrap();
        writer.commit().unwrap();
    }
    let mut writer = store.write().unwrap();
    assert_ne!(
        writer.inspect_table(legacy).unwrap(),
        TableInspection::Missing,
        "the fixture holds the table the predecessor purge drops"
    );

    let refused = admit_layout(
        &mut writer,
        &StoreSchemaVersion::current(),
        &StoreSchemaVersion::family_layout(),
    );

    assert_eq!(
        refused
            .as_ref()
            .err()
            .and_then(crate::JournalError::store_layout_refusal_kind),
        Some("family-descriptor"),
        "a descriptor that does not validate is refused as such: {refused:?}"
    );
    assert_ne!(
        writer.inspect_table(legacy).unwrap(),
        TableInspection::Missing,
        "the refusal followed the predecessor purge inside the writer"
    );
}

/// A store of the control-bearing predecessor schema: the first family layout written under that schema.
fn predecessor_store(directory: &tempfile::TempDir) -> RedbStore {
    let store = RedbStore::open(&directory.path().join("predecessor.redb")).unwrap();
    let mut writer = store.write().unwrap();
    Journal::<RedbStore>::write_first_family_layout(
        &mut writer,
        &StoreSchemaVersion::control_predecessor(),
    )
    .unwrap();
    writer.commit().unwrap();
    store
}

#[test]
fn the_family_layout_version_decides_whether_the_control_bearing_predecessor_is_re_stamped() {
    let directory = tempfile::tempdir().unwrap();
    let store = predecessor_store(&directory);
    let next = StoreSchemaVersion::new(0, 0, 5);
    let predecessor = StoreSchemaVersion::control_predecessor();

    let restamped = admit_layout(&mut store.write().unwrap(), &next, &next);
    let refused = admit_layout(&mut store.write().unwrap(), &next, &predecessor);

    assert!(
        matches!(
            &restamped,
            Ok(crate::StoreSchemaAdmission::Restamped { from, to }) if *from == predecessor && *to == next
        ),
        "the family layout names the supported version: {restamped:?}"
    );
    assert!(
        matches!(
            &refused,
            Err(crate::JournalError::StoreLayoutRefused {
                refusal: crate::StoreLayoutRefusal::ControlOnOlderSchema,
                ..
            })
        ),
        "the family layout still names the predecessor: {refused:?}"
    );
}

#[test]
fn the_first_open_updates_only_the_predecessor_stamp_and_the_second_open_is_current() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("controlled.redb");
    let bounds = ResourceBounds::default();
    let open = || {
        Journal::open(
            RedbStore::open(&path).unwrap(),
            directory.path(),
            bounds,
            &ScopedMemory::new(&bounds),
            &|| Ok(()),
        )
        .unwrap()
        .continue_value()
        .expect("uninterrupted layout admission")
    };
    let predecessor = StoreSchemaVersion::control_predecessor();
    let current = StoreSchemaVersion::current();
    let expected = {
        let journal = open();
        let original = precision_fixtures::all_table_rows(&journal.store);
        let mut writer = journal.store.write().unwrap();
        writer
            .put(STATE_TABLE, SCHEMA_KEY, predecessor.to_string().as_bytes())
            .unwrap();
        writer.commit().unwrap();
        original
    };
    {
        let journal = open();
        assert_eq!(
            journal.schema_admission(),
            &crate::StoreSchemaAdmission::Restamped {
                from: predecessor,
                to: current,
            }
        );
        assert_eq!(precision_fixtures::all_table_rows(&journal.store), expected);
    }
    let reopened = open();
    assert_eq!(
        reopened.schema_admission(),
        &crate::StoreSchemaAdmission::Current
    );
    assert_eq!(
        precision_fixtures::all_table_rows(&reopened.store),
        expected
    );
}

#[test]
fn a_predecessor_store_under_the_retired_tag_is_refused_after_the_re_stamp_is_active_and_keeps_its_schema()
 {
    for tag in [1, 2] {
        let directory = tempfile::tempdir().unwrap();
        let store = predecessor_store(&directory);
        {
            let mut writer = store.write().unwrap();
            writer
                .put(STATE_TABLE, crate::schema::LAYOUT_CONTROL_KEY, &[tag, 1])
                .unwrap();
            writer.commit().unwrap();
        }
        let next = StoreSchemaVersion::new(0, 0, 5);

        let refused = admit_layout(&mut store.write().unwrap(), &next, &next);

        assert!(
            matches!(
                &refused,
                Err(crate::JournalError::LayoutControlRefused {
                    source: crate::LayoutControlError::UnknownTag { tag: found }
                }) if *found == tag
            ),
            "{refused:?}"
        );
        assert_eq!(
            store
                .read()
                .unwrap()
                .get(STATE_TABLE, SCHEMA_KEY)
                .unwrap()
                .as_deref(),
            Some(
                StoreSchemaVersion::control_predecessor()
                    .to_string()
                    .as_bytes()
            ),
            "the refusal left the schema stamp as it was"
        );
    }
}
