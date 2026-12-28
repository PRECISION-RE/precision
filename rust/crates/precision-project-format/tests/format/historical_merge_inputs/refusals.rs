use std::error::Error;
use std::ops::ControlFlow;

use precision_project_format::{HistoricalMergeError, HistoricalMergeInputs};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::{
    Capability, DisabledVersionControl, RevisionId, VersionControl, VersionControlError,
};

use crate::common::path_of;
use crate::history_fixture::{GraphRepository, HistoryProbe, entity};

#[test]
fn metadata_failures_and_wrong_returned_identities_never_become_loaded_inputs() {
    let revision = RevisionId::new("a".repeat(40)).unwrap();
    let error = HistoricalMergeInputs::load(&DisabledVersionControl, &revision).unwrap_err();
    assert!(error.source().unwrap().is::<VersionControlError>());
    assert!(
        matches!(error, HistoricalMergeError::Metadata { revision: found, source } if found == revision && matches!(source.as_ref(), VersionControlError::Unsupported { capability: Capability::MergeEvaluation }))
    );
    let repository = GraphRepository::new();
    let root = repository.commit(&[], &[], 1_700_000_000);
    let metadata = repository.metadata(&root);
    let probe = HistoryProbe::builder()
        .inner(&repository.connector)
        .metadata(metadata)
        .build();
    assert!(
        matches!(HistoricalMergeInputs::load(&probe, &revision), Err(HistoricalMergeError::MetadataRevision { requested, found }) if requested == revision && found == root)
    );
    assert_eq!(probe.walks(), Vec::<RevisionId>::new());
    assert_eq!(probe.read_count(), 0);
    assert!(
        matches!(HistoricalMergeInputs::load(&repository.connector, &root), Err(HistoricalMergeError::NotMerge { revision: found, parents: 0 }) if found == root)
    );
    assert!(
        matches!(HistoricalMergeInputs::load(&repository.connector, &revision), Err(HistoricalMergeError::Metadata { revision: found, .. }) if found == revision)
    );
}

#[test]
fn partial_tree_walks_never_return_a_complete_domain_even_after_the_final_entry() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let root = repository.commit(&[], &[(&path, &bytes)], 1_700_000_000);
    let left = repository.commit(
        std::slice::from_ref(&root),
        &[(&path, &bytes)],
        1_700_000_010,
    );
    let right = repository.commit(
        std::slice::from_ref(&root),
        &[(&path, &bytes)],
        1_700_000_020,
    );
    let merge = repository.commit(
        &[left.clone(), right.clone()],
        &[(&path, &bytes)],
        1_700_000_030,
    );
    for revision in [root, left, right, merge.clone()] {
        let probe = HistoryProbe::builder()
            .inner(&repository.connector)
            .partial_at(revision.clone())
            .build();
        assert!(
            matches!(HistoricalMergeInputs::load(&probe, &merge), Err(HistoricalMergeError::IncompleteTree { revision: found }) if found == revision)
        );
        assert_eq!(probe.read_count(), 0);
    }
}

#[test]
fn unknown_canonical_families_are_refused_at_the_actual_historical_revision() {
    let repository = GraphRepository::new();
    let unknown = "precision/unknown.jsonl";
    let root = repository.commit(&[], &[(unknown, b"not a canonical family")], 1_700_000_000);
    let left = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let right = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_020);
    let merge = repository.commit(&[left, right], &[], 1_700_000_030);
    let error = HistoricalMergeInputs::load(&repository.connector, &merge).unwrap_err();
    assert!(error.source().is_some());
    assert!(
        matches!(error, HistoricalMergeError::TreePath { revision, path, .. } if revision == root && path == unknown)
    );
}

#[test]
fn missing_trees_keep_the_exact_real_revision_and_original_connector_error() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let root = repository.commit(&[], &[(&path, &bytes)], 1_700_000_000);
    let left = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let right = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_020);
    let merge = repository.commit(&[left, right], &[], 1_700_000_030);
    let walk = repository
        .connector
        .walk_project_tree(&root, &mut |_| ControlFlow::Continue(()))
        .unwrap();
    repository.remove_object(walk.root().unwrap());
    let error = HistoricalMergeInputs::load(&repository.connector, &merge).unwrap_err();
    assert!(error.source().unwrap().is::<VersionControlError>());
    assert!(matches!(error, HistoricalMergeError::TreeWalk { revision, .. } if revision == root));
}

#[test]
fn descriptor_loading_does_not_read_blobs_and_missing_content_never_becomes_absence() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let root = repository.commit(&[], &[], 1_700_000_000);
    let left = repository.commit(
        std::slice::from_ref(&root),
        &[(&path, &bytes)],
        1_700_000_010,
    );
    let right = repository.commit(&[root], &[], 1_700_000_020);
    let merge = repository.commit(&[left.clone(), right], &[], 1_700_000_030);
    let mut blob = None;
    repository
        .connector
        .walk_project_tree(&left, &mut |entry| {
            blob = Some(entry.blob().clone());
            ControlFlow::Continue(())
        })
        .unwrap();
    repository.remove_object(&blob.unwrap());
    let probe = HistoryProbe::builder().inner(&repository.connector).build();
    let inputs = HistoricalMergeInputs::load(&probe, &merge).unwrap();
    assert_eq!(probe.read_count(), 0);
    let error = inputs
        .read_file(&probe, &path, &ResourceBounds::default())
        .unwrap_err();
    assert!(error.source().unwrap().is::<VersionControlError>());
    assert!(
        matches!(error, HistoricalMergeError::FileRead { revision, path: found, .. } if revision == left && found == path)
    );
}

#[test]
fn original_parent_and_committed_content_keep_their_exact_byte_admission() {
    for committed_large in [false, true] {
        let repository = GraphRepository::new();
        let path = path_of(0x1000);
        let bytes = entity(&[0]);
        let root = repository.commit(&[], &[], 1_700_000_000);
        let parent_files = if committed_large {
            vec![]
        } else {
            vec![(path.as_str(), bytes.as_slice())]
        };
        let left = repository.commit(std::slice::from_ref(&root), &parent_files, 1_700_000_010);
        let right = repository.commit(&[root], &[], 1_700_000_020);
        let committed = if committed_large {
            bytes.as_slice()
        } else {
            b""
        };
        let committed_files = if committed_large {
            vec![(path.as_str(), committed)]
        } else {
            vec![]
        };
        let merge = repository.commit(&[left.clone(), right], &committed_files, 1_700_000_030);
        let inputs = HistoricalMergeInputs::load(&repository.connector, &merge).unwrap();
        let exact = u64::try_from(bytes.len()).unwrap();
        let bounds = ResourceBounds::builder()
            .project_file_size_bytes(exact - 1)
            .build();
        let error = inputs
            .read_file(&repository.connector, &path, &bounds)
            .unwrap_err();
        let refused_revision = if committed_large { &merge } else { &left };
        assert!(
            matches!(error, HistoricalMergeError::FileRead { revision, path: found, source } if &revision == refused_revision && found == path && matches!(source.as_ref(), VersionControlError::HistoricalFileTooLarge { actual_bytes, limit_bytes, .. } if *actual_bytes == exact && *limit_bytes == exact - 1))
        );
        let bounds = ResourceBounds::builder()
            .project_file_size_bytes(exact)
            .build();
        let versions = inputs
            .read_file(&repository.connector, &path, &bounds)
            .unwrap();
        assert_eq!(
            versions.parents(),
            [
                if committed_large {
                    Vec::new()
                } else {
                    bytes.clone()
                },
                Vec::new()
            ]
        );
        assert_eq!(versions.committed(), committed);
    }
}

#[test]
fn unobserved_and_invalid_paths_are_refused_before_any_content_read() {
    let repository = GraphRepository::new();
    let root = repository.commit(&[], &[], 1_700_000_000);
    let left = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let right = repository.commit(&[root], &[], 1_700_000_020);
    let merge = repository.commit(&[left, right], &[], 1_700_000_030);
    let probe = HistoryProbe::builder().inner(&repository.connector).build();
    let inputs = HistoricalMergeInputs::load(&probe, &merge).unwrap();
    assert_eq!(inputs.files().count(), 0);
    assert!(
        inputs
            .parent_trees()
            .iter()
            .all(|walk| walk.root().is_none())
    );
    assert!(inputs.committed_tree().root().is_none());
    let bounds = ResourceBounds::default();
    let path = path_of(0x1000);
    assert!(
        matches!(inputs.read_file(&probe, &path, &bounds), Err(HistoricalMergeError::UnobservedPath { path: found }) if found == path)
    );
    assert!(matches!(
        inputs.read_file(&probe, "../outside", &bounds),
        Err(HistoricalMergeError::Path { .. })
    ));
    assert_eq!(probe.read_count(), 0);
}
