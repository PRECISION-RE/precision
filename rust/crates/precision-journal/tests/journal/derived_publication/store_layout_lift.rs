//! The store layout lift: the operator's explicit, attributed decision discards the derived representation a build
//! refuses, keeps the canonical state and marks every lost baseline unavailable.

use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, TrackingLevel,
};
use precision_claims::NamespaceId;
use precision_journal::{
    Journal, JournalError, NamespaceState, PendingCause, StoreLayoutRefusal, StoreSchemaAdmission,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter, TableInspection, TableName};
use precision_store_redb::RedbStore;

use super::support::{
    call_then_memory_code, call_then_memory_code_with_operand, damage_production_measure,
    diagnostics, publish_unselected,
};
use crate::common::{Project, status_evidence};

mod immutable_format;

const STATE: &str = "state";

fn human() -> AttributionRecord {
    AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("operator").unwrap())
        .build()
}

fn llm() -> AttributionRecord {
    AttributionRecord::builder()
        .client(ClientName::new("agent").unwrap())
        .author(AuthorName::new("operator").unwrap())
        .llm(LlmParticipation::new(None, DecisionOrigin::Llm))
        .build()
}

fn route_key(namespace: NamespaceId) -> Vec<u8> {
    [
        b"namespace-route/".as_slice(),
        namespace.identity().digest().as_slice(),
    ]
    .concat()
}

/// Opens the store on the closed directory.
fn store(directory: &tempfile::TempDir) -> RedbStore {
    RedbStore::open(&Project::store_path(directory)).unwrap()
}

fn lift(directory: &tempfile::TempDir) -> Result<precision_journal::StoreLayoutLift, JournalError> {
    Journal::lift_store_layout(
        &store(directory),
        &ResourceBounds::default(),
        &human(),
        TrackingLevel::Complete,
    )
}

fn open(directory: &tempfile::TempDir) -> Result<Journal<RedbStore>, JournalError> {
    let std::ops::ControlFlow::Continue(journal) = crate::common::open_journal(
        store(directory),
        directory.path(),
        ResourceBounds::default(),
    )?
    else {
        panic!("journal open stopped");
    };
    Ok(journal)
}

fn rows(store: &RedbStore, table: &str) -> Vec<(Vec<u8>, Vec<u8>)> {
    store
        .read()
        .unwrap()
        .scan_from(TableName::new(table).unwrap(), &[], usize::MAX)
        .unwrap()
        .into_iter()
        .map(|row| (row.key().to_vec(), row.value().to_vec()))
        .collect()
}

fn put(directory: &tempfile::TempDir, table: &str, key: &[u8], value: &[u8]) {
    let store = store(directory);
    let mut writer = store.write().unwrap();
    writer
        .put(TableName::new(table).unwrap(), key, value)
        .unwrap();
    writer.commit().unwrap();
}

fn delete(directory: &tempfile::TempDir, table: &str, key: &[u8]) {
    let store = store(directory);
    let mut writer = store.write().unwrap();
    writer.delete(TableName::new(table).unwrap(), key).unwrap();
    writer.commit().unwrap();
}

/// A closed project that published one namespace and whose route was then lost: a store this build refuses.
fn refused_store() -> (tempfile::TempDir, NamespaceId) {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);
    delete(&directory, STATE, &route_key(namespace));
    (directory, namespace)
}

fn publish_without_baseline(journal: &Journal<RedbStore>, code: &[u8]) -> (NamespaceId, usize) {
    let (namespace, claims, outcome) = super::support::publish_fixture_outcome(
        journal,
        crate::common::native_publication::native_fixture(code),
    );
    assert!(
        matches!(
            outcome,
            precision_journal::PublicationOutcome::Excluded { .. }
        ),
        "{outcome:?}"
    );
    let summary = status_evidence(journal)
        .namespaces
        .remove(&namespace)
        .unwrap();
    assert!(
        matches!(summary.state, NamespaceState::Pending {
        cause: PendingCause::BaselineUnavailable { candidate, .. }
    } if candidate == summary.content_digest),
        "{:?}",
        summary.state
    );
    (namespace, claims)
}

#[test]
fn a_refused_store_is_lifted_and_opens_with_its_baselines_unavailable() {
    let (directory, namespace) = refused_store();
    let refused = open(&directory).unwrap_err();
    assert!(
        matches!(
            refused,
            JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::NamespaceWithoutRoute { count: 1 },
                ..
            }
        ),
        "{refused:?}"
    );
    let canonical =
        ["journal", "entities", "manifest"].map(|table| rows(&store(&directory), table));
    let lifted = lift(&directory).unwrap();
    assert_eq!(lifted.ordinal, 1);
    assert_eq!(lifted.baselines.attributed_headers, 2);
    assert_eq!(lifted.baselines.unattributable_headers, 0);
    assert!(lifted.discarded.rows() > 0);
    assert_eq!(
        ["journal", "entities", "manifest"].map(|table| rows(&store(&directory), table)),
        canonical,
        "the lift keeps the journal and the canonical state byte for byte"
    );
    let journal = open(&directory).unwrap();
    assert_eq!(
        journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .namespace_count,
        0
    );
    drop(journal);
    let project = Project {
        journal: open(&directory).unwrap(),
        directory,
    };
    let (again, _) = publish_without_baseline(&project.journal, &call_then_memory_code());
    assert_eq!(again, namespace);
    let summary = status_evidence(&project.journal)
        .namespaces
        .remove(&namespace)
        .unwrap();
    assert!(
        matches!(
            &summary.state,
            NamespaceState::Pending {
                cause: PendingCause::BaselineUnavailable { candidate, .. }
            } if *candidate == summary.content_digest
        ),
        "a baseline lost to the lift is never recreated from the next publication: {:?}",
        summary.state
    );
}

#[test]
fn a_page_token_issued_before_a_lift_is_stale_after_an_identical_republication() {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &call_then_memory_code());
    let issued = project
        .journal
        .namespace_claims_page(namespace, None, None, 1)
        .unwrap()
        .continue_value()
        .expect("page completed");
    let Project { directory, journal } = project;
    drop(journal);
    delete(&directory, STATE, &route_key(namespace));
    lift(&directory).unwrap();
    let project = Project {
        journal: open(&directory).unwrap(),
        directory,
    };
    let (again, _) = publish_without_baseline(&project.journal, &call_then_memory_code());
    assert_eq!(again, namespace);

    let refused = project
        .journal
        .namespace_claims_page(namespace, Some(issued.binding), None, 1)
        .unwrap_err();

    assert!(
        matches!(
            refused,
            JournalError::Derived(precision_journal::DerivedError::StaleCursor)
        ),
        "the republished output lives in the first generation of a new catalogue incarnation: {refused:?}"
    );
}

#[test]
fn a_lift_is_recorded_with_its_attribution_and_the_next_lift_takes_the_next_ordinal() {
    let (directory, _) = refused_store();
    assert_eq!(lift(&directory).unwrap().ordinal, 1);
    let record = rows(&store(&directory), STATE)
        .into_iter()
        .find(|(key, _)| key.starts_with(b"store-layout-lift/"))
        .expect("the lift is recorded");
    assert_eq!(
        record.0,
        [b"store-layout-lift/".as_slice(), &1u64.to_be_bytes()].concat()
    );
    let text = String::from_utf8(record.1).unwrap();
    assert!(text.contains("operator") && text.contains("cli"), "{text}");
    assert!(text.contains("namespaces have no route"), "{text}");
    put(&directory, STATE, b"layout-selector", &[1]);
    assert!(matches!(
        open(&directory),
        Err(JournalError::LayoutSelectorRefused { .. })
    ));
    assert_eq!(lift(&directory).unwrap().ordinal, 2);
    assert!(open(&directory).is_ok());
}

#[test]
fn a_store_this_build_admits_is_not_lifted_and_stays_unchanged() {
    let project = Project::new();
    publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);
    let before = rows(&store(&directory), STATE);
    let refused = lift(&directory).unwrap_err();
    assert!(
        matches!(
            &refused,
            JournalError::StoreLayoutNotRefused { admission }
                if **admission == StoreSchemaAdmission::Current
        ),
        "{refused:?}"
    );
    assert_eq!(rows(&store(&directory), STATE), before);
}

#[test]
fn an_llm_origin_lift_is_refused_and_the_store_is_unchanged() {
    let (directory, _) = refused_store();
    let before = rows(&store(&directory), STATE);
    let refused = Journal::lift_store_layout(
        &store(&directory),
        &ResourceBounds::default(),
        &llm(),
        TrackingLevel::Complete,
    )
    .unwrap_err();
    assert!(
        matches!(refused, JournalError::StoreLayoutLiftRequiresHuman),
        "{refused:?}"
    );
    assert_eq!(rows(&store(&directory), STATE), before);
}

#[test]
fn a_schema_newer_than_this_build_is_not_a_layout_refusal_and_is_not_lifted() {
    let (directory, _) = refused_store();
    put(&directory, STATE, b"schema", b"9.9.9");
    let before = rows(&store(&directory), STATE);
    let refused = lift(&directory).unwrap_err();
    assert!(
        matches!(refused, JournalError::SchemaTooNew { .. }),
        "{refused:?}"
    );
    assert_eq!(rows(&store(&directory), STATE), before);
}

#[test]
fn a_store_that_advanced_its_generation_is_lifted_and_restarts_with_one_clean_family() {
    let project = Project::new();
    let (first, _) = publish_unselected(&project.journal, &call_then_memory_code());
    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let second_code = call_then_memory_code_with_operand(0x2c);
    let (second, _) = publish_unselected(&project.journal, &second_code);
    let Project { directory, journal } = project;
    drop(journal);
    put(&directory, STATE, b"layout-selector", &[1]);
    assert!(open(&directory).is_err());
    let lifted = lift(&directory).unwrap();
    assert_eq!(lifted.baselines.attributed_headers, 4);
    let gone = store(&directory);
    for role in [
        "derived-catalog",
        "derived-namespaces",
        "derived-items",
        "derived-owners",
        "derived-elements",
        "derived-attestations",
    ] {
        let name = format!("{role}-g2");
        let table = TableName::new(&name).unwrap();
        assert_eq!(
            gone.read().unwrap().inspect_table(table).unwrap(),
            TableInspection::Missing,
            "the lift drops the tables of every generation, not only their rows"
        );
    }
    drop(gone);
    let project = Project {
        journal: open(&directory).unwrap(),
        directory,
    };
    assert_eq!(
        project
            .journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .namespace_count,
        0
    );
    let advance = project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    assert_eq!(
        advance.opened.get(),
        2,
        "the lifted store restarts from the first family"
    );
    for (namespace, code) in [(first, call_then_memory_code()), (second, second_code)] {
        let (again, _) = publish_without_baseline(&project.journal, &code);
        assert_eq!(again, namespace);
        assert!(
            matches!(
                status_evidence(&project.journal).namespaces[&namespace].state,
                NamespaceState::Pending {
                    cause: PendingCause::BaselineUnavailable { .. }
                }
            ),
            "both lost baselines stay unavailable across generations"
        );
    }
}

#[test]
fn a_header_of_the_row_shape_names_its_namespace_even_when_its_value_decodes_to_nothing() {
    let project = Project::new();
    let Project { directory, journal } = project;
    drop(journal);
    let namespace_key = [0x5a; 32];
    put(
        &directory,
        "derived-namespaces",
        &namespace_key,
        b"not a header",
    );
    put(&directory, "derived-namespaces", b"short", b"not a header");
    let refused = open(&directory).unwrap_err();
    assert!(
        matches!(
            refused,
            JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::RowPayload { .. },
                ..
            }
        ),
        "{refused:?}"
    );
    let lifted = lift(&directory).unwrap();
    assert_eq!(lifted.baselines.attributed_headers, 1);
    assert_eq!(lifted.baselines.unattributable_headers, 1);
    let marked = rows(&store(&directory), STATE)
        .into_iter()
        .any(|(key, _)| key == [b"baseline-unavailable/".as_slice(), &namespace_key].concat());
    assert!(
        marked,
        "the key of the header names the namespace whose baseline is lost"
    );
    assert!(open(&directory).is_ok());
}

#[test]
fn a_store_with_a_fenced_namespace_is_lifted_without_its_fence_and_opens_clean() {
    let project = Project::new();
    let (damaged, _) = publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);
    damage_production_measure(
        &store(&directory),
        "derived-namespaces-g1",
        damaged.identity().digest(),
    );
    assert_eq!(open(&directory).unwrap().family_isolations().len(), 1);
    assert!(
        rows(&store(&directory), STATE)
            .iter()
            .any(|(key, _)| key.starts_with(b"namespace-fence/")),
        "the fence is recorded"
    );
    put(&directory, STATE, b"layout-selector", &[1]);
    assert!(open(&directory).is_err());

    let lifted = lift(&directory).unwrap();

    assert_eq!(lifted.baselines.attributed_headers, 2);
    assert!(
        !rows(&store(&directory), STATE)
            .iter()
            .any(|(key, _)| key.starts_with(b"namespace-fence/")),
        "a fence names rows of a family the lift dropped"
    );
    let journal = open(&directory).unwrap();
    assert_eq!(journal.family_isolations().len(), 0);
    assert_eq!(
        journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .namespace_count,
        0
    );
}

#[test]
fn a_reserved_derived_name_is_dropped_by_the_lift_and_the_store_opens() {
    let project = Project::new();
    let Project { directory, journal } = project;
    drop(journal);
    put(&directory, "derived-items-g01", b"row", b"value");
    let refused = open(&directory).unwrap_err();
    assert!(
        matches!(
            refused,
            JournalError::StoreLayoutRefused {
                refusal: StoreLayoutRefusal::ReservedTableName { .. },
                ..
            }
        ),
        "{refused:?}"
    );
    lift(&directory).unwrap();
    let reserved = store(&directory);
    assert_eq!(
        reserved
            .read()
            .unwrap()
            .inspect_table(TableName::new("derived-items-g01").unwrap())
            .unwrap(),
        TableInspection::Missing,
        "a reserved name is derived state and goes with the representation"
    );
    drop(reserved);
    assert!(open(&directory).is_ok());
}

#[test]
fn a_refused_store_is_named_by_the_check_and_stays_unchanged() {
    let (directory, _) = refused_store();
    let before = rows(&store(&directory), STATE);
    let refused = Journal::<RedbStore>::check_store_layout(&store(&directory)).unwrap_err();
    assert!(refused.is_store_layout_refusal(), "{refused:?}");
    assert_eq!(refused.store_layout_refusal_kind(), Some("store-layout"));
    assert_eq!(rows(&store(&directory), STATE), before);
}

#[test]
fn a_store_this_build_admits_passes_the_check_and_stays_unchanged() {
    let project = Project::new();
    publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);
    let before = rows(&store(&directory), STATE);
    assert_eq!(
        Journal::<RedbStore>::check_store_layout(&store(&directory)).unwrap(),
        StoreSchemaAdmission::Current
    );
    assert_eq!(rows(&store(&directory), STATE), before);
}

#[test]
fn a_failure_that_no_lift_remedies_has_no_refusal_kind() {
    let (directory, _) = refused_store();
    put(&directory, STATE, b"schema", b"9.9.9");
    let failure = Journal::<RedbStore>::check_store_layout(&store(&directory)).unwrap_err();
    assert!(
        matches!(failure, JournalError::SchemaTooNew { .. }),
        "{failure:?}"
    );
    assert_eq!(failure.store_layout_refusal_kind(), None);
}

/// The stored record of the lift with the given ordinal, as JSON.
fn lift_record(directory: &tempfile::TempDir, ordinal: u64) -> serde_json::Value {
    let key = [b"store-layout-lift/".as_slice(), &ordinal.to_be_bytes()].concat();
    let (_, value) = rows(&store(directory), STATE)
        .into_iter()
        .find(|(candidate, _)| *candidate == key)
        .expect("the lift is recorded");
    serde_json::from_slice(&value).unwrap()
}

#[test]
fn the_lift_record_states_who_lifted_and_that_the_decision_was_a_human_one() {
    let (directory, _) = refused_store();
    assert_eq!(lift(&directory).unwrap().ordinal, 1);
    let lifted_by = &lift_record(&directory, 1)["lifted_by"];
    assert_eq!(lifted_by["client"], "cli", "{lifted_by}");
    assert_eq!(lifted_by["author"], "operator", "{lifted_by}");
    assert_eq!(lifted_by["level"], "complete", "{lifted_by}");
    assert!(
        lifted_by.get("llm").is_none(),
        "a human decision records no language model participation: {lifted_by}"
    );
}

#[test]
fn a_store_a_newer_build_wrote_is_never_lifted_whatever_else_is_damaged_in_it() {
    // A damaged fence record is a refusal the lift remedies, but not in a store whose schema is newer than the
    // build: the newer build's layout is not this build's to judge, and a lift would downgrade it.
    let (directory, _) = refused_store();
    put(&directory, STATE, b"schema", b"9.9.9");
    put(
        &directory,
        STATE,
        b"namespace-fence/damaged",
        b"not a fence",
    );
    let before = rows(&store(&directory), STATE);

    let checked = Journal::<RedbStore>::check_store_layout(&store(&directory)).unwrap_err();
    let lifted = lift(&directory).unwrap_err();

    for failure in [checked, lifted] {
        assert!(
            matches!(failure, JournalError::SchemaTooNew { .. }),
            "{failure:?}"
        );
        assert_eq!(failure.store_layout_refusal_kind(), None);
    }
    assert_eq!(rows(&store(&directory), STATE), before);
    assert!(matches!(
        open(&directory),
        Err(JournalError::SchemaTooNew { .. })
    ));
}

#[test]
fn the_check_is_the_decision_the_open_takes_and_a_held_refusal_is_one_the_lift_remedies() {
    // A descriptor row of a generation that holds no table nor is selected is read by the open's family directory and
    // not by the layout classification: the check must refuse it as the open does, and the lift must remedy it.
    let project = Project::new();
    publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);
    let existing = rows(&store(&directory), STATE)
        .into_iter()
        .map(|(key, _)| key)
        .find(|key| key.starts_with(b"family-descriptor/"))
        .expect("the first family has a descriptor");
    let prefix_length = existing.len() - size_of::<u64>();
    let stray = [&existing[..prefix_length], &7_u64.to_be_bytes()].concat();
    put(&directory, STATE, &stray, b"not a descriptor");

    let Err(opened) = open(&directory) else {
        panic!("the open refuses the store");
    };
    let checked = Journal::<RedbStore>::check_store_layout(&store(&directory)).unwrap_err();

    assert!(opened.is_store_layout_refusal(), "{opened:?}");
    assert_eq!(
        checked.store_layout_refusal_kind(),
        opened.store_layout_refusal_kind(),
        "the check names the refusal the open raises: {checked:?} against {opened:?}"
    );
    assert_eq!(lift(&directory).unwrap().ordinal, 1);
    assert!(open(&directory).is_ok());
}

#[test]
fn the_lift_counts_the_baselines_it_made_unavailable_and_not_the_header_rows_that_named_them() {
    // One legacy row and one family's control and production name a single logical baseline.
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);
    put(
        &directory,
        "derived-namespaces",
        namespace.identity().digest().as_slice(),
        b"a header of the row shape",
    );
    put(&directory, STATE, b"layout-selector", &[1]);

    let lifted = lift(&directory).unwrap();

    assert_eq!(
        lifted.baselines.attributed_headers, 3,
        "one legacy row, one control and one production"
    );
    assert_eq!(lifted.baselines.namespaces, 1, "one baseline");
}

#[test]
fn the_lift_logs_the_baselines_it_made_unavailable_and_the_header_rows_apart() {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);
    put(
        &directory,
        "derived-namespaces",
        namespace.identity().digest().as_slice(),
        b"a header of the row shape",
    );
    put(&directory, STATE, b"layout-selector", &[1]);
    drop(diagnostics());
    let operator = AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("lift-log-probe").unwrap())
        .build();

    Journal::lift_store_layout(
        &store(&directory),
        &ResourceBounds::default(),
        &operator,
        TrackingLevel::Complete,
    )
    .unwrap();

    let log = diagnostics();
    let line = log
        .lines()
        .find(|line| line.contains("author=lift-log-probe") && line.contains("store layout lifted"))
        .unwrap_or_else(|| panic!("the lift is logged: {log}"));
    assert!(
        line.contains("baselines_lost=1") && line.contains("header_rows=3"),
        "three metadata rows named one baseline: {line}"
    );
}

#[test]
fn a_namespace_whose_loss_an_earlier_lift_recorded_is_not_a_baseline_this_lift_made_unavailable() {
    let (directory, namespace) = refused_store();
    let first = lift(&directory).unwrap();
    assert_eq!(first.baselines.namespaces, 1);
    // The namespace is published again and, with no confirmation, still has no trusted baseline.
    let journal = open(&directory).unwrap();
    let (again, _) = publish_without_baseline(&journal, &call_then_memory_code());
    assert_eq!(again, namespace, "the same code is the same namespace");
    drop(journal);
    put(&directory, STATE, b"layout-selector", &[1]);

    let second = lift(&directory).unwrap();

    assert_eq!(
        second.baselines.attributed_headers, 2,
        "the control and production name the same already unavailable baseline"
    );
    assert_eq!(
        second.baselines.namespaces, 0,
        "its baseline was already unavailable: this lift made none unavailable"
    );
}

#[test]
fn an_older_schema_no_upgrade_admits_is_decided_before_any_layout_read() {
    // A store of a schema this build never shipped is not this build's to classify: no layout refusal, however
    // damaged the layout is, may name a lift that would stamp it as its own.
    let project = Project::new();
    publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);
    let existing = rows(&store(&directory), STATE)
        .into_iter()
        .map(|(key, _)| key)
        .find(|key| key.starts_with(b"family-descriptor/"))
        .expect("the first family has a descriptor");
    let prefix_length = existing.len() - size_of::<u64>();
    let stray = [&existing[..prefix_length], &7_u64.to_be_bytes()].concat();
    put(&directory, STATE, &stray, b"not a descriptor");
    put(&directory, STATE, b"schema", b"0.0.0");
    let before = rows(&store(&directory), STATE);

    let checked = Journal::<RedbStore>::check_store_layout(&store(&directory)).unwrap_err();
    let opened = open(&directory).unwrap_err();
    let lifted = lift(&directory).unwrap_err();

    for failure in [&checked, &opened, &lifted] {
        assert!(
            matches!(failure, JournalError::SchemaUpgradeUnavailable { .. }),
            "{failure:?}"
        );
        assert_eq!(failure.store_layout_refusal_kind(), None, "{failure:?}");
    }
    assert_eq!(
        rows(&store(&directory), STATE),
        before,
        "the store is unchanged"
    );
}

#[test]
fn the_lift_leaves_none_of_the_derived_representations_this_build_added_beyond_its_own_records() {
    use precision_store::StoreRead as _;
    use precision_store::VisitOutcome;

    // A store that holds every derived representation: headers, items and indexes, attestations, routes, a sealed
    // family, a fence and a cache result.
    let project = Project::new();
    let (damaged, _) = publish_unselected(&project.journal, &call_then_memory_code());
    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    publish_unselected(&project.journal, &call_then_memory_code_with_operand(0x2c));
    let Project { directory, journal } = project;
    drop(journal);
    damage_production_measure(
        &store(&directory),
        "derived-namespaces-g1",
        damaged.identity().digest(),
    );
    assert_eq!(open(&directory).unwrap().family_isolations().len(), 1);
    put(&directory, STATE, b"layout-selector", &[1]);
    let present: Vec<Vec<u8>> = rows(&store(&directory), STATE)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    for required in [
        b"namespace-route/".as_slice(),
        b"namespace-fence/",
        b"derived-initialized",
        b"family-descriptor/",
    ] {
        assert!(
            present.iter().any(|key| key.starts_with(required)),
            "the fixture holds no {} before the lift, so the absence after it proves nothing",
            String::from_utf8_lossy(required)
        );
    }
    immutable_format::assert_source_rows_present(&every_row(&directory));
    lift(&directory).unwrap();

    let state_keys: Vec<Vec<u8>> = rows(&store(&directory), STATE)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    let mut derived_tables = Vec::new();
    store(&directory)
        .read()
        .unwrap()
        .visit_table_metadata(&mut |raw| {
            let name = raw.validate().unwrap().name.as_str().to_owned();
            if name.starts_with("derived-") {
                derived_tables.push(name);
            }
            std::ops::ControlFlow::Continue(())
        })
        .map(|outcome| assert_eq!(outcome, VisitOutcome::Exhausted))
        .unwrap();

    assert_eq!(
        derived_tables,
        Vec::<String>::new(),
        "no derived table remains"
    );
    for forbidden in [
        b"namespace-route/".as_slice(),
        b"namespace-fence/",
        b"derived-initialized",
    ] {
        assert!(
            !state_keys.iter().any(|key| key.starts_with(forbidden)),
            "{} survives the lift",
            String::from_utf8_lossy(forbidden)
        );
    }
    assert_eq!(
        state_keys
            .iter()
            .filter(|key| key.starts_with(b"family-descriptor/"))
            .count(),
        1,
        "only the descriptor of the first family is written, the sealed family's is gone"
    );
    assert!(
        state_keys
            .iter()
            .any(|key| key.starts_with(b"store-layout-lift/")),
        "the lift record is the trail and stays"
    );
    assert!(
        state_keys
            .iter()
            .any(|key| key.starts_with(b"baseline-unavailable/")),
        "the lost baselines stay recorded"
    );
}

// A store written by an earlier build of this batch names the retired representation tag of the layout control: it is
// refused by that tag alone, before any header is read, and the operator's lift is its only remedy (D-W7R-1).

/// The key of the layout control in the state table.
const CONTROL: &[u8] = b"layout-control";

/// The first retired tag and its initialized state byte.
const RETIRED_CONTROL: [u8; 2] = [1, 1];

fn every_row(
    directory: &tempfile::TempDir,
) -> std::collections::BTreeMap<String, Vec<precision_store::KeyValue>> {
    crate::common::stored_rows(directory)
}

/// Removes the memory member from every complete production, preserving the separate logical controls.
fn without_the_memory_member(directory: &tempfile::TempDir) {
    let headers = rows(&store(directory), "derived-namespaces-g1");
    for (key, value) in headers.into_iter().filter(|(key, _)| key.len() == 64) {
        let text = String::from_utf8(value).unwrap();
        let start = text
            .find("\"memory\":")
            .expect("the header names its memory");
        let end = start
            + text[start..]
                .find(',')
                .expect("the memory member is not the last")
            + 1;
        let edited = format!("{}{}", &text[..start], &text[end..]);
        put(directory, "derived-namespaces-g1", &key, edited.as_bytes());
    }
}

/// A closed project with one published namespace whose control names the retired tag; the headers lack their memory
/// member when `retired_headers` is set.
fn retired_tag_store(retired_headers: bool) -> (tempfile::TempDir, NamespaceId) {
    let (directory, namespace, _) = retired_tag_store_with_incarnation(retired_headers);
    (directory, namespace)
}

/// [`retired_tag_store`] with the incarnation the catalogue had before the control was overwritten.
fn retired_tag_store_with_incarnation(
    retired_headers: bool,
) -> (
    tempfile::TempDir,
    NamespaceId,
    precision_binary_model::InputIdentity,
) {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &call_then_memory_code());
    let incarnation = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete")
        .revision
        .incarnation;
    let Project { directory, journal } = project;
    drop(journal);
    put(&directory, STATE, CONTROL, &RETIRED_CONTROL);
    if retired_headers {
        without_the_memory_member(&directory);
    }
    (directory, namespace, incarnation)
}

fn assert_refused_by_the_retired_tag(refusal: &JournalError) {
    assert!(
        matches!(
            refusal,
            JournalError::LayoutControlRefused {
                source: precision_journal::LayoutControlError::UnknownTag { tag: 1 }
            }
        ),
        "{refusal:?}"
    );
    assert_eq!(refusal.store_layout_refusal_kind(), Some("layout-control"));
}

#[test]
fn a_store_whose_control_names_the_retired_family_tag_is_refused_with_every_table_unchanged() {
    let (directory, _) = retired_tag_store(true);
    let before = every_row(&directory);

    let refused = open(&directory).unwrap_err();

    assert_refused_by_the_retired_tag(&refused);
    assert_eq!(
        every_row(&directory),
        before,
        "the refusal reads no header and writes no fence or loss record"
    );
}

#[test]
fn a_retired_tag_with_current_headers_is_refused_the_same_way() {
    let (directory, _) = retired_tag_store(false);
    let before = every_row(&directory);

    let refused = open(&directory).unwrap_err();

    assert_refused_by_the_retired_tag(&refused);
    assert_eq!(
        every_row(&directory),
        before,
        "the tag decides, not the payload"
    );
}

#[test]
fn the_check_names_a_retired_tag_store_as_the_open_does_and_changes_nothing() {
    let (directory, _) = retired_tag_store(true);
    let before = every_row(&directory);

    let refused = Journal::<RedbStore>::check_store_layout(&store(&directory)).unwrap_err();

    assert_refused_by_the_retired_tag(&refused);
    assert!(refused.is_store_layout_refusal());
    assert_eq!(every_row(&directory), before);
}

#[test]
fn an_llm_origin_lift_of_a_retired_tag_store_is_refused_and_the_store_is_unchanged() {
    let (directory, _) = retired_tag_store(true);
    let before = every_row(&directory);

    let refused = Journal::lift_store_layout(
        &store(&directory),
        &ResourceBounds::default(),
        &llm(),
        TrackingLevel::Complete,
    )
    .unwrap_err();

    assert!(
        matches!(refused, JournalError::StoreLayoutLiftRequiresHuman),
        "{refused:?}"
    );
    assert_eq!(every_row(&directory), before);
}

#[test]
fn a_human_lift_of_a_retired_tag_store_opens_it_under_the_current_tag_with_its_baselines_unavailable()
 {
    let (directory, namespace, incarnation) = retired_tag_store_with_incarnation(true);
    let canonical =
        ["journal", "entities", "manifest"].map(|table| rows(&store(&directory), table));

    let lifted = lift(&directory).unwrap();

    assert_eq!(lifted.baselines.attributed_headers, 2);
    let state_rows = rows(&store(&directory), STATE);
    let with_prefix = |prefix: &[u8]| {
        state_rows
            .iter()
            .filter(|(key, _)| key.starts_with(prefix))
            .count()
    };
    assert_eq!(
        with_prefix(b"baseline-unavailable/"),
        1,
        "one logical baseline loss covers its control and complete production"
    );
    assert_eq!(
        with_prefix(b"store-layout-lift/"),
        1,
        "the lift record was written"
    );
    assert_eq!(
        ["journal", "entities", "manifest"].map(|table| rows(&store(&directory), table)),
        canonical,
        "the lift keeps the canonical bytes"
    );
    assert_eq!(
        state_rows
            .iter()
            .find(|(key, _)| key == CONTROL)
            .map(|(_, value)| value.clone()),
        Some(vec![3, 2]),
        "the lift leaves the control under the current tag, pending materialization"
    );
    drop(open(&directory).unwrap());
    assert_eq!(
        rows(&store(&directory), STATE)
            .into_iter()
            .find(|(key, _)| key == CONTROL)
            .map(|(_, value)| value),
        Some(vec![3, 1]),
        "the open that follows initializes it"
    );
    let project = Project {
        journal: open(&directory).unwrap(),
        directory,
    };
    assert_ne!(
        project
            .journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary must complete")
            .revision
            .incarnation,
        incarnation,
        "the lifted catalogue takes a fresh incarnation"
    );
    let (again, _) = publish_without_baseline(&project.journal, &call_then_memory_code());
    assert_eq!(again, namespace);
    let summary = status_evidence(&project.journal)
        .namespaces
        .remove(&namespace)
        .unwrap();
    assert!(
        matches!(
            &summary.state,
            NamespaceState::Pending {
                cause: PendingCause::BaselineUnavailable { .. }
            }
        ),
        "{:?}",
        summary.state
    );
}
