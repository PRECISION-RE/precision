mod pass_context;
mod recording_admission;
mod recording_bounds;
pub(crate) use pass_context::pass_context;
pub(crate) use recording_admission::RecordingAdmission;
pub(crate) use recording_bounds::RecordingBounds;
mod ordinal_rows;
pub(crate) use ordinal_rows::{ordinal_rows, reference_with_bytes};

use crate::constants::{
    CACHE_RESULTS_TABLE, CACHE_STAMPS_TABLE, CHECKPOINTS_TABLE, CONFLICTS_TABLE, ENTITIES_TABLE,
    JOURNAL_TABLE, MANIFEST_TABLE, MERGE_REVIEWS_TABLE, STATE_TABLE,
};
use crate::derived::{DERIVED_ATTESTATIONS_TABLE, DERIVED_CATALOG_TABLE};
use crate::{Journal, JournalError};
use precision_project_format::{ProjectFile, ProjectManifest, replace_file};
use precision_resource_bounds::ResourceBounds;
use precision_store::{KeyValue, Store, StoreRead};
use precision_store_redb::RedbStore;

pub(crate) fn store(directory: &tempfile::TempDir) -> RedbStore {
    RedbStore::open(&directory.path().join("state.redb")).unwrap()
}

pub(super) fn open(directory: &tempfile::TempDir) -> Result<Journal<RedbStore>, JournalError> {
    let bounds = ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    let std::ops::ControlFlow::Continue(journal) =
        Journal::open(store(directory), directory.path(), bounds, &memory, &|| {
            Ok(())
        })?
    else {
        panic!("test journal opening stopped");
    };
    Ok(journal)
}

pub(crate) fn project() -> (tempfile::TempDir, Journal<RedbStore>) {
    let directory = tempfile::tempdir().unwrap();
    replace_file(
        &directory.path().join(ProjectFile::manifest_path()),
        &ProjectManifest::builder().build().to_bytes().unwrap(),
    )
    .unwrap();
    let journal = open(&directory).unwrap();
    (directory, journal)
}

/// Commits a complete catalogue proposal through the actual immutable writer.
pub(super) fn commit_catalogue(
    store: &RedbStore,
    before: &crate::derived::DerivedCatalog,
    after: &crate::derived::DerivedCatalog,
    bounds: &ResourceBounds,
    intent: crate::derived::storage::WriteIntent,
) -> Result<(), JournalError> {
    use crate::derived::storage::{CatalogWrite, with_catalog_changes};
    use precision_store::StoreWriter;
    let std::ops::ControlFlow::Continue(()) = with_catalog_changes(
        store.write()?,
        CatalogWrite::builder()
            .before(before)
            .after(after)
            .bounds(bounds)
            .admission(bounds)
            .intent(intent)
            .build(),
        &mut || Ok(()),
        |writer| {
            writer
                .commit()
                .map_err(|source| JournalError::CommitUncertain {
                    sequence: None,
                    source,
                })
        },
    )?
    else {
        panic!("catalogue fixture stopped");
    };
    Ok(())
}

pub(super) fn retained_rows(store: &RedbStore) -> Vec<Vec<KeyValue>> {
    let reader = store.read().unwrap();
    [
        STATE_TABLE,
        JOURNAL_TABLE,
        MANIFEST_TABLE,
        ENTITIES_TABLE,
        DERIVED_CATALOG_TABLE,
        DERIVED_ATTESTATIONS_TABLE,
        CACHE_RESULTS_TABLE,
        CACHE_STAMPS_TABLE,
        CONFLICTS_TABLE,
        MERGE_REVIEWS_TABLE,
        CHECKPOINTS_TABLE,
    ]
    .into_iter()
    .map(|table| reader.scan_from(table, &[], usize::MAX).unwrap())
    .collect()
}

/// The set that selects the analysis of each of `recipes`, under the client `client`.
pub(crate) fn selection_of<const COUNT: usize>(
    recipes: [&crate::derived::DerivedRecipe; COUNT],
    client: &str,
) -> precision_claims::SelectedAnalysisSet {
    use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};

    let selected_by =
        TrackedAttribution::Minimal(MinimalAttribution::new(ClientName::new(client).unwrap()));
    let selections = recipes.map(|recipe| {
        precision_claims::SelectedAnalysis::builder()
            .namespace(recipe.namespace().unwrap())
            .request(recipe.request.clone())
            .selected_by(selected_by.clone())
            .build()
    });
    precision_claims::SelectedAnalysisSet::new(selections.into()).unwrap()
}

/// The header the journal stores for the fixture namespace: its value is the golden one of the encodings test.
pub(crate) fn stored_header() -> crate::derived::storage::NamespaceHeader {
    const TEXT: &str = r#"{"bytes":3896,"confirmed_content_digest":"a4fd321d4b2f7cfb68dc62fd57ca2a581abaf69bdea1aead117abda53867c01f","content_digest":"a4fd321d4b2f7cfb68dc62fd57ca2a581abaf69bdea1aead117abda53867c01f","counts":{"claims":3,"reads":1,"references":2,"refusals":1,"return_queries":1,"return_reads":1},"evidence":{"address":"5716a56b676ceae526da26fd3595e939ad016e8b9e66df54c41dd35ab01d3381","digest":"11cd4d482fcf6cd9da482624681174d64345799494bec99d2c4e0050756fd681"},"mapping":"35ad4a2a87e2c744a32aa8fc636eb74b4b6f7c53abe66e4eee3540a5cb5f79e2","memory":2684,"read_revision":{"canonical":"0","derived":"0","incarnation":"0000000000000000000000000000000000000000000000000000000000000000","view":"4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945"},"recipe":{"artifact":"journal-native-fixture-composition","bounds":{},"decoder":{"artifact":"journal-native-fixture-composition","configuration":"4d116df45e2e4f7dbefd334ed2d742c0286251022353929de6d5da53d104b53f","declared_semantics":null,"frozen_inputs":[],"name":"precision-decoder-iced-x86","version":"0.0.23"},"identity":{"configuration":"54eac95c264ba15dfc9f374b52ccc8749a656de63d92cbb684ed06fa77d19fa4","input":"27872abe7ad7506a00fcebd6aa17cc249b4924d3ebe79ab9afcdea2831316869","producer":{"name":"journal-native-fixture","version":"1.0.0"}},"load_origin":{"artifact":"journal-native-fixture-composition","configuration":"74234e98afe7498fb5daf1f36ac2d78acc339464f950703b8c019892f982b90b","declared_semantics":null,"frozen_inputs":[],"name":"precision-loader-object","version":"0.0.23"},"mapping":"35ad4a2a87e2c744a32aa8fc636eb74b4b6f7c53abe66e4eee3540a5cb5f79e2","metadata":null,"qualification":"53eccf3ac285c1151eed2efdbdb6678e3cc3578449e06904c2cdb00683bdbdde","request":{"additional_entries":[],"input":"27872abe7ad7506a00fcebd6aa17cc249b4924d3ebe79ab9afcdea2831316869","minimum_string_characters":4,"producer":{"name":"journal-native-fixture","version":"1.0.0"}},"scope":[{"input":"27872abe7ad7506a00fcebd6aa17cc249b4924d3ebe79ab9afcdea2831316869","kinds":["call_targets","cross_references"],"scope":"address","stage":"file_image"}],"stage":"file_image"},"state":{"state":"current"}}"#;
    crate::derived::storage::NamespaceHeader::decode(
        TEXT.as_bytes(),
        &precision_resource_bounds::ResourceBounds::default(),
    )
    .unwrap()
}

/// Fixed schema sample with complete frozen-input metadata of the requested cardinality.
pub(crate) fn stored_header_with_frozen_inputs(
    count: usize,
) -> crate::derived::storage::NamespaceHeader {
    let mut header = stored_header();
    header.recipe.decoder.frozen_inputs =
        vec![precision_reproducibility::FrozenInputIdentity::of_content(b"captured"); count];
    header
}

/// Structurally complete empty pending catalogue with exact physical totals.
pub(crate) fn pending_header_catalogue(
    frozen_inputs: usize,
) -> (
    tempfile::TempDir,
    precision_store_redb::RedbStore,
    crate::derived::storage::CatalogRoot,
    crate::derived::storage::NamespaceHeader,
) {
    use crate::constants::STATE_TABLE;
    use crate::derived::storage::{
        CatalogRoot, CatalogWrite, WriteIntent, namespace_parts, read_root, with_catalog_changes,
    };
    use crate::derived::{
        CatalogNamespace, DERIVED_CATALOG_KEY, DerivedCatalog, DerivedNamespace, FamilyTables,
        NamespaceState, PendingCause,
    };
    use crate::schema::{FamilyDescriptor, FamilyGeneration, LAYOUT_SELECTOR_KEY, LayoutSelector};
    use precision_project_format::encode_record;
    use precision_store::{Store, StoreWriter};
    let directory = tempfile::tempdir().unwrap();
    let store =
        precision_store_redb::RedbStore::open(&directory.path().join("header-catalogue.redb"))
            .unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let held = DerivedNamespace::builder()
        .recipe(stored_header_with_frozen_inputs(frozen_inputs).recipe)
        .claims(Vec::new())
        .reads(precision_claims::ReadCertificate::new(Vec::new()))
        .state(NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired,
        })
        .build();
    let namespace = held.recipe.namespace().unwrap();
    let (header, rows) = namespace_parts(namespace, &held).unwrap();
    assert_eq!(rows.len(), 1);
    let root = CatalogRoot {
        incarnation: precision_binary_model::InputIdentity::of_content(b"borrowed-verifier"),
        revision: crate::Sequence::new(0),
        namespace_count: 0,
        cumulative_bytes: 0,
    };
    let mut writer = store.write().unwrap();
    writer
        .put(
            STATE_TABLE,
            LAYOUT_SELECTOR_KEY,
            &LayoutSelector::first().encode(),
        )
        .unwrap();
    writer
        .put(
            STATE_TABLE,
            &FamilyDescriptor::key(tables.generation()),
            &FamilyDescriptor::active(tables.generation()).encode(),
        )
        .unwrap();
    writer
        .put(
            tables.catalog().unwrap(),
            DERIVED_CATALOG_KEY,
            &encode_record(&root).unwrap(),
        )
        .unwrap();
    writer.commit().unwrap();
    let bounds = ResourceBounds::default();
    let before = DerivedCatalog::builder()
        .incarnation(root.incarnation)
        .revision(root.revision)
        .namespaces(std::collections::BTreeMap::new())
        .build();
    let mut after = before.clone();
    after.namespaces.insert(
        namespace,
        CatalogNamespace::from_full(namespace, held).unwrap(),
    );
    let std::ops::ControlFlow::Continue(()) = with_catalog_changes(
        store.write().unwrap(),
        CatalogWrite::builder()
            .before(&before)
            .after(&after)
            .bounds(&bounds)
            .admission(&bounds)
            .intent(WriteIntent::optional())
            .build(),
        &mut || Ok(()),
        |writer| {
            writer
                .commit()
                .map_err(|source| JournalError::CommitUncertain {
                    sequence: None,
                    source,
                })
        },
    )
    .unwrap() else {
        panic!("catalogue fixture stopped");
    };
    let std::ops::ControlFlow::Continue(root) = read_root(&store.read().unwrap(), &bounds).unwrap()
    else {
        panic!("catalogue root read stopped");
    };
    (directory, store, root, header)
}
