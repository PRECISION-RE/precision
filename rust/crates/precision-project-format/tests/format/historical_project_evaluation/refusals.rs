use std::error::Error;
use std::ops::ControlFlow;

use precision_project_format::{
    HistoricalMergeError, HistoricalMergeInputs, HistoricalProjectEvaluation, MergeError, MergeSide,
};
use precision_resource_bounds::{ResourceBoundError, ResourceBounds};
use precision_version_control::{
    DisabledVersionControl, RevisionId, VersionControl, VersionControlError,
};

use super::common::{PRODUCT_VERSION, evaluate, project_commit};
use crate::common::path_of;
use crate::history_fixture::{GraphRepository, canonical_families, entity};

fn side_of(error: &MergeError) -> MergeSide {
    match error {
        MergeError::Entity { side, .. }
        | MergeError::Manifest { side, .. }
        | MergeError::Conflict { side, .. }
        | MergeError::MergeReview { side, .. } => *side,
        other => panic!("expected a canonical side refusal, got {other:?}"),
    }
}

#[test]
fn malformed_versions_of_every_family_refuse_the_entire_project_with_exact_original_side() {
    for (path, valid) in canonical_families() {
        for (bad_index, expected) in [
            (0, MergeSide::Base),
            (1, MergeSide::Parent { index: 0 }),
            (2, MergeSide::Parent { index: 1 }),
            (3, MergeSide::Committed),
        ] {
            let repository = GraphRepository::new();
            let bytes: Vec<_> = (0..4)
                .map(|index| {
                    if index == bad_index {
                        b"malformed\n".as_slice()
                    } else {
                        valid.as_slice()
                    }
                })
                .collect();
            let root = project_commit(&repository, &[], &[(&path, bytes[0])], 1_700_000_000);
            let left = project_commit(
                &repository,
                std::slice::from_ref(&root),
                &[(&path, bytes[1])],
                1_700_000_010,
            );
            let right = project_commit(&repository, &[root], &[(&path, bytes[2])], 1_700_000_020);
            let merge = project_commit(
                &repository,
                &[left, right],
                &[(&path, bytes[3])],
                1_700_000_030,
            );
            let error = evaluate(&repository, &merge, &ResourceBounds::default()).unwrap_err();
            assert!(error.source().unwrap().is::<MergeError>());
            let HistoricalMergeError::FileEvaluation {
                revision,
                path: found,
                source,
            } = error
            else {
                panic!("expected a semantic file refusal");
            };
            assert_eq!(revision, merge);
            assert_eq!(found, path);
            assert_eq!(side_of(&source), expected);
        }
    }
}

#[test]
fn valid_immutable_review_versions_are_admitted_without_inventing_claim_or_member_findings() {
    for (path, bytes) in canonical_families().into_iter().skip(2) {
        let repository = GraphRepository::new();
        let root = project_commit(&repository, &[], &[], 1_700_000_000);
        let left = project_commit(
            &repository,
            std::slice::from_ref(&root),
            &[(&path, &bytes)],
            1_700_000_010,
        );
        let right = project_commit(&repository, &[root], &[], 1_700_000_020);
        let merge = project_commit(
            &repository,
            &[left, right],
            &[(&path, &bytes)],
            1_700_000_030,
        );
        assert_eq!(
            evaluate(&repository, &merge, &ResourceBounds::default())
                .unwrap()
                .records(),
            []
        );
    }
}

#[test]
fn project_content_without_a_manifest_is_not_a_successful_semantic_evaluation() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let root = repository.commit(&[], &[(&path, &bytes)], 1_700_000_000);
    let left = repository.commit(
        std::slice::from_ref(&root),
        &[(&path, &bytes)],
        1_700_000_010,
    );
    let right = repository.commit(&[root], &[], 1_700_000_020);
    let merge = repository.commit(&[left, right], &[], 1_700_000_030);
    assert!(
        matches!(evaluate(&repository, &merge, &ResourceBounds::default()), Err(HistoricalMergeError::ManifestAbsent { revision }) if revision == merge)
    );
}

#[test]
fn ancestor_only_empty_project_scope_without_manifest_is_refused() {
    let repository = GraphRepository::new();
    let empty = repository.tree("");
    let tree = repository.tree(&format!("040000 tree {empty}\tprecision\n"));
    let root = repository.commit_tree(&[], &tree, 1_700_000_000);
    let left = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let right = repository.commit(&[root], &[], 1_700_000_020);
    let merge = repository.commit(&[left, right], &[], 1_700_000_030);
    let inputs = HistoricalMergeInputs::load(&repository.connector, &merge).unwrap();
    assert_eq!(inputs.files().count(), 0);
    assert_eq!(inputs.ancestor_trees().len(), 1);
    assert_eq!(inputs.ancestor_trees()[0].root(), Some(&empty));
    assert!(
        inputs
            .parent_trees()
            .iter()
            .all(|tree| tree.root().is_none())
    );
    assert!(inputs.committed_tree().root().is_none());
    assert!(
        matches!(evaluate(&repository, &merge, &ResourceBounds::default()), Err(HistoricalMergeError::ManifestAbsent { revision }) if revision == merge)
    );
}

#[test]
fn empty_project_scope_in_a_virtual_base_contributor_is_also_retained() {
    let repository = GraphRepository::new();
    let empty = repository.tree("");
    let project = repository.tree(&format!("040000 tree {empty}\tprecision\n"));
    let root = repository.commit(&[], &[], 1_700_000_000);
    let first = repository.commit_tree(std::slice::from_ref(&root), &project, 1_700_000_010);
    let second = repository.commit(&[root], &[], 1_700_000_020);
    let left = repository.commit(&[first.clone(), second.clone()], &[], 1_700_000_030);
    let right = repository.commit(&[second, first], &[], 1_700_000_040);
    let merge = repository.commit(&[left, right], &[], 1_700_000_050);
    let inputs = HistoricalMergeInputs::load(&repository.connector, &merge).unwrap();
    assert!(inputs.ancestor().is_virtual());
    assert_eq!(inputs.files().count(), 0);
    assert_eq!(inputs.ancestor_trees().len(), 3);
    assert_eq!(
        inputs
            .ancestor_trees()
            .iter()
            .filter(|tree| tree.root() == Some(&empty))
            .count(),
        1
    );
    assert!(
        matches!(evaluate(&repository, &merge, &ResourceBounds::default()), Err(HistoricalMergeError::ManifestAbsent { revision }) if revision == merge)
    );
}

#[test]
fn missing_commit_and_blob_inputs_never_return_empty_successful_findings() {
    let revision = RevisionId::new("a".repeat(40)).unwrap();
    let error = HistoricalProjectEvaluation::evaluate(
        &DisabledVersionControl,
        &revision,
        &precision_claims::ProducerVersion::new(PRODUCT_VERSION).unwrap(),
        &ResourceBounds::default(),
    )
    .unwrap_err();
    assert!(
        matches!(error, HistoricalMergeError::Metadata { revision: found, .. } if found == revision)
    );
    let repository = GraphRepository::new();
    assert!(matches!(
        evaluate(&repository, &revision, &ResourceBounds::default()),
        Err(HistoricalMergeError::Metadata { .. })
    ));
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let root = project_commit(&repository, &[], &[], 1_700_000_000);
    let left = project_commit(
        &repository,
        std::slice::from_ref(&root),
        &[(&path, &bytes)],
        1_700_000_010,
    );
    let right = project_commit(&repository, &[root], &[], 1_700_000_020);
    let merge = project_commit(&repository, &[left.clone(), right], &[], 1_700_000_030);
    let mut blob = None;
    repository
        .connector
        .walk_project_tree(&left, &mut |file| {
            if file.path() == path {
                blob = Some(file.blob().clone());
            }
            ControlFlow::Continue(())
        })
        .unwrap();
    repository.remove_object(&blob.unwrap());
    let error = evaluate(&repository, &merge, &ResourceBounds::default()).unwrap_err();
    assert!(error.source().unwrap().is::<VersionControlError>());
    assert!(
        matches!(error, HistoricalMergeError::FileRead { revision, path: found, .. } if revision == left && found == path)
    );
}

#[test]
fn recomputed_project_file_output_must_fit_even_when_each_real_version_fits() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let left_bytes = entity(&(0..32).collect::<Vec<_>>());
    let right_bytes = entity(&(32..64).collect::<Vec<_>>());
    let root = project_commit(&repository, &[], &[], 1_700_000_000);
    let left = project_commit(
        &repository,
        std::slice::from_ref(&root),
        &[(&path, &left_bytes)],
        1_700_000_010,
    );
    let right = project_commit(
        &repository,
        &[root],
        &[(&path, &right_bytes)],
        1_700_000_020,
    );
    let merge = project_commit(
        &repository,
        &[left, right],
        &[(&path, &left_bytes)],
        1_700_000_030,
    );
    let bounds = ResourceBounds::builder()
        .project_file_size_bytes(u64::try_from(left_bytes.len().max(right_bytes.len())).unwrap())
        .build();
    assert!(
        matches!(evaluate(&repository, &merge, &bounds), Err(HistoricalMergeError::FileEvaluation { revision, path: found, source }) if revision == merge && found == path && matches!(source.as_ref(), MergeError::WriteEntity(_)))
    );
    assert_eq!(
        evaluate(&repository, &merge, &ResourceBounds::default())
            .unwrap()
            .records()
            .len(),
        1
    );
}

#[test]
fn complete_project_aggregate_is_admitted_at_its_own_full_record_size() {
    let repository = GraphRepository::new();
    let path = path_of(0x1000);
    let bytes = entity(&[0]);
    let root = project_commit(&repository, &[], &[], 1_700_000_000);
    let left = project_commit(
        &repository,
        std::slice::from_ref(&root),
        &[(&path, &bytes)],
        1_700_000_010,
    );
    let right = project_commit(&repository, &[root], &[], 1_700_000_020);
    let merge = project_commit(&repository, &[left, right], &[], 1_700_000_030);
    let initial = evaluate(&repository, &merge, &ResourceBounds::default()).unwrap();
    let size = u64::try_from(
        initial.records()[0]
            .to_bytes_bounded(&ResourceBounds::default())
            .unwrap()
            .len(),
    )
    .unwrap();
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(size - 1)
        .build();
    let error = evaluate(&repository, &merge, &bounds).unwrap_err();
    assert!(
        matches!(&error, HistoricalMergeError::ProjectFindings { revision, .. } if revision == &merge)
    );
    let mut source = error.source();
    let mut resource = false;
    while let Some(error) = source {
        resource |= error.is::<ResourceBoundError>();
        source = error.source();
    }
    assert!(resource);
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(size)
        .build();
    assert_eq!(evaluate(&repository, &merge, &bounds).unwrap(), initial);
}
