//! Upgrade a copy of the last single-value catalogue, including the original inline review history.

use std::path::Path;

use precision_fixtures::all_table_rows;
use precision_journal::constants::{
    CONFLICTS_TABLE, EVIDENCE_TABLE, MERGE_REVIEWS_TABLE, SCHEMA_KEY, STATE_TABLE,
};
use precision_journal::{DerivedDiscard, Journal, StoreSchemaAdmission, StoreSchemaVersion};
use precision_project_format::ConflictFile;
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead};
use precision_store_redb::RedbStore;
use sha2::{Digest, Sha256};

use super::derived_table_rows;
use crate::common::{canonical_rows, open_journal, table_rows};

const STORE: &[u8] = include_bytes!("../../fixtures/store-schema-0.0.4/state.redb");
const MANIFEST: &[u8] = include_bytes!("../../fixtures/store-schema-0.0.4/manifest.json");
const ENTITY: &[u8] = include_bytes!("../../fixtures/store-schema-0.0.4/entity.jsonl");
const PROVENANCE: &[u8] = include_bytes!("../../fixtures/store-schema-0.0.4/provenance.json");

#[test]
fn the_retained_schema_four_store_is_the_exact_capture() {
    let provenance: serde_json::Value = serde_json::from_slice(PROVENANCE).unwrap();
    let files = provenance["files"].as_array().unwrap();
    let contents = [
        ("state.redb", STORE),
        ("manifest.json", MANIFEST),
        ("entity.jsonl", ENTITY),
    ];
    assert_eq!(files.len(), contents.len());
    for (name, bytes) in contents {
        let file = files.iter().find(|file| file["name"] == name).unwrap();
        let digest = base16ct::lower::encode_string(&Sha256::digest(bytes));
        assert_eq!(file["sha256"], digest.as_str(), "{name}");
        assert_eq!(
            file["bytes"].as_u64(),
            u64::try_from(bytes.len()).ok(),
            "{name}"
        );
    }
    assert_eq!(provenance["schemaVersion"], "0.0.4");
    assert_eq!(provenance["formatVersion"], "0.0.4");
    assert_eq!(provenance["productVersion"], "0.0.23");
    assert_eq!(
        provenance["writerSourceManifestSha256"],
        "88cbcf7b9161fe83f45d627d578b336506f0d411a98c8c086642c986517582e0"
    );
}

#[test]
fn the_original_exporter_table_requirements_hold_before_migration() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("retained.redb");
    std::fs::write(&path, STORE).unwrap();
    let store = RedbStore::open(&path).unwrap();
    let tables = all_table_rows(&store);
    let provenance: serde_json::Value = serde_json::from_slice(PROVENANCE).unwrap();
    let populated = provenance["populatedTables"].as_array().unwrap();
    let empty = provenance["emptyTables"].as_array().unwrap();
    // The historical writer used separate generation and revision tables for its cache.
    assert_eq!(populated.len(), 11);
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0], "merge-reviews");
    let declared: std::collections::BTreeSet<_> = populated
        .iter()
        .chain(empty)
        .map(|name| name.as_str().unwrap())
        .collect();
    assert_eq!(declared.len(), populated.len() + empty.len());
    assert!(declared.contains("derived-cache-generations"));
    assert!(declared.contains("derived-cache-revisions"));
    assert_eq!(declared, tables.keys().map(String::as_str).collect());
    for name in populated {
        let table = name.as_str().unwrap();
        assert!(!tables[table].is_empty(), "missing rows in {table}");
    }
    assert_eq!(tables["merge-reviews"], []);
}

fn open_target(store: RedbStore, root: &Path) -> Journal<RedbStore> {
    open_journal(store, root, ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("open completed")
}

#[test]
fn a_schema_four_store_upgrades_to_the_next_schema_and_keeps_its_canonical_rows() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.redb");
    std::fs::write(&path, STORE).unwrap();
    let store = RedbStore::open(&path).unwrap();
    let reviews = [CONFLICTS_TABLE, MERGE_REVIEWS_TABLE];
    let original = (canonical_rows(&store), table_rows(&store, reviews));
    let before = all_table_rows(&store);
    let [results, stamps, old_stamps] = derived_table_rows(&store);
    assert!(results > 0 && old_stamps > 0);
    assert_eq!(before["derived-catalog"].len(), 1);
    assert_ne!(before["derived-attestations"], []);
    let journal = open_target(store, directory.path());
    let StoreSchemaAdmission::Upgraded { from, discarded } = journal.schema_admission().clone()
    else {
        panic!("a schema four store must be upgraded to the next schema");
    };
    assert_eq!(from, StoreSchemaVersion::new(0, 0, 4));
    assert_eq!(
        discarded,
        DerivedDiscard {
            cache_results: results,
            cache_stamps: stamps,
            legacy_cache_stamps: old_stamps,
            catalog: 1,
            attestations: before["derived-attestations"].len(),
            initialized_marker: before["state"]
                .iter()
                .any(|row| row.key() == b"derived-initialized"),
            ..DerivedDiscard::default()
        }
    );
    let evidence = precision_claims::EvidenceAddress::new(
        precision_binary_model::InputIdentity::of_content(b"never-written"),
    );
    assert_eq!(journal.namespace_evidence(evidence).unwrap(), None);
    drop(journal);

    let store = RedbStore::open(&path).unwrap();
    assert_eq!(
        (canonical_rows(&store), table_rows(&store, reviews)),
        original
    );
    assert_eq!(derived_table_rows(&store), [0, 0, 0]);
    assert_eq!(table_rows(&store, [EVIDENCE_TABLE])[0], []);
    let after = all_table_rows(&store);
    assert!(!after.contains_key("derived-catalog"));
    assert!(!after.contains_key("derived-attestations"));
    let reader = store.read().unwrap();
    assert_eq!(
        reader.get(STATE_TABLE, SCHEMA_KEY).unwrap().as_deref(),
        Some(b"0.0.5".as_slice())
    );
    // Opening installs a new empty catalogue after retiring the old one.
    assert_eq!(
        reader
            .get(STATE_TABLE, b"derived-initialized")
            .unwrap()
            .as_deref(),
        Some(b"initialized".as_slice())
    );
    assert_eq!(after["derived-catalog-g1"].len(), 1);
    assert_ne!(before["derived-catalog"], after["derived-catalog-g1"]);
    for row in &before["state"] {
        if row.key() != SCHEMA_KEY && row.key() != b"derived-initialized" {
            assert!(after["state"].contains(row));
        }
    }
    drop(reader);
    let reopened = open_target(store, directory.path());
    assert_eq!(reopened.schema_admission(), &StoreSchemaAdmission::Current);
    let usage = reopened
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("usage completed");
    assert_eq!((usage.namespaces, usage.physical_headers), (0, 0));
    assert_history(&reopened);
}

/// A readable store is insufficient if an unsupported participant silently hides an entire review.
fn assert_history(journal: &Journal<RedbStore>) {
    assert_eq!(journal.manifest().unwrap().to_bytes().unwrap(), MANIFEST);
    let entities = journal.entities().unwrap();
    let entity = entities
        .iter()
        .find(|entity| entity.to_bytes().unwrap() == ENTITY)
        .expect("retained entity bytes");
    let decision = entity
        .claims()
        .iter()
        .find_map(|claim| claim.content().decision())
        .unwrap();
    assert!(decision.analysis().unwrap().inline(0).is_some());
    let history = journal
        .conflict_snapshot()
        .unwrap()
        .continue_value()
        .expect("review listing completed");
    assert!(history.refusals().is_empty(), "{:?}", history.refusals());
    let reviews = history
        .files()
        .iter()
        .flat_map(ConflictFile::acknowledgements)
        .collect::<Vec<_>>();
    assert!(reviews.iter().any(|record| record.analysis().is_none()));
    assert_repeat(journal, &reviews);
    let mut native = false;
    for review in reviews {
        let Some(analysis) = review.analysis() else {
            continue;
        };
        assert!(analysis.inline(0).is_some());
        assert!(
            review
                .claims()
                .iter()
                .map(precision_claims::Claim::id)
                .eq(review.conflict().claims().iter().copied())
        );
        native |= review
            .claims()
            .iter()
            .any(|claim| !claim.content().dependencies().is_empty());
    }
    assert!(
        native,
        "missing the original dependency-bearing participant"
    );
}

/// Replaying the original human pick after its native participant disappears must not append a second decision.
fn assert_repeat(
    journal: &Journal<RedbStore>,
    reviews: &[&precision_claims::ConflictAcknowledgement],
) {
    use precision_journal::{AppendOutcome, ConflictReviewRequest};
    use precision_project_format::ConflictReviewRevision;

    let action = reviews
        .iter()
        .copied()
        .find(|r| r.analysis().is_some() && r.resolution().is_some())
        .expect("resolved native conflict");
    let examined = reviews
        .iter()
        .copied()
        .find(|r| {
            r.conflict().id() == action.conflict().id()
                && r.analysis().is_some()
                && r.resolution().is_none()
        })
        .expect("review before the pick");
    assert_eq!(
        ConflictReviewRevision::of_acknowledgement(action).unwrap(),
        ConflictReviewRevision::of_acknowledgement(examined).unwrap(),
    );
    let request = ConflictReviewRequest::builder()
        .conflict(action.conflict().clone())
        .policy(action.policy().clone())
        .maybe_resolution(action.resolution().cloned())
        .maybe_analysis(action.analysis().cloned())
        .build();
    let append = crate::review_support::review_append(&request, action.reviewed_by().clone());
    let last = journal.last_sequence().unwrap();
    let result = journal
        .append(&append)
        .unwrap()
        .continue_value()
        .expect("repeat completed");
    assert_eq!(result, AppendOutcome::Unchanged);
    assert_eq!(journal.last_sequence().unwrap(), last);
}
