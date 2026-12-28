use std::fs;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use precision_claims::{
    AnalysisRequest, Claim, NamespaceId, Producer, ProducerName, ProducerVersion, SelectedAnalysis,
    SelectedAnalysisSet, SourceClass,
};
use precision_cut_points::CutAt;
use precision_journal::constants::{
    CHECKPOINTS_TABLE, ENTITIES_TABLE, JOURNAL_TABLE, MANIFEST_KEY, MANIFEST_TABLE,
    MATERIALIZED_KEY, SCHEMA_KEY, STATE_TABLE,
};
use precision_journal::{
    CheckpointRecord, CheckpointState, DerivedDiscard, EntityChange, JournalEntry, JournalError,
    JournalRange, OperationKind, Sequence, StoreSchemaVersion,
};
use precision_project::{
    CheckpointReason, CheckpointRecovery, OpenOptions, OpenOutcome, OpenReport, ProjectError,
    named_cut_point,
};
use precision_project_format::{
    EntityFile, FormatVersion, ProjectFile, ProjectManifest, encode_record, replace_file,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;
use precision_version_control::VersionControl;
use precision_version_control_gix::GixVersionControl;

use crate::common::{
    TestProject, Workspace, assert_edit, attribution, element, expect_completed, heuristics_first,
    identity, input, name_claim, options, with_opening_memory,
};

fn open_versioned(
    root: &Path,
    store: RedbStore,
    connector: GixVersionControl,
    options: OpenOptions,
    schema: &StoreSchemaVersion,
    format: FormatVersion,
) -> Result<ControlFlow<(), OpenOutcome<RedbStore, GixVersionControl>>, ProjectError> {
    with_opening_memory(options, |options, memory| {
        TestProject::open_on_for_versions()
            .root(root)
            .store(store)
            .version_control(connector)
            .options(options)
            .schema_version(schema)
            .format_version(format)
            .memory(memory)
            .checkpoint(&|| Ok(()))
            .call()
    })
}

#[derive(bon::Builder)]
struct ShippedState {
    claim: Claim,
    entry: JournalEntry,
    manifest: Vec<u8>,
}

#[derive(Clone, Copy)]
enum ShippedLifecycle {
    Materialized,
    PendingMaterialization,
    PendingCheckpoint,
}

fn shipped_manifest(format: &FormatVersion) -> Vec<u8> {
    let manifest = format!(
        "{{\"format\":\"{format}\",\"inputs\":[\"{}\"],\"policy\":{{\"comments\":{{\"combiner\":\"keep_all\",\"ranking\":[]}},\"names\":{{\"combiner\":\"primary_with_aliases\",\"ranking\":[]}},\"overrides\":[]}}}}\n",
        input(),
    ).into_bytes();
    assert_eq!(
        ProjectManifest::parse(&manifest, &ResourceBounds::default())
            .unwrap()
            .to_bytes()
            .unwrap(),
        manifest
    );
    if format == &FormatVersion::new(0, 0, 1) {
        return manifest;
    }
    let selection = SelectedAnalysis::builder()
        .namespace(NamespaceId::new(input()))
        .request(
            AnalysisRequest::builder()
                .input(input())
                .producer(
                    Producer::builder()
                        .name(ProducerName::new("shipped-analysis").unwrap())
                        .version(ProducerVersion::new("1.0.0").unwrap())
                        .build(),
                )
                .additional_entries(vec![])
                .minimum_string_characters(4)
                .build(),
        )
        .selected_by(attribution("cli", "operator"))
        .build();
    ProjectManifest::parse(&manifest, &ResourceBounds::default())
        .unwrap()
        .with_selected_analysis(SelectedAnalysisSet::new(vec![selection]).unwrap())
        .to_bytes()
        .unwrap()
}

fn seed_pending_checkpoint(writer: &mut impl StoreWriter) {
    let intent = CheckpointRecord::builder()
        .number(Sequence::new(1))
        .state(CheckpointState::Intent)
        .range(
            JournalRange::builder()
                .first(Sequence::new(1))
                .last(Sequence::new(1))
                .build(),
        )
        .attribution(attribution("cli", "operator"))
        .build();
    writer
        .put(
            CHECKPOINTS_TABLE,
            &intent.number().key(),
            &encode_record(&intent).unwrap(),
        )
        .unwrap();
}

fn shipped_state(
    workspace: &Workspace,
    lifecycle: ShippedLifecycle,
    format: &FormatVersion,
) -> ShippedState {
    let manifest = shipped_manifest(format);
    let claim = name_claim(1, "shipped", SourceClass::HumanDecision);
    let content = serde_json::to_value(claim.content()).unwrap();
    assert_eq!(
        content
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "attribution",
            "element",
            "evidence",
            "producer",
            "source",
            "value"
        ]
    );
    let file = EntityFile::builder()
        .element(element(1))
        .claims([claim.clone()])
        .build()
        .unwrap();
    let entry = JournalEntry::builder()
        .sequence(Sequence::new(1))
        .attribution(attribution("cli", "operator"))
        .operation(OperationKind::Edit)
        .changes(vec![EntityChange::between(
            &EntityFile::empty(element(1)),
            &file,
        )])
        .build();
    assert!(
        serde_json::to_value(&entry)
            .unwrap()
            .get("conflicts")
            .is_none()
    );
    replace_file(
        &workspace.root().join(ProjectFile::manifest_path()),
        &manifest,
    )
    .unwrap();
    if !matches!(lifecycle, ShippedLifecycle::PendingMaterialization) {
        replace_file(&workspace.file_of(1), &file.to_bytes().unwrap()).unwrap();
    }
    fs::create_dir_all(workspace.root().join(".precision")).unwrap();
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    let mut writer = store.write().unwrap();
    writer.put(STATE_TABLE, SCHEMA_KEY, b"0.0.1").unwrap();
    writer
        .put(
            STATE_TABLE,
            MATERIALIZED_KEY,
            &match lifecycle {
                ShippedLifecycle::PendingMaterialization => Sequence::NONE,
                ShippedLifecycle::Materialized | ShippedLifecycle::PendingCheckpoint => {
                    Sequence::new(1)
                }
            }
            .key(),
        )
        .unwrap();
    writer.put(MANIFEST_TABLE, MANIFEST_KEY, &manifest).unwrap();
    let address = element(1).as_address().unwrap();
    let mut key = address.input().digest().to_vec();
    key.push(1);
    key.extend_from_slice(&1_u64.to_be_bytes());
    writer
        .put(ENTITIES_TABLE, &key, &file.to_bytes().unwrap())
        .unwrap();
    writer
        .put(
            JOURNAL_TABLE,
            &entry.sequence().key(),
            &encode_record(&entry).unwrap(),
        )
        .unwrap();
    if matches!(lifecycle, ShippedLifecycle::PendingCheckpoint) {
        seed_pending_checkpoint(&mut writer);
    }
    writer.commit().unwrap();
    drop(store);
    ShippedState::builder()
        .claim(claim)
        .entry(entry)
        .manifest(manifest)
        .build()
}

/// Turns the closed store of a project opened at the schema 0.0.1 target into the store a 0.0.1 release left: that
/// release wrote no derived tables and no layout records, so those this build wrote for it are removed.
fn as_released_schema_one_store(workspace: &Workspace) {
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    let mut writer = store.write().unwrap();
    DerivedDiscard::purge(&mut writer).unwrap();
    DerivedDiscard::discard_layout_records(&mut writer).unwrap();
    writer.put(STATE_TABLE, SCHEMA_KEY, b"0.0.1").unwrap();
    writer.commit().unwrap();
}

fn open_target(workspace: &Workspace) -> (Box<TestProject>, OpenReport) {
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    Workspace::expect_opened(
        open_versioned(
            workspace.root(),
            store,
            workspace.connector(),
            options(),
            &StoreSchemaVersion::current(),
            FormatVersion::current(),
        )
        .unwrap(),
    )
}

#[test]
fn a_second_shipped_tree_with_the_current_schema_migrates_on_normal_open() {
    let workspace = Workspace::new();
    let shipped = shipped_state(
        &workspace,
        ShippedLifecycle::Materialized,
        &FormatVersion::new(0, 0, 2),
    );
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(
            STATE_TABLE,
            SCHEMA_KEY,
            StoreSchemaVersion::current().to_string().as_bytes(),
        )
        .unwrap();
    writer.commit().unwrap();
    drop(store);

    let original = ProjectManifest::parse(&shipped.manifest, &ResourceBounds::default()).unwrap();
    let (project, report) = workspace.open();
    assert!(report.rejected().is_empty());
    assert_eq!(
        project.manifest().unwrap().format(),
        &FormatVersion::current()
    );
    assert_eq!(
        project.manifest().unwrap().selected_analysis(),
        original.selected_analysis()
    );
    assert_eq!(project.manifest().unwrap().policy(), original.policy());
    assert_eq!(project.manifest().unwrap().inputs(), original.inputs());
    assert_eq!(
        project.journal().entry(Sequence::new(1)).unwrap(),
        Some(shipped.entry)
    );
    let migration = project.journal().entry(Sequence::new(2)).unwrap().unwrap();
    assert_eq!(migration.operation(), OperationKind::FormatMigration);
    assert_eq!(
        migration.manifest().unwrap().before().to_bytes().unwrap(),
        shipped.manifest
    );
    assert_eq!(
        migration.manifest().unwrap().after(),
        &project.manifest().unwrap()
    );
    assert_eq!(
        project.journal().entity(element(1)).unwrap().claims(),
        [shipped.claim]
    );
    drop(project);
    let (project, _) = workspace.open();
    assert_eq!(project.journal().last_sequence().unwrap(), Sequence::new(2));
    assert_eq!(
        project.manifest().unwrap().selected_analysis(),
        original.selected_analysis()
    );
}

#[test]
fn a_second_shipped_manifest_over_the_bound_refuses_without_advancing_state() {
    use precision_project_format::ManifestError;

    let workspace = Workspace::new();
    let shipped = shipped_state(
        &workspace,
        ShippedLifecycle::Materialized,
        &FormatVersion::new(0, 0, 2),
    );
    let size = shipped.manifest.len() as u64;
    assert!(fs::metadata(workspace.file_of(1)).unwrap().len() < size);
    let bounds = ResourceBounds::builder()
        .project_file_size_bytes(size - 1)
        .build();
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    let error = open_versioned(
        workspace.root(),
        store,
        workspace.connector(),
        OpenOptions::builder()
            .identity(identity())
            .bounds(bounds)
            .build(),
        &StoreSchemaVersion::current(),
        FormatVersion::current(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        ProjectError::Journal(JournalError::CorruptManifestIndex {
            source: ManifestError::Bound(_),
        })
    ));
    assert_eq!(
        fs::read(workspace.root().join(ProjectFile::manifest_path())).unwrap(),
        shipped.manifest
    );
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    let reader = store.read().unwrap();
    assert_eq!(
        reader.get(STATE_TABLE, SCHEMA_KEY).unwrap().unwrap(),
        b"0.0.1"
    );
    assert_eq!(
        reader.get(MANIFEST_TABLE, MANIFEST_KEY).unwrap().unwrap(),
        shipped.manifest
    );
    assert_eq!(
        reader
            .get(JOURNAL_TABLE, &Sequence::new(1).key())
            .unwrap()
            .unwrap(),
        encode_record(&shipped.entry).unwrap()
    );
    assert!(
        reader
            .get(JOURNAL_TABLE, &Sequence::new(2).key())
            .unwrap()
            .is_none()
    );
    drop(reader);
    drop(store);
    let (project, _) = workspace.open();
    assert_eq!(
        project.manifest().unwrap().format(),
        &FormatVersion::current()
    );
    assert_eq!(
        project.journal().entity(element(1)).unwrap().claims(),
        [shipped.claim]
    );
}

fn assert_historical_and_current_checkpoint_formats(
    project: &TestProject,
    workspace: &Workspace,
    format: &FormatVersion,
) {
    let checkpoints = project
        .checkpoint_all(CheckpointReason::ExplicitSave)
        .unwrap()
        .into_recorded();
    assert_eq!(checkpoints.len(), 2);
    let first = &checkpoints[0];
    let first_message =
        workspace.git_output(&["show", "-s", "--format=%B", first.commit().as_str()]);
    assert!(
        first_message
            .lines()
            .any(|line| line == format!("Precision-Format: {format}"))
    );
    assert!(
        workspace
            .trailers_of_last_commit()
            .contains(&format!("Precision-Format: {}", FormatVersion::current()))
    );
}

#[test]
fn shipped_semantics_history_and_checkpoint_formats_survive_forward_public_opening() {
    for format in [
        FormatVersion::new(0, 0, 1),
        FormatVersion::new(0, 0, 2),
        FormatVersion::new(0, 0, 3),
    ] {
        let workspace = Workspace::new();
        let shipped = shipped_state(&workspace, ShippedLifecycle::Materialized, &format);
        let old_entry_bytes = encode_record(&shipped.entry).unwrap();
        let (project, report) = open_target(&workspace);
        assert!(report.rejected().is_empty());
        assert_eq!(
            project.manifest().unwrap().format(),
            &FormatVersion::current()
        );
        assert_eq!(project.manifest().unwrap().inputs(), [input()]);
        assert_eq!(
            project.journal().entity(element(1)).unwrap().claims(),
            std::slice::from_ref(&shipped.claim)
        );
        assert_eq!(
            encode_record(&project.journal().entry(Sequence::new(1)).unwrap().unwrap()).unwrap(),
            old_entry_bytes
        );
        assert_eq!(
            project.journal().tree_through(Sequence::new(1)).unwrap()[&ProjectFile::Manifest],
            shipped.manifest
        );
        let migration = project.journal().entry(Sequence::new(2)).unwrap().unwrap();
        assert_eq!(migration.operation(), OperationKind::FormatMigration);
        assert_eq!(
            migration.manifest().unwrap().before().to_bytes().unwrap(),
            shipped.manifest
        );
        assert_eq!(
            migration.manifest().unwrap().before().policy(),
            migration.manifest().unwrap().after().policy()
        );
        let source_manifest =
            ProjectManifest::parse(&shipped.manifest, &ResourceBounds::default()).unwrap();
        assert_eq!(
            project.manifest().unwrap().selected_analysis(),
            source_manifest.selected_analysis()
        );
        assert_eq!(
            migration.manifest().unwrap().after().selected_analysis(),
            source_manifest.selected_analysis()
        );
        assert_eq!(
            migration.manifest().unwrap().after().inputs(),
            source_manifest.inputs()
        );
        assert_historical_and_current_checkpoint_formats(&project, &workspace, &format);
        drop(project);
        let (project, _) = open_target(&workspace);
        assert_eq!(project.journal().last_sequence().unwrap(), Sequence::new(2));
        let undo = expect_completed(
            project
                .revert(Sequence::new(1), attribution("cli", "operator"))
                .unwrap(),
        )
        .sequence()
        .unwrap();
        assert!(project.journal().entity(element(1)).unwrap().is_empty());
        expect_completed(
            project
                .revert(undo, attribution("cli", "operator"))
                .unwrap(),
        );
        assert_eq!(
            project.journal().entity(element(1)).unwrap().claims(),
            [shipped.claim]
        );
        let further = name_claim(2, "further", SourceClass::HumanDecision);
        expect_completed(
            project
                .append(attribution("cli", "operator"), vec![assert_edit(&further)])
                .unwrap(),
        );
        assert_eq!(
            project.journal().entity(element(2)).unwrap().claims(),
            [further]
        );
        drop(project);
        let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
        assert_eq!(
            store
                .read()
                .unwrap()
                .get(STATE_TABLE, SCHEMA_KEY)
                .unwrap()
                .unwrap(),
            StoreSchemaVersion::current().to_string().as_bytes()
        );
    }
}

#[test]
fn pending_shipped_materialization_and_checkpoint_intents_recover_before_migration() {
    for format in [FormatVersion::new(0, 0, 1), FormatVersion::new(0, 0, 2)] {
        for lifecycle in [
            ShippedLifecycle::Materialized,
            ShippedLifecycle::PendingCheckpoint,
            ShippedLifecycle::PendingMaterialization,
        ] {
            let workspace = Workspace::new();
            let shipped = shipped_state(&workspace, lifecycle, &format);
            let (project, report) = open_target(&workspace);
            match lifecycle {
                ShippedLifecycle::PendingMaterialization => {
                    assert_eq!(report.recovery().replayed(), [Sequence::new(1)]);
                }
                ShippedLifecycle::PendingCheckpoint => assert_eq!(
                    report.checkpoint(),
                    &CheckpointRecovery::Abandoned {
                        number: Sequence::new(1)
                    }
                ),
                ShippedLifecycle::Materialized => {
                    assert_eq!(report.recovery().replayed(), [] as [Sequence; 0]);
                }
            }
            assert_eq!(project.journal().pending_checkpoint().unwrap(), None);
            assert_eq!(
                project.journal().entity(element(1)).unwrap().claims(),
                [shipped.claim]
            );
            assert_eq!(
                project.journal().materialized_through().unwrap(),
                Sequence::new(2)
            );
            assert_eq!(
                fs::read(workspace.file_of(1)).unwrap(),
                project
                    .journal()
                    .entity(element(1))
                    .unwrap()
                    .to_bytes()
                    .unwrap()
            );
            drop(project);
            assert_eq!(
                open_target(&workspace).0.journal().last_sequence().unwrap(),
                Sequence::new(2)
            );
        }
    }
}

#[test]
fn interrupted_forward_materialization_is_idempotently_recovered() {
    for format in [FormatVersion::new(0, 0, 1), FormatVersion::new(0, 0, 2)] {
        let workspace = Workspace::new();
        let shipped = shipped_state(&workspace, ShippedLifecycle::Materialized, &format);
        let hook = Arc::new(CutAt::new(
            named_cut_point("journal-committed-before-materialization").unwrap(),
        ));
        let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
        let refused = open_versioned(
            workspace.root(),
            store,
            workspace.connector(),
            OpenOptions::builder()
                .identity(identity())
                .cut_hook(hook.clone())
                .build(),
            &StoreSchemaVersion::current(),
            FormatVersion::current(),
        );
        assert!(matches!(refused, Err(ProjectError::Journal(_))));
        assert_eq!(hook.hits(), 1);
        assert_eq!(
            fs::read(workspace.root().join(ProjectFile::manifest_path())).unwrap(),
            shipped.manifest
        );
        let (project, report) = open_target(&workspace);
        assert_eq!(report.recovery().replayed(), [Sequence::new(2)]);
        assert_eq!(project.journal().last_sequence().unwrap(), Sequence::new(2));
        assert_eq!(
            project.manifest().unwrap().format(),
            &FormatVersion::current()
        );
        assert_eq!(
            project.journal().entity(element(1)).unwrap().claims(),
            [shipped.claim]
        );
    }
}

#[test]
fn a_pending_shipped_checkpoint_completes_before_forward_publication() {
    for format in [FormatVersion::new(0, 0, 1), FormatVersion::new(0, 0, 2)] {
        for point in [
            "checkpoint-flushed-before-record",
            "checkpoint-ref-moved-before-flush",
        ] {
            let workspace = Workspace::new();
            let shipped = shipped_state(&workspace, ShippedLifecycle::Materialized, &format);
            let hook = Arc::new(CutAt::new(named_cut_point(point).unwrap()));
            let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
            let (project, _) = Workspace::expect_opened(
                open_versioned(
                    workspace.root(),
                    store,
                    workspace.connector().with_cut_hook(hook.clone()),
                    options(),
                    &StoreSchemaVersion::parse("0.0.1").unwrap(),
                    format.clone(),
                )
                .unwrap(),
            );
            let project = (*project).with_cut_hook(hook.clone());
            project
                .checkpoint(CheckpointReason::ExplicitSave)
                .unwrap_err();
            assert_eq!(hook.hits(), 1, "{point}");
            let tip = project.version_control().tip().unwrap().unwrap();
            drop(project);
            as_released_schema_one_store(&workspace);
            let (project, report) = open_target(&workspace);
            let CheckpointRecovery::Completed { number, commit } = report.checkpoint() else {
                panic!(
                    "the pending shipped checkpoint must complete: {:?}",
                    report.checkpoint()
                );
            };
            assert_eq!(*number, Sequence::new(1));
            assert_eq!(commit.as_str(), tip.as_str());
            assert_eq!(
                project.journal().checkpointed_through().unwrap(),
                Sequence::new(1)
            );
            assert_eq!(project.journal().last_sequence().unwrap(), Sequence::new(2));
            assert_eq!(
                project.journal().entity(element(1)).unwrap().claims(),
                [shipped.claim]
            );
            let message = workspace.git_output(&["show", "-s", "--format=%B", commit.as_str()]);
            assert!(
                message
                    .lines()
                    .any(|line| line == format!("Precision-Format: {format}"))
            );
            let recorded = project
                .checkpoint_all(CheckpointReason::ExplicitSave)
                .unwrap()
                .into_recorded();
            assert_eq!(recorded.len(), 1);
            assert_eq!(
                (
                    recorded[0].range().first().get(),
                    recorded[0].range().last().get()
                ),
                (2, 2)
            );
            workspace.assert_sound_and_clean();
        }
    }
}

#[test]
fn historical_manifest_inverse_normalizes_only_the_qualified_format() {
    for format in [FormatVersion::new(0, 0, 1), FormatVersion::new(0, 0, 2)] {
        let workspace = Workspace::new();
        shipped_state(&workspace, ShippedLifecycle::Materialized, &format);
        let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
        let (project, _) = Workspace::expect_opened(
            open_versioned(
                workspace.root(),
                store,
                workspace.connector(),
                options(),
                &StoreSchemaVersion::parse("0.0.1").unwrap(),
                format.clone(),
            )
            .unwrap(),
        );
        let before = project.manifest().unwrap();
        let policy_edit = expect_completed(
            project
                .set_policy(heuristics_first(), attribution("cli", "operator"))
                .unwrap(),
        )
        .sequence()
        .unwrap();
        let original = project.journal().entry(policy_edit).unwrap().unwrap();
        let retained = encode_record(&original).unwrap();
        drop(project);
        as_released_schema_one_store(&workspace);
        let (project, _) = open_target(&workspace);
        let undo = expect_completed(
            project
                .revert(policy_edit, attribution("cli", "operator"))
                .unwrap(),
        )
        .sequence()
        .unwrap();
        assert_eq!(project.manifest().unwrap().policy(), before.policy());
        assert_eq!(
            project.manifest().unwrap().format(),
            &FormatVersion::current()
        );
        expect_completed(
            project
                .revert(undo, attribution("cli", "operator"))
                .unwrap(),
        );
        assert_eq!(project.manifest().unwrap().policy(), &heuristics_first());
        expect_completed(
            project
                .set_policy(before.policy().clone(), attribution("cli", "operator"))
                .unwrap(),
        );
        let through = project.journal().last_sequence().unwrap();
        assert!(matches!(
            project.revert(policy_edit, attribution("cli", "operator")),
            Err(ProjectError::Journal(JournalError::RevertConflict {
                file: ProjectFile::Manifest,
                ..
            }))
        ));
        assert_eq!(project.journal().last_sequence().unwrap(), through);
        assert_eq!(
            encode_record(&project.journal().entry(policy_edit).unwrap().unwrap()).unwrap(),
            retained
        );
    }
}

#[test]
fn refused_indexed_manifest_representations_preserve_shipped_state() {
    use precision_project_format::{FormatError, ManifestError};

    #[derive(Clone, Copy)]
    enum RefusedRepresentation {
        UnsupportedOlder,
        Newer,
        Malformed,
    }
    for format in [FormatVersion::new(0, 0, 1), FormatVersion::new(0, 0, 2)] {
        for (representation, marker) in [
            (RefusedRepresentation::UnsupportedOlder, "0.0.0"),
            (RefusedRepresentation::Newer, "9.0.0"),
            (RefusedRepresentation::Malformed, "malformed"),
        ] {
            let workspace = Workspace::new();
            let shipped = shipped_state(&workspace, ShippedLifecycle::Materialized, &format);
            let original = String::from_utf8(shipped.manifest.clone()).unwrap();
            let refused = original
                .replacen(
                    &format!("\"format\":\"{format}\""),
                    &format!("\"format\":\"{marker}\""),
                    1,
                )
                .into_bytes();
            replace_file(
                &workspace.root().join(ProjectFile::manifest_path()),
                &refused,
            )
            .unwrap();
            let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
            let mut writer = store.write().unwrap();
            writer.put(MANIFEST_TABLE, MANIFEST_KEY, &refused).unwrap();
            writer.commit().unwrap();
            let error = open_versioned(
                workspace.root(),
                store,
                workspace.connector(),
                options(),
                &StoreSchemaVersion::current(),
                FormatVersion::current(),
            )
            .unwrap_err();
            let ProjectError::Journal(JournalError::CorruptManifestIndex { source }) = error else {
                panic!("the indexed representation must be refused: {error:?}");
            };
            match representation {
                RefusedRepresentation::UnsupportedOlder => assert!(matches!(
                    source,
                    ManifestError::Format(FormatError::UpgradeUnavailable { .. })
                )),
                RefusedRepresentation::Newer => assert!(matches!(
                    source,
                    ManifestError::Format(FormatError::Newer { .. })
                )),
                RefusedRepresentation::Malformed => {
                    assert!(matches!(source, ManifestError::UnreadableFormat(_)));
                }
            }
            assert_eq!(
                fs::read(workspace.root().join(ProjectFile::manifest_path())).unwrap(),
                refused
            );
            let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
            let reader = store.read().unwrap();
            assert_eq!(
                reader.get(STATE_TABLE, SCHEMA_KEY).unwrap().unwrap(),
                b"0.0.1"
            );
            assert_eq!(
                reader
                    .get(JOURNAL_TABLE, &Sequence::new(1).key())
                    .unwrap()
                    .unwrap(),
                encode_record(&shipped.entry).unwrap()
            );
            assert!(
                reader
                    .get(JOURNAL_TABLE, &Sequence::new(2).key())
                    .unwrap()
                    .is_none()
            );
        }
    }
}
