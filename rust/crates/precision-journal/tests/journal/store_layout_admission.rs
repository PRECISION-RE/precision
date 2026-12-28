//! Store layout admission: a store opens only when its layout control and its derived tables agree, and every refusal
//! leaves the stored bytes unchanged.

use std::path::Path;

use precision_journal::{FamilyGeneration, Journal, JournalError, StoreLayoutRefusal};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

use crate::common::Project;

/// Key of the layout control in the journal state table.
const LAYOUT_CONTROL: &[u8] = b"layout-control";

/// Closes the project's journal, runs `write` on the store it left, and returns the directory without the journal.
fn write_closed(project: Project, write: impl FnOnce(&RedbStore)) -> tempfile::TempDir {
    let Project { directory, journal } = project;
    drop(journal);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    write(&store);
    drop(store);
    directory
}

/// Opens the journal again on `directory`, as after a restart.
fn reopen(directory: impl AsRef<Path>) -> Result<Journal<RedbStore>, JournalError> {
    let directory = directory.as_ref();
    let store = RedbStore::open(&directory.join("state.redb")).unwrap();
    let bounds = ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    Ok(
        Journal::open(store, directory, bounds, &memory, &|| Ok(()))?
            .continue_value()
            .expect("open completed"),
    )
}

/// The stored value of `key` in `table`, read on the closed store.
fn stored(directory: impl AsRef<Path>, table: &str, key: &[u8]) -> Option<Vec<u8>> {
    let directory = directory.as_ref();
    let store = RedbStore::open(&directory.join("state.redb")).unwrap();
    let reader = store.read().unwrap();
    reader.get(TableName::new(table).unwrap(), key).unwrap()
}

fn put(store: &RedbStore, table: &str, key: &[u8], value: &[u8]) {
    let mut writer = store.write().unwrap();
    writer
        .put(TableName::new(table).unwrap(), key, value)
        .unwrap();
    writer.commit().unwrap();
}

fn delete(store: &RedbStore, table: &str, key: &[u8]) {
    let mut writer = store.write().unwrap();
    writer.delete(TableName::new(table).unwrap(), key).unwrap();
    writer.commit().unwrap();
}

#[test]
fn a_genuinely_new_store_is_initialized_with_an_initialized_control() {
    let project = Project::new();
    let directory = project.root();
    drop(project.journal);
    assert_eq!(
        stored(&directory, "state", LAYOUT_CONTROL),
        Some(vec![3, 1]),
        "the family layout control is initialized beside the schema"
    );
}

#[test]
fn an_unknown_control_tag_is_refused_with_its_bytes_unchanged() {
    let directory = write_closed(Project::new(), |store| {
        put(store, "state", LAYOUT_CONTROL, &[9, 1]);
    });
    assert!(matches!(
        reopen(&directory),
        Err(JournalError::LayoutControlRefused { .. })
    ));
    assert_eq!(
        stored(&directory, "state", LAYOUT_CONTROL),
        Some(vec![9, 1])
    );
}

#[test]
fn a_control_failing_its_integrity_check_is_refused_with_its_bytes_unchanged() {
    let directory = write_closed(Project::new(), |store| {
        put(store, "state", LAYOUT_CONTROL, &[3, 9]);
    });
    assert!(matches!(
        reopen(&directory),
        Err(JournalError::LayoutControlRefused {
            source: precision_journal::LayoutControlError::Integrity { tag: 3 }
        })
    ));
    assert_eq!(
        stored(&directory, "state", LAYOUT_CONTROL),
        Some(vec![3, 9])
    );
}

#[test]
fn family_tables_without_their_control_are_refused_with_the_store_unchanged() {
    let directory = write_closed(Project::new(), |store| {
        delete(store, "state", LAYOUT_CONTROL);
    });
    assert!(matches!(
        reopen(&directory),
        Err(JournalError::StoreLayoutRefused {
            refusal: StoreLayoutRefusal::FamilyWithoutControl { .. },
            ..
        })
    ));
    assert_eq!(stored(&directory, "state", LAYOUT_CONTROL), None);
}

#[test]
fn a_populated_row_payload_table_beside_a_valid_control_is_refused() {
    let directory = write_closed(Project::new(), |store| {
        put(store, "derived-namespaces", b"row", b"value");
    });
    let refused = reopen(&directory);
    assert!(
        matches!(
            &refused,
            Err(JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::RowPayload { roles },
                ..
            }) if roles.contains(&"derived-namespaces")
        ),
        "a populated row payload table is refused"
    );
    assert_eq!(
        stored(&directory, "derived-namespaces", b"row"),
        Some(b"value".to_vec()),
        "the refused row is left in place"
    );
}

#[test]
fn a_legacy_catalog_beside_a_valid_control_is_a_mixed_store_refused() {
    let directory = write_closed(Project::new(), |store| {
        put(store, "derived-catalog", b"current", b"root");
    });
    assert_eq!(
        stored(&directory, "derived-catalog", b"current"),
        Some(b"root".to_vec()),
        "the legacy row is stored"
    );
    assert_eq!(
        stored(&directory, "state", b"layout-control"),
        Some(vec![3, 1]),
        "the control is stored"
    );
    let result = reopen(&directory).err();
    assert!(
        matches!(
            result,
            Some(JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::LegacyBesideControl,
                ..
            })
        ),
        "a legacy catalog beside a valid control is a mixed store, got {result:?}"
    );
}

#[test]
fn a_reserved_derived_name_beside_a_valid_control_is_refused_with_the_bytes_unchanged() {
    let directory = write_closed(Project::new(), |store| {
        put(store, "derived-items-foo", b"row", b"value");
    });
    let refused = reopen(&directory).err();
    assert!(
        matches!(
            &refused,
            Some(JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::ReservedTableName { names },
                ..
            }) if names == &["derived-items-foo".to_owned()]
        ),
        "a generation no build writes is reserved, got {refused:?}"
    );
    assert_eq!(
        stored(&directory, "derived-items-foo", b"row"),
        Some(b"value".to_vec()),
        "the reserved table is left in place"
    );
}

#[test]
fn every_non_canonical_spelling_of_a_derived_name_is_reserved() {
    for name in [
        "derived-catalog-g01",
        "derived-owners-g",
        "derived-elements-g+1",
    ] {
        let directory = write_closed(Project::new(), |store| {
            put(store, name, b"row", b"value");
        });
        let refused = reopen(&directory).err();
        assert!(
            matches!(
                &refused,
                Some(JournalError::StoreLayoutRefused {
                    refusal: StoreLayoutRefusal::ReservedTableName { .. },
                    ..
                })
            ),
            "{name} is reserved, got {refused:?}"
        );
        assert_eq!(stored(&directory, name, b"row"), Some(b"value".to_vec()));
    }
}

#[test]
fn a_foreign_table_beside_the_family_tables_is_not_a_derived_name() {
    let directory = write_closed(Project::new(), |store| {
        put(store, "journal-notes", b"row", b"value");
    });
    assert!(
        reopen(&directory).is_ok(),
        "a table outside the derived grammar does not refuse the store"
    );
}

/// The layout selector key in the journal state table.
const SELECTOR: &[u8] = b"layout-selector";

/// The family descriptor key of a generation: its prefix, then the generation as eight big-endian bytes.
fn descriptor_key(generation: u64) -> Vec<u8> {
    let mut key = b"family-descriptor/".to_vec();
    key.extend_from_slice(&generation.to_be_bytes());
    key
}

/// The bytes of the active descriptor of a generation: version one, the active state, then the generation.
fn active_descriptor(generation: u64) -> Vec<u8> {
    let mut bytes = vec![1, 1];
    bytes.extend_from_slice(&generation.to_be_bytes());
    bytes
}

/// The bytes of the layout selector naming a generation: version one, then the generation.
fn selector_of(generation: u64) -> Vec<u8> {
    let mut bytes = vec![1];
    bytes.extend_from_slice(&generation.to_be_bytes());
    bytes
}

#[test]
fn a_genuinely_new_store_selects_the_first_generation_and_describes_it() {
    let project = Project::new();
    let directory = project.root();
    drop(project.journal);
    assert_eq!(
        stored(&directory, "state", SELECTOR),
        Some(selector_of(1)),
        "the layout selector names generation one"
    );
    assert_eq!(
        stored(&directory, "state", &descriptor_key(1)),
        Some(active_descriptor(1)),
        "generation one has an active descriptor"
    );
}

#[test]
fn a_control_without_its_layout_selector_is_refused_with_the_store_unchanged() {
    let directory = write_closed(Project::new(), |store| {
        delete(store, "state", SELECTOR);
    });
    assert!(matches!(
        reopen(&directory),
        Err(JournalError::StoreLayoutRefused {
            refusal: StoreLayoutRefusal::LayoutSelectorMissing,
            ..
        })
    ));
    assert_eq!(stored(&directory, "state", SELECTOR), None);
}

#[test]
fn a_selector_failing_its_integrity_check_is_refused_with_its_bytes_unchanged() {
    let mut corrupt = selector_of(1);
    corrupt[1..9].copy_from_slice(&0u64.to_be_bytes());
    let directory = write_closed(Project::new(), |store| {
        put(store, "state", SELECTOR, &corrupt);
    });
    assert!(matches!(
        reopen(&directory),
        Err(JournalError::LayoutSelectorRefused { .. })
    ));
    assert_eq!(stored(&directory, "state", SELECTOR), Some(corrupt));
}

#[test]
fn a_selected_generation_without_its_descriptor_is_refused_with_the_store_unchanged() {
    let directory = write_closed(Project::new(), |store| {
        delete(store, "state", &descriptor_key(1));
    });
    assert!(matches!(
        reopen(&directory),
        Err(JournalError::StoreLayoutRefused {
            refusal: StoreLayoutRefusal::FamilyDescriptorMissing,
            ..
        })
    ));
    assert_eq!(stored(&directory, "state", &descriptor_key(1)), None);
}

#[test]
fn a_descriptor_failing_its_integrity_check_is_refused_with_its_bytes_unchanged() {
    let mut corrupt = active_descriptor(1);
    corrupt[1] = 3;
    let directory = write_closed(Project::new(), |store| {
        put(store, "state", &descriptor_key(1), &corrupt);
    });
    assert!(matches!(
        reopen(&directory),
        Err(JournalError::FamilyDescriptorRefused { .. })
    ));
    assert_eq!(
        stored(&directory, "state", &descriptor_key(1)),
        Some(corrupt)
    );
}

#[test]
fn a_family_generation_the_selector_does_not_name_is_reserved() {
    let directory = write_closed(Project::new(), |store| {
        put(store, "derived-items-g2", b"row", b"value");
    });
    let refused = reopen(&directory).err();
    assert!(
        matches!(
            &refused,
            Some(JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::ReservedTableName { names },
                ..
            }) if names == &["derived-items-g2".to_owned()]
        ),
        "generation two is not named by a first-generation selector, got {refused:?}"
    );
    assert_eq!(
        stored(&directory, "derived-items-g2", b"row"),
        Some(b"value".to_vec())
    );
}

#[test]
fn a_family_generation_the_selector_names_with_its_descriptor_is_admitted() {
    let directory = write_closed(Project::new(), |store| {
        let root = store
            .read()
            .unwrap()
            .get(TableName::new("derived-catalog-g1").unwrap(), b"current")
            .unwrap()
            .unwrap();
        put(store, "derived-catalog-g2", b"current", &root);
        put(store, "state", SELECTOR, &selector_of(2));
        put(store, "state", &descriptor_key(2), &active_descriptor(2));
    });
    assert!(
        reopen(&directory).is_ok(),
        "the selector names generation two and its descriptor is active, so the store is admitted"
    );
}

// Boundary decision (classified N/G/F): the root is read from the selected generation, so a generation without one
// holds a root fault. The outer records are valid, so that family is sealed, the next generation is opened, and the
// families that stay active keep their namespaces.
#[test]
fn a_selected_generation_without_its_catalogue_root_is_sealed_and_the_store_opens() {
    let directory = write_closed(Project::new(), |store| {
        put(store, "state", SELECTOR, &selector_of(2));
        put(store, "state", &descriptor_key(2), &active_descriptor(2));
    });

    let journal = reopen(&directory).unwrap();

    let isolations = journal.family_isolations();
    assert_eq!(isolations.len(), 1);
    assert_eq!(
        isolations[0].faults,
        vec![precision_journal::FamilyFault {
            generation: FamilyGeneration::new(std::num::NonZeroU64::new(2).unwrap()),
            site: precision_journal::FamilyFaultSite::Root,
            rows: 1,
        }]
    );
    assert!(matches!(
        &*isolations[0].cause,
        JournalError::Derived(precision_journal::DerivedError::MissingCatalog)
    ));
    assert_eq!(isolations[0].advance.opened.get(), 3);
}
