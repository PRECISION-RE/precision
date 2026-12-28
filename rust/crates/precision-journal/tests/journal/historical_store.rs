use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{ClaimStatus, Element};
#[cfg(feature = "fault-injection")]
use precision_journal::Journal;
use precision_journal::constants::{JOURNAL_TABLE, SCHEMA_KEY, STATE_TABLE};
use precision_journal::{Sequence, StoreSchemaVersion};
use precision_project_format::{
    EntityFile, ProjectFile, ProjectManifest, encode_record, replace_file,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead};
use precision_store_redb::RedbStore;

use crate::common::person;

const STORE: &[u8] = include_bytes!("../fixtures/store-schema-0.0.3/state.redb");
const MANIFEST: &[u8] = include_bytes!("../fixtures/store-schema-0.0.3/manifest.json");
const ENTITY: &[u8] = include_bytes!("../fixtures/store-schema-0.0.3/entity.jsonl");
const PROVENANCE: &[u8] = include_bytes!("../fixtures/store-schema-0.0.3/provenance.json");

fn saved_store() -> (tempfile::TempDir, std::path::PathBuf, RedbStore) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.redb");
    std::fs::write(&path, STORE).unwrap();
    let store = RedbStore::open(&path).unwrap();
    (directory, path, store)
}

#[cfg(feature = "fault-injection")]
fn open_for_schema(
    store: RedbStore,
    root: &std::path::Path,
    schema: &StoreSchemaVersion,
) -> Journal<RedbStore> {
    let bounds = ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    Journal::open_for_versions()
        .store(store)
        .root(root)
        .bounds(bounds)
        .clock(std::sync::Arc::new(precision_clock::SystemClock))
        .schema_version(schema)
        .format_version(precision_project_format::FormatVersion::current())
        .memory(&memory)
        .checkpoint(&|| Ok(()))
        .call()
        .unwrap()
        .continue_value()
        .expect("journal open completed")
}

#[test]
fn the_saved_store_matches_its_original_binary_capture() {
    let provenance: serde_json::Value = serde_json::from_slice(PROVENANCE).unwrap();
    assert_eq!(provenance["formatVersion"], "0.0.3");
    assert_eq!(provenance["schemaVersion"], "0.0.3");
    assert_eq!(
        provenance["generationSourceManifestSha256"],
        "f44892029982da66bc223f4452ee7e0b2cd138c9bd841094240ba42768f27a18"
    );
    for (name, bytes) in [
        ("state.redb", STORE),
        ("manifest.json", MANIFEST),
        ("entity.jsonl", ENTITY),
    ] {
        let expected = provenance["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|file| file["name"] == name)
            .unwrap();
        assert_eq!(
            InputIdentity::of_content(bytes).to_string(),
            expected["sha256"]
        );
        assert_eq!(bytes.len() as u64, expected["bytes"].as_u64().unwrap());
    }
}

#[test]
fn a_saved_schema_three_journal_retains_exact_history_and_reversible_images() {
    let (directory, store_path, store) = saved_store();
    let bounds = ResourceBounds::default();
    let provenance: serde_json::Value = serde_json::from_slice(PROVENANCE).unwrap();
    let input = provenance["inputSha256"].as_str().unwrap().parse().unwrap();
    let element = Element::new(
        input,
        StageAddress::RuntimeImage(VirtualAddress::new(0x0040_18a0)),
    );
    let expected = EntityFile::parse(element, ENTITY, &bounds).unwrap();
    assert_eq!(expected.claims().len(), 2);
    assert_eq!(expected.claims()[0].status(), ClaimStatus::Retracted);
    assert_eq!(expected.claims()[1].status(), ClaimStatus::Active);
    replace_file(
        &directory.path().join(ProjectFile::manifest_path()),
        MANIFEST,
    )
    .unwrap();
    replace_file(
        &directory.path().join(expected.path().relative_path()),
        ENTITY,
    )
    .unwrap();
    let original_entries = {
        let reader = store.read().unwrap();
        assert_eq!(
            reader.get(STATE_TABLE, SCHEMA_KEY).unwrap().unwrap(),
            b"0.0.3"
        );
        (1..=3)
            .map(|number| {
                let sequence = Sequence::new(number);
                let bytes = reader.get(JOURNAL_TABLE, &sequence.key()).unwrap().unwrap();
                (sequence, bytes)
            })
            .collect::<Vec<_>>()
    };
    let journal = crate::common::open_journal(store, directory.path(), bounds)
        .unwrap()
        .continue_value()
        .expect("journal open completed");
    assert_eq!(journal.last_sequence().unwrap(), Sequence::new(3));
    assert_eq!(journal.checkpointed_through().unwrap(), Sequence::new(3));
    assert_eq!(journal.entity(element).unwrap(), expected);
    assert_eq!(journal.manifest().unwrap().to_bytes().unwrap(), MANIFEST);
    assert_eq!(
        ProjectManifest::parse(MANIFEST, &bounds)
            .unwrap()
            .to_bytes()
            .unwrap(),
        MANIFEST
    );
    for (sequence, bytes) in original_entries {
        let entry = journal.entry(sequence).unwrap().unwrap();
        assert_eq!(encode_record(&entry).unwrap(), bytes);
    }
    let last = journal.entry(Sequence::new(3)).unwrap().unwrap();
    let before = last.changes().first().unwrap().before_file().unwrap();
    let undo = journal
        .revert(Sequence::new(3), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed")
        .sequence()
        .unwrap();
    assert_eq!(journal.entity(element).unwrap(), before);
    journal
        .revert(undo, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(journal.entity(element).unwrap(), expected);
    drop(journal);
    let store = RedbStore::open(&store_path).unwrap();
    assert_eq!(
        store
            .read()
            .unwrap()
            .get(STATE_TABLE, SCHEMA_KEY)
            .unwrap()
            .unwrap(),
        StoreSchemaVersion::current().to_string().as_bytes()
    );
    let journal = crate::common::open_journal(store, directory.path(), bounds)
        .unwrap()
        .continue_value()
        .expect("journal open completed");
    assert_eq!(journal.last_sequence().unwrap(), Sequence::new(5));
    assert_eq!(journal.entity(element).unwrap(), expected);
}

#[cfg(feature = "fault-injection")]
#[test]
fn the_saved_schema_three_store_upgrades_without_changing_retained_history() {
    use precision_journal::StoreSchemaAdmission;
    use precision_journal::constants::{
        CACHE_RESULTS_TABLE, CACHE_STAMPS_TABLE, CHECKPOINTED_KEY, MATERIALIZED_KEY,
    };
    use precision_store::StoreWriter;

    let (directory, path, store) = saved_store();
    let original = crate::common::canonical_rows(&store);
    let watermarks = {
        let reader = store.read().unwrap();
        [MATERIALIZED_KEY, CHECKPOINTED_KEY].map(|key| reader.get(STATE_TABLE, key).unwrap())
    };
    let derived_tables = [
        CACHE_RESULTS_TABLE,
        CACHE_STAMPS_TABLE,
        crate::common::LEGACY_CACHE_GENERATIONS_TABLE,
        crate::common::LEGACY_CACHE_REVISIONS_TABLE,
        precision_store::TableName::new("derived-attestations").unwrap(),
    ];
    let mut writer = store.write().unwrap();
    for table in derived_tables {
        writer
            .put(table, b"migration-probe", b"obsolete derived bytes")
            .unwrap();
    }
    writer.commit().unwrap();
    let held = {
        let reader = store.read().unwrap();
        derived_tables.map(|table| reader.scan_from(table, &[], usize::MAX).unwrap().len())
    };
    let next = StoreSchemaVersion::new(0, 0, 4);
    let journal = open_for_schema(store, directory.path(), &next);
    let StoreSchemaAdmission::Upgraded { from, discarded } = journal.schema_admission() else {
        panic!("the authentic schema3 store must be forward admitted")
    };
    assert_eq!(*from, StoreSchemaVersion::new(0, 0, 3));
    assert_eq!(
        [
            discarded.cache_results,
            discarded.cache_stamps,
            discarded.legacy_cache_stamps,
            discarded.attestations,
        ],
        [held[0], held[1], held[2] + held[3], held[4]]
    );
    drop(journal);
    let store = RedbStore::open(&path).unwrap();
    assert_eq!(crate::common::canonical_rows(&store), original);
    {
        let reader = store.read().unwrap();
        assert_eq!(
            [MATERIALIZED_KEY, CHECKPOINTED_KEY].map(|key| reader.get(STATE_TABLE, key).unwrap()),
            watermarks
        );
        for table in derived_tables {
            assert_eq!(reader.scan_from(table, &[], usize::MAX).unwrap().len(), 0);
        }
        assert_eq!(
            reader.get(STATE_TABLE, SCHEMA_KEY).unwrap().unwrap(),
            next.to_string().as_bytes()
        );
    }
    let journal = open_for_schema(store, directory.path(), &next);
    assert_eq!(journal.schema_admission(), &StoreSchemaAdmission::Current);
    for number in 1..=3 {
        let entry = journal.entry(Sequence::new(number)).unwrap().unwrap();
        assert_eq!(
            encode_record(&entry).unwrap().as_slice(),
            original[0][usize::try_from(number - 1).unwrap()].value()
        );
    }
}
