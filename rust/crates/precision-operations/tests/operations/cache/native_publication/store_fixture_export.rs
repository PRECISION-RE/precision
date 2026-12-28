//! Exports the retained store-schema-0.0.4 fixture of precision-journal.
//!
//! The export is ignored: it runs once, by its name, and refuses to overwrite the fixture.

use super::review_provenance::{acknowledged_examined_evidence, seeded_qualified_conflict};
use crate::conflict_support::seeded;
use crate::support::{Workspace, human};
use precision_attribution::TrackingLevel;
use precision_journal::constants::{
    CACHE_RESULTS_TABLE, CACHE_STAMPS_TABLE, CHECKPOINTS_TABLE, CONFLICTS_TABLE,
    DERIVED_ATTESTATIONS_TABLE, DERIVED_CATALOG_TABLE, ENTITIES_TABLE, JOURNAL_TABLE,
    MANIFEST_TABLE, MERGE_REVIEWS_TABLE, STATE_TABLE,
};
use precision_journal::{ContentDigest, StoreSchemaVersion};
use precision_operations::ConflictResolutionChoice;
use precision_project::constants::STORE_FILE_NAME;
use precision_project_format::FormatVersion;
use precision_project_format::constants::{
    ENTITIES_DIRECTORY, JSON_LINES_FILE_EXTENSION, LOCAL_STATE_DIRECTORY, MANIFEST_FILE_NAME,
    PROJECT_DIRECTORY,
};
use precision_store::{Store, StoreRead, TableName};
use precision_store_redb::RedbStore;
use std::path::{Path, PathBuf};

/// Directory of the fixture, beside the other retained stores of precision-journal.
const FIXTURE_DIRECTORY: &str = "../precision-journal/tests/fixtures/store-schema-0.0.4";
/// SHA-256 of `git ls-tree -rz --full-tree` at the source revision of the writer.
const WRITER_SOURCE_MANIFEST_SHA256: &str =
    "88cbcf7b9161fe83f45d627d578b336506f0d411a98c8c086642c986517582e0";
/// Product release the writer belongs to.
const PRODUCT_VERSION: &str = "0.0.23";
/// Minimum characters of a string the native analysis keeps, as the native tests use.
const MINIMUM_STRING_CHARACTERS: u32 = 4;
/// Tables the export holds at least one row in.
const POPULATED_TABLES: [TableName<'static>; 10] = [
    JOURNAL_TABLE,
    ENTITIES_TABLE,
    CONFLICTS_TABLE,
    CACHE_RESULTS_TABLE,
    CACHE_STAMPS_TABLE,
    MANIFEST_TABLE,
    CHECKPOINTS_TABLE,
    STATE_TABLE,
    DERIVED_CATALOG_TABLE,
    DERIVED_ATTESTATIONS_TABLE,
];
/// Tables the export leaves empty: no operations-level producer writes a merge review.
///
/// The only producer is the journal's external import (`precision-journal` test
/// `externally_imported_merge_reviews_remain_in_the_canonical_journal_tree`).
const EMPTY_TABLES: [TableName<'static>; 1] = [MERGE_REVIEWS_TABLE];

#[test]
#[ignore = "writes the retained fixture once; run by its name"]
fn exports_the_store_schema_0_0_4_fixture() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE_DIRECTORY);
    assert!(
        !fixture.join(STORE_FILE_NAME).exists(),
        "the retained fixture already exists"
    );
    assert_eq!(
        env!("CARGO_PKG_VERSION"),
        PRODUCT_VERSION,
        "use the historical writer to export the fixture"
    );
    assert_eq!(StoreSchemaVersion::current().to_string(), "0.0.4");
    assert_eq!(FormatVersion::current().to_string(), "0.0.4");
    let workspace = Workspace::new();
    seed_store(&workspace);
    let store_path = workspace
        .root()
        .join(LOCAL_STATE_DIRECTORY)
        .join(STORE_FILE_NAME);
    assert_populated(&store_path);
    write_fixture(&fixture, &workspace, &store_path);
}

/// Writes the populated history: an analysis-free acknowledgement, then a qualified native
/// conflict acknowledged with inline evidence and resolved by a pick, then a static analysis.
fn seed_store(workspace: &Workspace) {
    let reviewer = human("fixture-export", "alice");
    let plain = seeded(workspace, TrackingLevel::Complete);
    let plain_conflict = plain
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    plain
        .acknowledge_conflict(
            plain_conflict.id(),
            plain_conflict.current().unwrap().revision(),
            &reviewer,
        )
        .unwrap()
        .continue_value()
        .expect("conflict acknowledgement completed");
    let plain_review = plain
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .into_iter()
        .find(|item| item.id() == plain_conflict.id())
        .unwrap();
    assert_eq!(plain_review.reviews().len(), 1);
    assert!(
        plain_review.reviews()[0]
            .acknowledgement()
            .analysis()
            .is_none()
    );
    plain.end_session().unwrap();
    drop(plain);
    let (operations, namespace, original, details) = seeded_qualified_conflict(workspace);
    let evidence_reviewer = human("fixture-export", "bob");
    let _examined =
        acknowledged_examined_evidence(&operations, namespace, &details, &evidence_reviewer);
    let current = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .into_iter()
        .find(|item| item.id() == details.id())
        .unwrap();
    operations
        .resolve_conflict(
            details.id(),
            current.current().unwrap().revision(),
            ConflictResolutionChoice::PickClaim {
                claim: original.id(),
            },
            &evidence_reviewer,
        )
        .unwrap()
        .continue_value()
        .expect("conflict resolution completed");
    let input = original.content().element().input().unwrap();
    operations
        .analyze_static_cached(input, &[], MINIMUM_STRING_CHARACTERS)
        .unwrap()
        .continue_value()
        .expect("static analysis completed");
    operations.end_session().unwrap();
}

/// Reads every table of the closed store: populated tables hold a row, the others are empty.
fn assert_populated(store_path: &Path) {
    let store = RedbStore::open(store_path).unwrap();
    {
        let reader = store.read().unwrap();
        for table in POPULATED_TABLES {
            assert_ne!(
                reader.scan_from(table, &[], 1).unwrap(),
                [],
                "the fixture table {} must hold a row",
                table.as_str()
            );
        }
        for table in EMPTY_TABLES {
            assert_eq!(reader.scan_from(table, &[], 1).unwrap(), []);
        }
    }
}

/// Copies the closed store and its canonical files, then records their digests in the provenance.
fn write_fixture(fixture: &Path, workspace: &Workspace, store_path: &Path) {
    let project = workspace.root().join(PROJECT_DIRECTORY);
    let state = std::fs::read(store_path).unwrap();
    let manifest = std::fs::read(project.join(MANIFEST_FILE_NAME)).unwrap();
    let entity = std::fs::read(first_entity_file(&project.join(ENTITIES_DIRECTORY))).unwrap();
    let files = [
        ("state.redb", state.as_slice()),
        ("manifest.json", manifest.as_slice()),
        ("entity.jsonl", entity.as_slice()),
    ];
    std::fs::create_dir_all(fixture).unwrap();
    for (name, bytes) in files {
        std::fs::write(fixture.join(name), bytes).unwrap();
    }
    let provenance = serde_json::json!({
        "productVersion": PRODUCT_VERSION,
        "formatVersion": FormatVersion::current().to_string(),
        "schemaVersion": StoreSchemaVersion::current().to_string(),
        "writerSourceManifestSha256": WRITER_SOURCE_MANIFEST_SHA256,
        "populatedTables": POPULATED_TABLES.iter().map(TableName::as_str).collect::<Vec<_>>(),
        "emptyTables": EMPTY_TABLES.iter().map(TableName::as_str).collect::<Vec<_>>(),
        "files": files
            .iter()
            .map(|(name, bytes)| serde_json::json!({
                "name": name,
                "sha256": ContentDigest::of(bytes).to_string(),
                "bytes": bytes.len(),
            }))
            .collect::<Vec<_>>(),
    });
    std::fs::write(
        fixture.join("provenance.json"),
        serde_json::to_vec_pretty(&provenance).unwrap(),
    )
    .unwrap();
}

/// The first entity file under `directory`, depth first in name order.
fn first_entity_file(directory: &Path) -> PathBuf {
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&current)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                pending.push(path);
            } else if path
                .extension()
                .is_some_and(|extension| extension == JSON_LINES_FILE_EXTENSION)
            {
                return path;
            }
        }
    }
    panic!(
        "the project holds no entity file under {}",
        directory.display()
    )
}
