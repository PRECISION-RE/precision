use crate::common::native_publication::native_fixture;
use crate::common::status_evidence;
use precision_binary_model::InputIdentity;
use precision_journal::constants::{SCHEMA_KEY, STATE_TABLE};
use precision_journal::{
    DerivedCatalog, Journal, JournalError, StoreSchemaAdmission, StoreSchemaVersion,
};
use precision_project_format::FormatVersion;
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, TableName};
use precision_store_redb::RedbStore;

#[test]
fn the_pinned_native_catalog_is_discarded_before_the_identity_projection_is_decoded() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.redb");
    let store = pinned_store(&path);
    let retained = crate::common::canonical_rows(&store);
    {
        let reader = store.read().unwrap();
        assert_eq!(
            reader.get(STATE_TABLE, SCHEMA_KEY).unwrap().unwrap(),
            b"0.0.2"
        );
        let catalog = reader
            .get(TableName::new("derived-catalog").unwrap(), b"current")
            .unwrap()
            .unwrap();
        let untyped: serde_json::Value = serde_json::from_slice(&catalog).unwrap();
        assert_eq!(untyped["namespaces"].as_object().unwrap().len(), 1);
        assert!(serde_json::from_slice::<DerivedCatalog>(&catalog).is_err());
    }
    let journal = open_projection_store(store, directory.path());
    let StoreSchemaAdmission::Upgraded { from, discarded } = journal.schema_admission() else {
        panic!("the pinned native catalog must be explicitly discarded on upgrade")
    };
    assert_eq!(*from, StoreSchemaVersion::new(0, 0, 2));
    assert_eq!(discarded.catalog, 1);
    assert_eq!(discarded.attestations, 0);
    assert!(discarded.initialized_marker);
    let fresh = status_evidence(&journal);
    assert!(fresh.namespaces.is_empty());
    assert!(fresh.attestations().is_empty());
    drop(journal);
    let store = RedbStore::open(&path).unwrap();
    assert_eq!(crate::common::canonical_rows(&store), retained);
    assert_eq!(
        store
            .read()
            .unwrap()
            .get(STATE_TABLE, SCHEMA_KEY)
            .unwrap()
            .unwrap(),
        b"0.0.4"
    );
    let all_before = precision_fixtures::all_table_rows(&store);
    let older = crate::common::open_journal_for_versions(
        store,
        directory.path(),
        ResourceBounds::default(),
        std::sync::Arc::new(precision_clock::SystemClock),
        &StoreSchemaVersion::new(0, 0, 3),
        FormatVersion::current(),
    )
    .unwrap_err();
    assert!(
        matches!(older, JournalError::SchemaTooNew { found, supported }
        if found == "0.0.4" && supported == "0.0.3")
    );
    let store = RedbStore::open(&path).unwrap();
    assert_eq!(crate::common::canonical_rows(&store), retained);
    assert_eq!(precision_fixtures::all_table_rows(&store), all_before);
}

fn pinned_store(path: &std::path::Path) -> RedbStore {
    let original = super::PREVIOUS_REPRESENTATION_STORE;
    assert_eq!(
        InputIdentity::of_content(original).to_string(),
        "ce954b3cc2abcffade759748d5d8e1aff7da65acd405a62af69bd157dee4bea7"
    );
    std::fs::write(path, original).unwrap();
    RedbStore::open(path).unwrap()
}

fn open_projection_store(store: RedbStore, root: &std::path::Path) -> Journal<RedbStore> {
    crate::common::open_journal_for_versions(
        store,
        root,
        ResourceBounds::default(),
        std::sync::Arc::new(precision_clock::SystemClock),
        &StoreSchemaVersion::new(0, 0, 4),
        FormatVersion::current(),
    )
    .unwrap()
    .continue_value()
    .expect("open completed")
}

#[test]
fn the_saved_native_input_recomputes_after_upgrade_without_canonical_history_changes() {
    let directory = tempfile::tempdir().unwrap();
    assert_original_input_recomputation(directory.path());
}

fn assert_original_input_recomputation(root: &std::path::Path) {
    let path = root.join("state.redb");
    let store = pinned_store(&path);
    let retained = crate::common::canonical_rows(&store);
    let (old_namespace, original_request) = {
        let reader = store.read().unwrap();
        let bytes = reader
            .get(TableName::new("derived-catalog").unwrap(), b"current")
            .unwrap()
            .unwrap();
        let catalog: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let namespaces = catalog["namespaces"].as_object().unwrap();
        assert_eq!(namespaces.len(), 1);
        let (namespace, held) = namespaces.iter().next().unwrap();
        assert_eq!(held["claims"].as_array().unwrap().len(), 1);
        let namespace: precision_claims::NamespaceId =
            serde_json::from_value(serde_json::Value::String(namespace.clone())).unwrap();
        let request: precision_claims::AnalysisRequest =
            serde_json::from_value(held["recipe"]["request"].clone()).unwrap();
        (namespace, request)
    };
    let journal = open_projection_store(store, root);
    let fresh = status_evidence(&journal);
    assert!(fresh.namespaces.is_empty());
    assert!(fresh.attestations().is_empty());
    let fixture = native_fixture(&[0xa1, 0x20, 0x10, 0x40, 0, 0xc3]);
    assert_eq!(
        InputIdentity::of_content(&fixture.bytes),
        original_request.input
    );
    assert_eq!(fixture.recipe.request, original_request);
    assert_eq!(fixture.claims.len(), 1);
    let namespace = fixture.recipe.namespace().unwrap();
    assert_ne!(namespace, old_namespace);
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let selectors: Vec<_> = fixture
        .qualification
        .return_queries()
        .iter()
        .map(|query| query.selector().clone())
        .collect();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let reads = fixture.certificate(&snapshot, &selectors).unwrap();
    assert!(matches!(
        journal
            .publish_namespace_fixture(
                &capability,
                fresh.analysis.revision,
                fixture.claims.clone(),
                reads,
                fixture.qualification.clone(),
                &precision_journal::PublicationResources::builder()
                    .producer(&fixture.run)
                    .build(),
            )
            .unwrap(),
        std::ops::ControlFlow::Continue(precision_journal::PublicationOutcome::Stored { .. })
    ));
    drop(journal);
    let store = RedbStore::open(&path).unwrap();
    assert_eq!(crate::common::canonical_rows(&store), retained);
    let journal = open_projection_store(store, root);
    let reopened = status_evidence(&journal);
    assert_eq!(reopened.namespaces.len(), 1);
    assert!(!reopened.namespaces.contains_key(&old_namespace));
    let held = &reopened.namespaces[&namespace];
    assert_eq!(held.state, precision_journal::NamespaceState::Current);
    assert_eq!(held.recipe, fixture.recipe);
    assert_eq!(
        held.claim_rows,
        u64::try_from(fixture.claims.len()).unwrap()
    );
    assert_eq!(
        held.reference_rows,
        u64::try_from(fixture.qualification.references().len()).unwrap()
    );
    assert_eq!(
        reopened.attestations()[&namespace],
        fixture.run.attestation().unwrap()
    );
}

#[test]
#[ignore = "retains a migrated store for the external older-binary compatibility check"]
fn retain_recomputed_catalog_for_older_binary_compatibility_probe() {
    let evidence = compatibility_evidence_root().join("c8-forward-projects");
    std::fs::create_dir_all(&evidence).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("migrated-")
        .tempdir_in(&evidence)
        .unwrap();
    assert_original_input_recomputation(directory.path());
    eprintln!("Retained migrated project: {}", directory.keep().display());
}

fn compatibility_evidence_root() -> std::path::PathBuf {
    const WORKSPACE_ROOT_DEPTH: usize = 3;
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(WORKSPACE_ROOT_DEPTH)
        .unwrap()
        .join(".artifacts/verification/d13-records")
}

#[test]
#[ignore = "requires the completed external older-binary forward probe"]
fn historical_binary_refusal_preserves_all_logical_rows() {
    let evidence = compatibility_evidence_root();
    let descriptor: serde_json::Value =
        serde_json::from_slice(&std::fs::read(evidence.join("c8-forward-precheck.json")).unwrap())
            .unwrap();
    let copies = tempfile::Builder::new()
        .prefix("c8-logical-read-")
        .tempdir_in(&evidence)
        .unwrap();
    let source_path = copies.path().join("before.redb");
    let target_path = copies.path().join("after.redb");
    std::fs::copy(descriptor["Source"].as_str().unwrap(), &source_path).unwrap();
    std::fs::copy(descriptor["Target"].as_str().unwrap(), &target_path).unwrap();
    let source = RedbStore::open(&source_path).unwrap();
    let target = RedbStore::open(&target_path).unwrap();
    let before = precision_fixtures::all_table_rows(&source);
    let abandoned = source.write().unwrap();
    assert_eq!(
        abandoned.get(STATE_TABLE, SCHEMA_KEY).unwrap().unwrap(),
        b"0.0.4"
    );
    drop(abandoned);
    // Include empty tables and every physical catalogue generation in the original snapshot.
    let after = precision_fixtures::all_table_rows(&target);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    for (name, expected) in &before {
        assert_eq!(&after[name], expected, "{name}");
    }
    assert_eq!(
        target
            .read()
            .unwrap()
            .get(STATE_TABLE, SCHEMA_KEY)
            .unwrap()
            .unwrap(),
        b"0.0.4"
    );
    drop(source);
    drop(target);
    let control = std::fs::read(source_path).unwrap();
    let original = std::fs::read(descriptor["Source"].as_str().unwrap()).unwrap();
    let refused = std::fs::read(descriptor["Target"].as_str().unwrap()).unwrap();
    eprintln!(
        "Backend-only abandoned schema read: input={}, output={}, equals-refused-image={}",
        InputIdentity::of_content(&original),
        InputIdentity::of_content(&control),
        control == refused
    );
    eprintln!(
        "All {} logical tables remain identical after the historical refusal",
        before.len()
    );
}
