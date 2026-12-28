//! A rebuild that changes only the realisation of its providers keeps the selected namespace.

use super::super::support::open;
use crate::support::human;
use crate::support::{TestOperations, Workspace};
use precision_claims::NamespaceId;
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_journal::Sequence;
use precision_loader_object::ObjectLoader;
use precision_operations::{ANALYSIS_SEMANTICS_VERSION, AnalysisParts};
use precision_project_format::constants::{MANIFEST_FILE_NAME, PROJECT_DIRECTORY};
use precision_project_format::{FormatVersion, ManifestMerge, ProjectManifest};
use precision_reproducibility::ArtifactIdentity;
use precision_resource_bounds::ResourceBounds;
use std::sync::Arc;

fn declaring_parts(realisation: &str) -> AnalysisParts {
    let artifact = ArtifactIdentity::new(realisation).unwrap();
    AnalysisParts::builder()
        .loader(Arc::new(
            ObjectLoader::attested_declaring(artifact.clone(), Some(ANALYSIS_SEMANTICS_VERSION))
                .unwrap(),
        ))
        .primary_decoder(Arc::new(
            IcedDecoder::attested_declaring(artifact.clone(), Some(ANALYSIS_SEMANTICS_VERSION))
                .unwrap(),
        ))
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .native_analysis_artifact(artifact)
        .build()
}

fn selected_project(workspace: &Workspace) -> (TestOperations, NamespaceId) {
    let who = human("realisation", "alice");
    let operations = open(
        workspace,
        declaring_parts("trusted-complete-realisation-a"),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("realisation.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading completed")
        .image()
        .identity();
    let produced = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native analysis completed");
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("arbitration snapshot completed");
    operations
        .select_native_analysis(input, &[], 4, before.revision(), &who)
        .unwrap()
        .continue_value()
        .expect("native selection completed");
    (operations, produced.namespace)
}

#[test]
fn a_realisation_only_rebuild_keeps_the_namespace_and_writes_no_journal_entry() {
    let workspace = Workspace::new();
    let (operations, namespace) = selected_project(&workspace);
    let sequence = operations.project().journal().last_sequence().unwrap();
    operations.end_session().unwrap();
    drop(operations);

    let rebuilt = open(
        &workspace,
        declaring_parts("trusted-complete-realisation-b"),
        ResourceBounds::default(),
    );
    rebuilt
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recomputation completed");
    assert_eq!(
        rebuilt.project().journal().last_sequence().unwrap(),
        sequence
    );
    assert!(
        crate::support::complete_status(&rebuilt)
            .unwrap()
            .catalog
            .namespaces
            .contains_key(&namespace)
    );
    assert_eq!(
        crate::support::complete_status(&rebuilt)
            .unwrap()
            .catalog
            .namespaces[&namespace]
            .state(),
        &precision_journal::NamespaceState::Current,
        "a realisation-only rebuild must not ask for confirmation"
    );
}

fn saved_manifest(workspace: &Workspace) -> ProjectManifest {
    let path = workspace
        .root()
        .join(PROJECT_DIRECTORY)
        .join(MANIFEST_FILE_NAME);
    let bytes = std::fs::read(path).unwrap();
    ProjectManifest::parse_for_version(
        &bytes,
        &ResourceBounds::default(),
        &FormatVersion::current(),
    )
    .unwrap()
}

fn closed_selection(workspace: &Workspace) -> (ProjectManifest, Sequence) {
    let (operations, namespace) = selected_project(workspace);
    let sequence = operations.project().journal().last_sequence().unwrap();
    operations.end_session().unwrap();
    drop(operations);
    let manifest = saved_manifest(workspace);
    assert_eq!(manifest.selected_analysis().len(), 1);
    assert_eq!(manifest.selected_analysis()[0].namespace, namespace);
    (manifest, sequence)
}

/// A pull of an unchanged manifest is a no-op on disk. Check the incoming manifest before every open.
fn open_after_merge(
    workspace: &Workspace,
    realisation: &str,
    pulled: &ProjectManifest,
    sequence: Sequence,
) -> ProjectManifest {
    assert_eq!(&saved_manifest(workspace), pulled);
    let operations = open(
        workspace,
        declaring_parts(realisation),
        ResourceBounds::default(),
    );
    operations
        .recompute_selected()
        .unwrap()
        .continue_value()
        .unwrap();
    let status = crate::support::complete_status(&operations).unwrap();
    let namespace = pulled.selected_analysis()[0].namespace;
    assert_eq!(
        status.catalog.namespaces[&namespace].state(),
        &precision_journal::NamespaceState::Current
    );
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
    operations.end_session().unwrap();
    drop(operations);
    saved_manifest(workspace)
}

#[test]
fn two_rounds_on_distinct_builds_keep_one_selected_record_in_both_merge_orders() {
    let left = Workspace::new();
    let right = Workspace::new();
    let (base, left_sequence) = closed_selection(&left);
    let (other, right_sequence) = closed_selection(&right);
    assert_eq!(base, other);
    let mut pulled = base.clone();
    for _ in 0..2 {
        let ours = open_after_merge(&left, "machine-left", &pulled, left_sequence);
        let theirs = open_after_merge(&right, "machine-right", &pulled, right_sequence);
        let merge = |first, second| {
            let result =
                ManifestMerge::merge(Some(&pulled), first, second, &ResourceBounds::default())
                    .unwrap();
            assert_eq!(result.conflicts(), []);
            result.merged().clone()
        };
        let merged = merge(&ours, &theirs);
        assert_eq!(merged, merge(&theirs, &ours));
        assert_eq!(merged.selected_analysis(), base.selected_analysis());
        assert_eq!(merged, base);
        pulled = merged;
    }
}
