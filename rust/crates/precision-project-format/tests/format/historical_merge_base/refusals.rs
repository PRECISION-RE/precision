use std::error::Error;

use precision_project_format::{HistoricalMergeBase, HistoricalMergeError, MergeError, MergeSide};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::{
    Capability, DisabledVersionControl, RevisionId, VersionControlError,
};

use crate::common::path_of;
use crate::history_fixture::{GraphRepository, entity, merge_above};

#[test]
fn non_merge_metadata_is_refused_before_graph_evaluation() {
    let repository = GraphRepository::new();
    let root = repository.commit(&[], &[], 1_700_000_000);
    let child = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    for (revision, count) in [(&root, 0), (&child, 1)] {
        assert!(
            matches!(HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(revision)), Err(HistoricalMergeError::NotMerge { revision: found, parents }) if found == *revision && parents == count)
        );
    }
}

#[test]
fn disabled_pairwise_and_octopus_queries_keep_the_original_capability_refusal() {
    let repository = GraphRepository::new();
    let root = repository.commit(&[], &[], 1_700_000_000);
    let parents: Vec<_> = (0..3)
        .map(|index| repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010 + index))
        .collect();
    for count in [2, 3] {
        let merge = repository.commit(&parents[..count], &[], 1_700_000_020);
        let error =
            HistoricalMergeBase::for_commit(&DisabledVersionControl, &repository.metadata(&merge))
                .unwrap_err();
        assert!(error.source().is_some());
        let source = match error {
            HistoricalMergeError::PairwiseBase { source, .. } => {
                assert_eq!(count, 2);
                source
            }
            HistoricalMergeError::OctopusBase { source, .. } => {
                assert_eq!(count, 3);
                source
            }
            error => panic!("unexpected refusal: {error:?}"),
        };
        assert!(matches!(
            source.as_ref(),
            VersionControlError::Unsupported {
                capability: Capability::MergeEvaluation
            }
        ));
    }
}

#[test]
fn empty_ancestry_cannot_bypass_canonical_path_validation() {
    let repository = GraphRepository::new();
    let first = repository.commit(&[], &[], 1_700_000_000);
    let second = repository.commit(&[], &[], 1_700_000_010);
    let merge = repository.commit(&[first, second], &[], 1_700_000_020);
    let plan = HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(&merge))
        .unwrap();
    for path in ["outside", "precision/random", "precision/../project.json"] {
        let error = plan
            .read_file(&repository.connector, path, &ResourceBounds::default())
            .unwrap_err();
        assert!(error.source().is_some());
        assert!(matches!(error, HistoricalMergeError::Path { path: found, .. } if found == path));
    }
}

#[test]
fn real_ancestor_size_refusal_preserves_exact_revision_path_and_underlying_error() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let root = repository.commit(&[], &[(&path, &bytes)], 1_700_000_000);
    let first = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let second = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_020);
    let merge = repository.commit(&[first, second], &[], 1_700_000_030);
    let plan = HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(&merge))
        .unwrap();
    let size = bytes.len() as u64;
    let bounds = ResourceBounds::builder()
        .project_file_size_bytes(size - 1)
        .build();
    let error = plan
        .read_file(&repository.connector, &path, &bounds)
        .unwrap_err();
    assert!(error.source().unwrap().is::<VersionControlError>());
    assert!(
        matches!(error, HistoricalMergeError::FileRead { revision, path: found, source } if revision == root && found == path && matches!(source.as_ref(), VersionControlError::HistoricalFileTooLarge { actual_bytes, limit_bytes, .. } if *actual_bytes == size && *limit_bytes == size - 1))
    );
    let exact = ResourceBounds::builder()
        .project_file_size_bytes(size)
        .build();
    assert_eq!(
        plan.read_file(&repository.connector, &path, &exact)
            .unwrap(),
        bytes
    );
}

#[test]
fn a_malformed_virtual_parent_retains_its_actual_identity_and_original_semantic_cause() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let root = repository.commit(&[], &[(&path, &bytes)], 1_700_000_000);
    let valid = repository.commit(
        std::slice::from_ref(&root),
        &[(&path, &bytes)],
        1_700_000_010,
    );
    let refused = repository.commit(&[root], &[(&path, b"malformed entity\n")], 1_700_000_020);
    let merge = merge_above(&repository, &[valid, refused.clone()], &[], 1_700_000_030);
    let plan = HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(&merge))
        .unwrap();
    let error = plan
        .read_file(&repository.connector, &path, &ResourceBounds::default())
        .unwrap_err();
    assert!(error.source().unwrap().is::<MergeError>());
    if let HistoricalMergeError::VirtualMerge {
        parents,
        path: found,
        source,
    } = error
    {
        let position = parents
            .iter()
            .position(|revision| revision == &refused)
            .unwrap();
        assert_eq!(found, path);
        assert!(
            matches!(source.as_ref(), MergeError::Entity { side: MergeSide::Parent { index }, .. } if *index == position)
        );
        assert!(source.as_ref().source().is_some());
    } else {
        panic!("wrong failure stage");
    }
}

#[test]
fn complete_virtual_output_is_admitted_after_all_real_parent_versions() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let root = repository.commit(&[], &[], 1_700_000_000);
    let left_bytes = entity(&[0]);
    let right_bytes = entity(&[1]);
    let left = repository.commit(
        std::slice::from_ref(&root),
        &[(&path, &left_bytes)],
        1_700_000_010,
    );
    let right = repository.commit(&[root], &[(&path, &right_bytes)], 1_700_000_020);
    let merge = merge_above(&repository, &[left, right], &[], 1_700_000_030);
    let plan = HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(&merge))
        .unwrap();
    let size = left_bytes.len().max(right_bytes.len()) as u64;
    let bounds = ResourceBounds::builder()
        .project_file_size_bytes(size)
        .build();
    let error = plan
        .read_file(&repository.connector, &path, &bounds)
        .unwrap_err();
    assert!(
        matches!(error, HistoricalMergeError::VirtualMerge { source, .. } if matches!(source.as_ref(), MergeError::WriteEntity(_)))
    );
    let expected = entity(&[0, 1]);
    let exact = ResourceBounds::builder()
        .project_file_size_bytes(expected.len() as u64)
        .build();
    assert_eq!(
        plan.read_file(&repository.connector, &path, &exact)
            .unwrap(),
        expected
    );
}

#[test]
fn a_missing_real_blob_never_becomes_absent_ancestor_content() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let root = repository.commit(&[], &[(&path, &bytes)], 1_700_000_000);
    let first = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let second = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_020);
    let merge = repository.commit(&[first, second], &[], 1_700_000_030);
    let plan = HistoricalMergeBase::for_commit(&repository.connector, &repository.metadata(&merge))
        .unwrap();
    let blob = RevisionId::new(repository.git(&["rev-parse", &format!("{root}:{path}")])).unwrap();
    repository.remove_object(&blob);
    let error = plan
        .read_file(&repository.connector, &path, &ResourceBounds::default())
        .unwrap_err();
    assert!(error.source().unwrap().is::<VersionControlError>());
    assert!(
        matches!(error, HistoricalMergeError::FileRead { revision, path: found, source } if revision == root && found == path && source.as_ref().source().is_some())
    );
}

#[test]
fn a_missing_graph_parent_never_becomes_unrelated_history() {
    let repository = GraphRepository::new();
    let root = repository.commit(&[], &[], 1_700_000_000);
    let first = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let second = repository.commit(&[root], &[], 1_700_000_020);
    let merge = repository.commit(&[first.clone(), second.clone()], &[], 1_700_000_030);
    let metadata = repository.metadata(&merge);
    repository.remove_object(&first);
    let error = HistoricalMergeBase::for_commit(&repository.connector, &metadata).unwrap_err();
    assert!(error.source().unwrap().is::<VersionControlError>());
    assert!(
        matches!(error, HistoricalMergeError::PairwiseBase { first: left, second: right, source } if ((left == first && right == second) || (left == second && right == first)) && source.as_ref().source().is_some())
    );
}
