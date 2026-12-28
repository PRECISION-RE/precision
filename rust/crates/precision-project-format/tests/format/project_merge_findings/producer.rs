use std::ops::ControlFlow;

use precision_project_format::{
    ClaimState, EntityFile, EntityMergeEvaluation, FileMerge, ManifestMergeRecords, MergeError,
    MergeEvidence, MergeProvenance, MergeRecord, MergeRecordError, MergeResolution,
    MergeReviewError, MergeSide, MergeSubjectKind, ProjectManifest, ProjectMergeEvidence,
    ProjectMergeFindings,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_version_control::ProjectTreeWalk;

use super::common::{lost_inputs, root, walk};
use crate::common::{element, merge_provenance, merge_record, merge_review, numbered_claim};

fn aggregate_evidence(subjects: Vec<MergeEvidence>) -> MergeEvidence {
    MergeEvidence::ProjectEvaluation {
        comparison: Box::new(
            ProjectMergeEvidence::builder()
                .parents(vec![Some(root('a')), Some(root('b'))])
                .committed(root('a'))
                .subjects(subjects)
                .build(),
        ),
    }
}

fn admit(evidence: MergeEvidence) -> Result<MergeRecord, MergeRecordError> {
    MergeRecord::builder()
        .merge(evidence)
        .provenance(vec![merge_provenance('c')])
        .bounds(&ResourceBounds::default())
        .build()
}

#[test]
fn matching_scoped_trees_group_actual_findings_and_retain_every_lost_value() {
    let origin = merge_provenance('c');
    let leaves = lost_inputs(&origin);
    assert_eq!(leaves.len(), 2);
    let bounds = ResourceBounds::default();
    let grouped = ProjectMergeFindings::new(
        &[walk(Some('a')), walk(Some('b'))],
        &walk(Some('a')),
        leaves.clone(),
        &origin,
        &bounds,
    )
    .unwrap();
    assert_eq!(grouped.records().len(), 1);
    let record = &grouped.records()[0];
    assert_eq!(record.evidence().subject_kind(), MergeSubjectKind::Project);
    assert_eq!(record.evidence().element(), None);
    assert_eq!(record.evidence().path(), "precision/project.json");
    assert_eq!(record.provenance(), [origin]);
    let MergeEvidence::ProjectEvaluation { comparison } = record.evidence() else {
        panic!("wrong aggregate")
    };
    assert_eq!(comparison.parents(), [Some(root('a')), Some(root('b'))]);
    assert_eq!(comparison.committed(), Some(&root('a')));
    assert_eq!(comparison.subjects().len(), leaves.len());
    for leaf in &leaves {
        assert!(comparison.subjects().contains(leaf.evidence()));
    }
    let manifest = ProjectManifest::builder()
        .merge_records(ManifestMergeRecords::new(grouped.records().to_vec()).unwrap())
        .build();
    let bytes = manifest.to_bytes_bounded(&bounds).unwrap();
    assert_eq!(ProjectManifest::parse(&bytes, &bounds).unwrap(), manifest);
    let body = record.to_bytes_bounded(&bounds).unwrap();
    assert_eq!(MergeRecord::parse(&body, &bounds).unwrap(), *record);
}

#[test]
fn different_scoped_trees_keep_leaf_findings_and_empty_findings_stay_empty() {
    let origin = merge_provenance('c');
    let leaves = lost_inputs(&origin);
    let bounds = ResourceBounds::default();
    let separate = ProjectMergeFindings::new(
        &[walk(Some('a')), walk(Some('b'))],
        &walk(Some('d')),
        leaves.clone(),
        &origin,
        &bounds,
    )
    .unwrap();
    assert_eq!(separate.records(), leaves);
    for committed in [walk(Some('a')), walk(Some('d'))] {
        let clean = ProjectMergeFindings::new(
            &[walk(Some('a')), walk(Some('b'))],
            &committed,
            vec![],
            &origin,
            &bounds,
        )
        .unwrap();
        assert_eq!(clean.records(), []);
    }
}

#[test]
fn absent_scoped_roots_are_real_values_and_parent_order_does_not_change_identity() {
    let origin = merge_provenance('c');
    let leaves = lost_inputs(&origin);
    let bounds = ResourceBounds::default();
    let grouped = ProjectMergeFindings::new(
        &[walk(None), walk(Some('b'))],
        &walk(None),
        leaves.clone(),
        &origin,
        &bounds,
    )
    .unwrap();
    let mut value = serde_json::to_value(&origin).unwrap();
    value["parents"].as_array_mut().unwrap().reverse();
    let reversed: MergeProvenance = serde_json::from_value(value).unwrap();
    let mut reversed_leaves = lost_inputs(&reversed);
    reversed_leaves.reverse();
    reversed_leaves.push(reversed_leaves[0].clone());
    let other = ProjectMergeFindings::new(
        &[walk(Some('b')), walk(None)],
        &walk(None),
        reversed_leaves,
        &reversed,
        &bounds,
    )
    .unwrap();
    assert_eq!(
        grouped.records()[0].identity().unwrap(),
        other.records()[0].identity().unwrap()
    );
    assert_eq!(
        grouped.records()[0].evidence(),
        other.records()[0].evidence()
    );
    assert_eq!(other.records()[0].provenance(), [reversed]);
}

#[test]
fn incomplete_walks_are_refused_even_with_empty_findings_and_matching_roots() {
    let origin = merge_provenance('c');
    let bounds = ResourceBounds::default();
    let incomplete = ProjectTreeWalk::builder()
        .root(root('a'))
        .completion(ControlFlow::Break(()))
        .build();
    for side in [
        MergeSide::Parent { index: 0 },
        MergeSide::Parent { index: 1 },
        MergeSide::Committed,
    ] {
        let mut parents = [walk(Some('a')), walk(Some('b'))];
        let mut committed = walk(Some('a'));
        if let MergeSide::Parent { index } = side {
            parents[index] = incomplete.clone();
        } else {
            committed = incomplete.clone();
        }
        let error =
            ProjectMergeFindings::new(&parents, &committed, vec![], &origin, &bounds).unwrap_err();
        assert!(
            matches!(error, MergeError::Records(source) if matches!(source.as_ref(), MergeRecordError::ProjectEvaluationIncomplete { side: found } if *found == side))
        );
    }
}

#[test]
fn factory_refuses_non_merge_metadata_and_foreign_provenance_without_relabelling_it() {
    let origin = merge_provenance('c');
    let bounds = ResourceBounds::default();
    for parents in [vec![], vec![walk(Some('a'))]] {
        assert!(
            matches!(ProjectMergeFindings::new(&parents, &walk(Some('a')), vec![], &origin, &bounds), Err(MergeError::Records(source)) if matches!(source.as_ref(), MergeRecordError::EvaluationParentCount { .. }))
        );
    }
    assert!(
        matches!(ProjectMergeFindings::new(&[walk(Some('a')), walk(Some('b')), walk(Some('d'))], &walk(Some('a')), vec![], &origin, &bounds), Err(MergeError::Records(source)) if matches!(source.as_ref(), MergeRecordError::EvaluationProvenanceParentCount { expected: 3, found: 2 }))
    );
    let foreign = merge_provenance('d');
    let leaves = lost_inputs(&foreign);
    let error = ProjectMergeFindings::new(
        &[walk(Some('a')), walk(Some('b'))],
        &walk(Some('a')),
        leaves.clone(),
        &origin,
        &bounds,
    )
    .unwrap_err();
    assert!(
        matches!(error, MergeError::Records(source) if matches!(source.as_ref(), MergeRecordError::ProjectEvaluationProvenance { expected, found, .. } if expected.as_ref() == &origin && *found == [foreign]))
    );
}

#[test]
fn nested_aggregates_and_driver_only_evidence_cannot_be_admitted_as_semantic_leaves() {
    let origin = merge_provenance('c');
    let leaf = lost_inputs(&origin).remove(0).evidence().clone();
    let nested = aggregate_evidence(vec![leaf]);
    assert!(matches!(
        admit(aggregate_evidence(vec![nested.clone()])),
        Err(MergeRecordError::ProjectEvaluationNested)
    ));
    let driver = merge_record(0x1000, vec![]);
    assert!(matches!(
        admit(aggregate_evidence(vec![driver.evidence().clone()])),
        Err(MergeRecordError::ProjectEvaluationDriverSubject {
            subject: MergeSubjectKind::Claim
        })
    ));
    for record in [admit(nested).unwrap(), driver] {
        assert!(
            ProjectMergeFindings::new(
                &[walk(Some('a')), walk(Some('b'))],
                &walk(Some('a')),
                vec![record],
                &origin,
                &ResourceBounds::default()
            )
            .is_err()
        );
    }
    assert!(matches!(
        admit(aggregate_evidence(vec![])),
        Err(MergeRecordError::ProjectEvaluationSubjectsAbsent)
    ));
}

#[test]
fn aggregate_normalization_preserves_provenance_and_rejects_impossible_tree_comparisons() {
    let origin = merge_provenance('c');
    let leaf = lost_inputs(&origin).remove(0).evidence().clone();
    let evidence = |parents, committed| MergeEvidence::ProjectEvaluation {
        comparison: Box::new(
            ProjectMergeEvidence::builder()
                .parents(parents)
                .maybe_committed(committed)
                .subjects(vec![leaf.clone()])
                .build(),
        ),
    };
    assert!(matches!(
        admit(evidence(vec![], Some(root('a')))),
        Err(MergeRecordError::EvaluationParentsAbsent)
    ));
    assert!(matches!(
        admit(evidence(vec![Some(root('a'))], Some(root('b')))),
        Err(MergeRecordError::ProjectEvaluationNoMatchingParent { .. })
    ));
    assert!(matches!(
        admit(evidence(
            vec![Some(root('a')), Some(root('b')), Some(root('d'))],
            Some(root('a'))
        )),
        Err(MergeRecordError::EvaluationParentValuesCount {
            values: 3,
            parents: 2
        })
    ));
    let normalized = admit(evidence(
        vec![Some(root('b')), Some(root('a')), Some(root('a'))],
        Some(root('a')),
    ))
    .unwrap();
    let canonical = admit(evidence(
        vec![Some(root('a')), Some(root('b'))],
        Some(root('a')),
    ))
    .unwrap();
    assert_eq!(normalized, canonical);
    let no_provenance = MergeRecord::builder()
        .merge(canonical.evidence().clone())
        .bounds(&ResourceBounds::default())
        .build();
    assert!(matches!(
        no_provenance,
        Err(MergeRecordError::EvaluationProvenanceAbsent)
    ));
}

#[test]
fn aggregate_acknowledgement_retains_details_and_individual_resolutions_are_typed_mismatches() {
    let origin = merge_provenance('c');
    let grouped = ProjectMergeFindings::new(
        &[walk(Some('a')), walk(Some('b'))],
        &walk(Some('a')),
        lost_inputs(&origin),
        &origin,
        &ResourceBounds::default(),
    )
    .unwrap();
    let record = grouped.records()[0].clone();
    let review = merge_review(record.clone(), "reviewer", None).unwrap();
    assert_eq!(review.record(), &record);
    assert_eq!(review.resolution(), None);
    for resolution in [
        MergeResolution::Claim {
            state: ClaimState::Absent,
        },
        MergeResolution::Input { present: true },
    ] {
        assert!(matches!(
            merge_review(record.clone(), "reviewer", Some(resolution)),
            Err(MergeReviewError::ResolutionKind {
                expected: MergeSubjectKind::Project,
                ..
            })
        ));
    }
}

#[test]
fn factory_admits_the_complete_aggregate_size_and_physical_carrier_record_count() {
    let origin = merge_provenance('c');
    let leaves = lost_inputs(&origin);
    let grouped = ProjectMergeFindings::new(
        &[walk(Some('a')), walk(Some('b'))],
        &walk(Some('a')),
        leaves.clone(),
        &origin,
        &ResourceBounds::default(),
    )
    .unwrap();
    let size = grouped.records()[0]
        .to_bytes_bounded(&ResourceBounds::default())
        .unwrap()
        .len() as u64;
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(size - 1)
        .build();
    assert!(
        matches!(ProjectMergeFindings::new(&[walk(Some('a')), walk(Some('b'))], &walk(Some('a')), leaves.clone(), &origin, &bounds), Err(MergeError::Records(source)) if matches!(source.as_ref(), MergeRecordError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::ProjectRecordSize, .. })))
    );
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(size)
        .project_record_count(1)
        .build();
    assert!(
        ProjectMergeFindings::new(
            &[walk(Some('a')), walk(Some('b'))],
            &walk(Some('a')),
            leaves.clone(),
            &origin,
            &bounds
        )
        .is_ok()
    );
    assert!(
        matches!(ProjectMergeFindings::new(&[walk(Some('a')), walk(Some('b'))], &walk(Some('d')), leaves, &origin, &bounds), Err(MergeError::Records(source)) if matches!(source.as_ref(), MergeRecordError::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::ProjectRecordCount, attempted: 2, limit: 1 })))
    );
}

#[test]
fn every_octopus_parent_can_match_and_permutations_preserve_the_aggregate_identity() {
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let roots = ['a', 'b', 'd'];
    let mut expected = None;
    for order in orders {
        let mut value = serde_json::to_value(merge_provenance('c')).unwrap();
        value["parents"] = serde_json::json!(order.map(|index| root(roots[index])));
        let origin: MergeProvenance = serde_json::from_value(value).unwrap();
        let walks = order.map(|index| walk(Some(roots[index])));
        let grouped = ProjectMergeFindings::new(
            &walks,
            &walk(Some('d')),
            lost_inputs(&origin),
            &origin,
            &ResourceBounds::default(),
        )
        .unwrap();
        assert_eq!(grouped.records().len(), 1);
        let identity = grouped.records()[0].identity().unwrap();
        if let Some(expected) = expected {
            assert_eq!(identity, expected);
        } else {
            expected = Some(identity);
        }
        assert_eq!(grouped.records()[0].provenance(), [origin]);
    }
}

#[test]
fn separate_entity_carriers_admit_their_own_record_counts() {
    let bounds = ResourceBounds::builder().project_record_count(1).build();
    let origin = merge_provenance('c');
    let mut leaves = Vec::new();
    for address in [0x1000, 0x2000] {
        let base = EntityFile::builder()
            .element(element(address))
            .claims([numbered_claim(address, 0)])
            .build()
            .unwrap();
        let absent = EntityFile::empty(base.element());
        let finding = EntityMergeEvaluation::evaluate(
            None,
            &absent,
            &[&absent],
            &base,
            &ResourceBounds::default(),
        )
        .unwrap();
        leaves.extend(
            finding
                .findings(&origin, &ResourceBounds::default())
                .unwrap(),
        );
    }
    let separate = ProjectMergeFindings::new(
        &[walk(Some('a')), walk(Some('b'))],
        &walk(Some('d')),
        leaves,
        &origin,
        &bounds,
    )
    .unwrap();
    assert_eq!(separate.records().len(), 2);
    assert_ne!(
        separate.records()[0].evidence().path(),
        separate.records()[1].evidence().path()
    );
}

#[test]
fn carried_aggregate_evidence_never_creates_a_new_driver_contest() {
    let bounds = ResourceBounds::default();
    let origin = merge_provenance('c');
    let grouped = ProjectMergeFindings::new(
        &[walk(Some('a')), walk(Some('b'))],
        &walk(Some('a')),
        lost_inputs(&origin),
        &origin,
        &bounds,
    )
    .unwrap();
    let manifest = ProjectManifest::builder()
        .merge_records(ManifestMergeRecords::new(grouped.records().to_vec()).unwrap())
        .build();
    let bytes = manifest.to_bytes().unwrap();
    let merged = FileMerge::merge("precision/project.json", b"", &bytes, &bytes, &bounds).unwrap();
    assert!(!merged.conflicted());
    assert_eq!(merged.new_records(), []);
    assert_eq!(merged.carried_records(), grouped.records());
    assert_eq!(merged.bytes(), bytes);
}
