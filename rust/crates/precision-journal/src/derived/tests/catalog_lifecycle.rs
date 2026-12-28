use super::support::{open, project, retained_rows, store};
use crate::constants::STATE_TABLE;
use crate::derived::{DERIVED_CATALOG_KEY, DERIVED_CATALOG_TABLE, DERIVED_INITIALIZED_KEY};
use crate::{
    CacheConfiguration, CacheIdentity, CacheWriteOutcome, DerivedError, FamilyFault,
    FamilyFaultSite, FamilyGeneration, FamilyIsolation, Journal, JournalError,
};
use precision_binary_model::InputIdentity;
use precision_claims::{Producer, ProducerName, ProducerVersion};
use precision_store::{KeyValue, Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;

/// Asserts that opening sealed the first family because its root does not read, and that every retained row outside
/// the layout state is exactly as it was: the sealed family is preserved, the damaged root included.
fn assert_root_fault_sealed(
    journal: Journal<RedbStore>,
    directory: &tempfile::TempDir,
    before: &[Vec<KeyValue>],
) -> FamilyIsolation {
    let mut isolations = journal.family_isolations();
    drop(journal);
    assert_eq!(isolations.len(), 1);
    assert_eq!(
        isolations[0].faults,
        vec![FamilyFault {
            generation: FamilyGeneration::FIRST,
            site: FamilyFaultSite::Root,
            rows: 1,
        }]
    );
    assert_eq!(isolations[0].advance.sealed, vec![FamilyGeneration::FIRST]);
    assert_eq!(
        retained_rows(&store(directory))[1..],
        before[1..],
        "the sealed family and every canonical table keep their rows byte for byte"
    );
    isolations.remove(0)
}

// Boundary decision (classified N/G/F): a root that does not read is damage inside one family whose outer layout
// records are valid, so the family is sealed and the store opens; it is no longer a refusal of the whole open.
#[test]
fn an_initialized_catalog_without_a_root_seals_its_family_and_never_reinitializes_it() {
    let (directory, journal) = project();
    drop(journal);
    let database = store(&directory);
    let mut writer = database.write().unwrap();
    writer
        .delete(DERIVED_CATALOG_TABLE, DERIVED_CATALOG_KEY)
        .unwrap();
    writer.commit().unwrap();
    let before = retained_rows(&database);
    drop(database);
    let journal = open(&directory).unwrap();
    let isolation = assert_root_fault_sealed(journal, &directory, &before);
    assert!(matches!(
        &*isolation.cause,
        JournalError::Derived(DerivedError::MissingCatalog)
    ));
}

#[test]
fn a_root_without_its_marker_refuses_reopen_without_reinitializing() {
    let (directory, journal) = project();
    drop(journal);
    let database = store(&directory);
    let mut writer = database.write().unwrap();
    writer.delete(STATE_TABLE, DERIVED_INITIALIZED_KEY).unwrap();
    writer.commit().unwrap();
    let before = retained_rows(&database);
    drop(database);
    assert!(matches!(
        open(&directory),
        Err(JournalError::Derived(
            DerivedError::MissingInitializationMarker
        ))
    ));
    assert_eq!(retained_rows(&store(&directory)), before);
}

#[test]
fn retained_attestations_without_catalog_or_marker_refuse_reinitialization() {
    let (directory, journal) = project();
    drop(journal);
    let database = store(&directory);
    let mut writer = database.write().unwrap();
    writer
        .delete(DERIVED_CATALOG_TABLE, DERIVED_CATALOG_KEY)
        .unwrap();
    writer.delete(STATE_TABLE, DERIVED_INITIALIZED_KEY).unwrap();
    writer
        .put(
            crate::derived::DERIVED_ATTESTATIONS_TABLE,
            InputIdentity::of_content(b"retained-attestation-without-catalog").digest(),
            b"{}",
        )
        .unwrap();
    writer.commit().unwrap();
    let before = retained_rows(&database);
    drop(database);
    assert!(matches!(
        open(&directory),
        Err(JournalError::Derived(
            DerivedError::MissingInitializationMarker
        ))
    ));
    assert_eq!(retained_rows(&store(&directory)), before);
}

#[test]
fn an_invalid_marker_retains_its_actual_digest_and_every_refused_row() {
    let (directory, journal) = project();
    drop(journal);
    let database = store(&directory);
    let marker = b"corrupt-marker";
    let mut writer = database.write().unwrap();
    writer
        .put(STATE_TABLE, DERIVED_INITIALIZED_KEY, marker)
        .unwrap();
    writer.commit().unwrap();
    let before = retained_rows(&database);
    drop(database);
    assert!(
        matches!(open(&directory), Err(JournalError::Derived(DerivedError::InvalidInitializationMarker { actual }))
        if actual == InputIdentity::of_content(marker))
    );
    assert_eq!(retained_rows(&store(&directory)), before);
}

#[test]
fn malformed_root_bytes_are_sealed_with_the_walkable_decoder_and_all_rows_preserved() {
    let (directory, journal) = project();
    drop(journal);
    let database = store(&directory);
    let mut writer = database.write().unwrap();
    writer
        .put(DERIVED_CATALOG_TABLE, DERIVED_CATALOG_KEY, b"{")
        .unwrap();
    writer.commit().unwrap();
    let before = retained_rows(&database);
    drop(database);
    let journal = open(&directory).unwrap();
    let isolation = assert_root_fault_sealed(journal, &directory, &before);
    let cause = &*isolation.cause;
    assert!(matches!(
        cause,
        JournalError::Derived(DerivedError::StoredSource(_))
    ));
    let source =
        std::error::Error::source(cause)
            .unwrap()
            .source()
            .unwrap()
            .source()
            .unwrap()
            .downcast_ref::<precision_project_format::SourceError<
                std::convert::Infallible,
                std::convert::Infallible,
            >>()
            .unwrap();
    assert!(matches!(
        source,
        precision_project_format::SourceError::Grammar(_)
    ));
    assert_eq!(
        std::error::Error::source(source)
            .unwrap()
            .downcast_ref::<precision_project_format::GrammarError>()
            .unwrap(),
        &precision_project_format::GrammarError {
            offset: 1,
            expected: precision_project_format::Expectation::KeyOrObjectEnd,
            found: precision_project_format::SourceKind::End,
        }
    );
}

#[test]
fn a_noncanonical_root_is_sealed_without_silent_normalization() {
    let (directory, journal) = project();
    drop(journal);
    let database = store(&directory);
    let mut writer = database.write().unwrap();
    let mut bytes = writer
        .get(DERIVED_CATALOG_TABLE, DERIVED_CATALOG_KEY)
        .unwrap()
        .unwrap();
    bytes.push(b' ');
    writer
        .put(DERIVED_CATALOG_TABLE, DERIVED_CATALOG_KEY, &bytes)
        .unwrap();
    writer.commit().unwrap();
    let before = retained_rows(&database);
    drop(database);
    let journal = open(&directory).unwrap();
    let isolation = assert_root_fault_sealed(journal, &directory, &before);
    assert!(matches!(
        &*isolation.cause,
        JournalError::Derived(DerivedError::NonCanonical)
    ));
}

#[test]
fn complete_catalog_loss_issues_a_fresh_incarnation_and_never_reuses_old_stamps() {
    let (directory, journal) = project();
    let identity = CacheIdentity::builder()
        .input(InputIdentity::of_content(b"catalog-incarnation-fixture"))
        .producer(
            Producer::builder()
                .name(ProducerName::new("catalog-cache-fixture").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
        )
        .configuration(CacheConfiguration::of(b"fixture"))
        .build();
    let before = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let witness = InputIdentity::of_content(b"no-return-witness");
    let key = before.cache_key(identity, witness);
    assert_eq!(
        journal.cache_result(&key, b"old-incarnation").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    drop(journal);
    let database = store(&directory);
    let canonical = database
        .read()
        .unwrap()
        .get(
            crate::constants::MANIFEST_TABLE,
            crate::constants::MANIFEST_KEY,
        )
        .unwrap();
    let mut writer = database.write().unwrap();
    writer
        .delete(DERIVED_CATALOG_TABLE, DERIVED_CATALOG_KEY)
        .unwrap();
    writer.delete(STATE_TABLE, DERIVED_INITIALIZED_KEY).unwrap();
    writer.commit().unwrap();
    drop(database);
    let journal = open(&directory).unwrap();
    let current = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    assert_ne!(current.incarnation, before.revision().incarnation);
    assert_eq!(current.canonical, before.revision().canonical);
    assert_eq!(current.derived, before.revision().derived);
    assert_eq!(current.view, before.revision().view);
    assert_eq!(
        journal.cached_result(&key).unwrap(),
        std::ops::ControlFlow::Continue(None)
    );
    assert_eq!(
        journal.cache_result(&key, b"must-refuse").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::StaleIncarnation {
            current: current.incarnation,
        })
    );
    assert_reconstructed_view_admission(&journal, before.revision(), current);
    drop(journal);
    assert_eq!(
        store(&directory)
            .read()
            .unwrap()
            .get(
                crate::constants::MANIFEST_TABLE,
                crate::constants::MANIFEST_KEY
            )
            .unwrap(),
        canonical
    );
    assert_eq!(
        open(&directory)
            .unwrap()
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .revision(),
        current
    );
}

fn assert_reconstructed_view_admission(
    journal: &crate::Journal<precision_store_redb::RedbStore>,
    expected: crate::AnalysisRevision,
    actual: crate::AnalysisRevision,
) {
    use crate::{AppendOutcome, AppendRequest, ManifestEdit};
    use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};

    let attribution = TrackedAttribution::Minimal(MinimalAttribution::new(
        ClientName::new("catalog-view-admission-test").unwrap(),
    ));
    let before = journal.manifest().unwrap();
    for edits in [
        Vec::new(),
        vec![ManifestEdit::add_input(InputIdentity::of_content(
            b"refused-incarnation-input",
        ))],
    ] {
        let request = AppendRequest::builder()
            .attribution(attribution.clone())
            .edits(Vec::new())
            .manifest_edits(edits)
            .expected_analysis_revision(expected)
            .build();
        let failure = journal.append(&request).unwrap_err();
        let conflict = std::error::Error::source(&failure)
            .unwrap()
            .downcast_ref::<crate::AnalysisRevisionConflict>()
            .unwrap();
        assert_eq!(conflict.expected, expected);
        assert_eq!(conflict.actual, actual);
        assert_eq!(
            journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot must complete")
                .revision(),
            actual
        );
        assert_eq!(journal.manifest().unwrap(), before);
    }
    let request = AppendRequest::builder()
        .attribution(attribution)
        .edits(Vec::new())
        .expected_analysis_revision(actual)
        .build();
    assert_eq!(
        journal.append(&request).unwrap(),
        std::ops::ControlFlow::Continue(AppendOutcome::Unchanged)
    );
    assert_eq!(
        journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .revision(),
        actual
    );
}

#[cfg(feature = "fault-injection")]
#[test]
fn first_catalog_initialization_waits_for_the_complete_durable_canonical_prefix() {
    use crate::{AppendRequest, ManifestEdit, Sequence};
    use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
    let (directory, journal) = project();
    let journal = journal.with_cut_hook(std::sync::Arc::new(precision_cut_points::CutAt::new(
        crate::constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION,
    )));
    let input = InputIdentity::of_content(b"pending-catalog-fixture");
    let request = AppendRequest::builder()
        .attribution(TrackedAttribution::Minimal(MinimalAttribution::new(
            ClientName::new("catalog-lifecycle-test").unwrap(),
        )))
        .edits(Vec::new())
        .manifest_edits(vec![ManifestEdit::add_input(input)])
        .build();
    assert!(matches!(
        journal.append(&request),
        Err(JournalError::Cut(_))
    ));
    drop(journal);
    let database = store(&directory);
    let mut writer = database.write().unwrap();
    writer
        .delete(DERIVED_CATALOG_TABLE, DERIVED_CATALOG_KEY)
        .unwrap();
    writer.delete(STATE_TABLE, DERIVED_INITIALIZED_KEY).unwrap();
    writer.commit().unwrap();
    let before = retained_rows(&database);
    drop(database);
    let journal = open(&directory).unwrap();
    assert_eq!(journal.materialized_through().unwrap(), Sequence::NONE);
    drop(journal);
    let database = store(&directory);
    assert_eq!(retained_rows(&database), before);
    assert_eq!(
        database
            .read()
            .unwrap()
            .get(DERIVED_CATALOG_TABLE, DERIVED_CATALOG_KEY)
            .unwrap(),
        None
    );
    assert_eq!(
        database
            .read()
            .unwrap()
            .get(STATE_TABLE, DERIVED_INITIALIZED_KEY)
            .unwrap(),
        None
    );
    drop(database);
    let journal = open(&directory).unwrap();
    let bounds = precision_resource_bounds::ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    assert!(
        journal
            .recover(None, &memory, &|| Ok(()))
            .unwrap()
            .is_continue()
    );
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(snapshot.revision().canonical, Sequence::new(1));
    assert_eq!(snapshot.revision().derived, Sequence::NONE);
    assert_eq!(journal.materialized_through().unwrap(), Sequence::new(1));
    assert!(snapshot.manifest().inputs().contains(&input));
}
