use precision_binary_model::InputIdentity;
use precision_claims::SelectedAnalysisSet;
use precision_project_format::{
    FileMerge, HistoricalMergeError, MergeEvidence, MergeSubjectDisposition, ProjectFile,
    ProjectManifest,
};
use precision_resource_bounds::ResourceBounds;

use super::common::{evaluate, project_commit};
use crate::common::{divergent_policy, selected_analysis};
use crate::history_fixture::GraphRepository;

#[test]
fn all_manifest_subject_kinds_are_compared_from_the_original_history() {
    let repository = GraphRepository::new();
    let path = ProjectFile::manifest_path();
    let bounds = ResourceBounds::default();
    let base = ProjectManifest::builder().build().to_bytes().unwrap();
    let parents: Vec<_> = [
        (1, "left", b"left input".as_slice()),
        (2, "right", b"right input".as_slice()),
    ]
    .into_iter()
    .map(|(policy, author, input)| {
        ProjectManifest::builder()
            .policy(divergent_policy(policy))
            .inputs(vec![InputIdentity::of_content(input)])
            .selected_analysis(
                SelectedAnalysisSet::new(vec![selected_analysis(b"shared recipe", author)])
                    .unwrap(),
            )
            .build()
            .to_bytes()
            .unwrap()
    })
    .collect();
    let root = project_commit(&repository, &[], &[(&path, &base)], 1_700_000_000);
    let left = project_commit(
        &repository,
        std::slice::from_ref(&root),
        &[(&path, &parents[0])],
        1_700_000_010,
    );
    let right = project_commit(&repository, &[root], &[(&path, &parents[1])], 1_700_000_020);
    let merge = project_commit(
        &repository,
        &[left.clone(), right.clone()],
        &[(&path, &base)],
        1_700_000_030,
    );
    let evaluated = evaluate(&repository, &merge, &bounds).unwrap();
    assert_eq!(evaluated.records().len(), 4);
    assert_eq!(evaluated.records().iter().filter(|record| matches!(record.evidence(), MergeEvidence::PolicyEvaluation { comparison, .. } if comparison.disposition() == MergeSubjectDisposition::Open)).count(), 1);
    // Equal selections merge whatever their attribution, so no selection subject stays open.
    assert_eq!(evaluated.records().iter().filter(|record| matches!(record.evidence(), MergeEvidence::SelectedAnalysisEvaluation { comparison, .. } if comparison.disposition() == MergeSubjectDisposition::Open)).count(), 0);
    assert_eq!(evaluated.records().iter().filter(|record| matches!(record.evidence(), MergeEvidence::InputEvaluation { comparison, .. } if comparison.disposition() == MergeSubjectDisposition::CleanChangeLost)).count(), 2);
    let limited = ResourceBounds::builder().project_record_count(1).build();
    assert!(
        matches!(evaluate(&repository, &merge, &limited), Err(HistoricalMergeError::FileEvaluation { revision, path: found, .. }) if revision == merge && found == path)
    );
    let merged = FileMerge::merge(&path, &base, &parents[0], &parents[1], &bounds).unwrap();
    let deferred = project_commit(
        &repository,
        &[left, right],
        &[(&path, merged.bytes())],
        1_700_000_040,
    );
    assert_eq!(
        evaluate(&repository, &deferred, &bounds).unwrap().records(),
        []
    );
}

#[test]
fn a_history_without_any_project_scope_has_no_semantic_findings() {
    let repository = GraphRepository::new();
    let root = repository.commit(&[], &[], 1_700_000_000);
    let left = repository.commit(std::slice::from_ref(&root), &[], 1_700_000_010);
    let right = repository.commit(&[root], &[], 1_700_000_020);
    let merge = repository.commit(&[left, right], &[], 1_700_000_030);
    assert_eq!(
        evaluate(&repository, &merge, &ResourceBounds::default())
            .unwrap()
            .records(),
        []
    );
}
