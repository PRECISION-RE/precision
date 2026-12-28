use precision_binary_model::InputIdentity;
use precision_claims::{SelectedAnalysis, SelectedAnalysisSet};
use precision_project_format::{
    ManifestMerge, ManifestMergeEvaluation, ManifestMergeRecords, MergeError, MergeEvidence,
    MergeRecord, MergeSubjectDisposition, ProjectManifest,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{
    divergent_policy, merge_provenance, selected_analysis, selected_analysis_with_minimum,
};

const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

fn manifest(policy: usize, selections: Vec<SelectedAnalysis>) -> ProjectManifest {
    ProjectManifest::builder()
        .policy(divergent_policy(policy))
        .selected_analysis(SelectedAnalysisSet::new(selections).unwrap())
        .build()
}

#[test]
fn policy_and_one_namespace_records_cannot_defer_another_contested_namespace() {
    let bounds = ResourceBounds::default();
    let base = manifest(
        0,
        vec![
            selected_analysis(b"first namespace", "base"),
            selected_analysis(b"second namespace", "base"),
        ],
    );
    let first = manifest(
        1,
        vec![
            selected_analysis(b"first namespace", "first"),
            selected_analysis(b"second namespace", "first"),
        ],
    );
    let second = manifest(
        2,
        vec![
            selected_analysis_with_minimum(b"first namespace", "second", 9),
            selected_analysis_with_minimum(b"second namespace", "second", 9),
        ],
    );
    let recomputed = ManifestMerge::merge(Some(&base), &first, &second, &bounds).unwrap();
    let first_namespace = first.selected_analysis()[0].namespace;
    let second_namespace = first.selected_analysis()[1].namespace;
    let records = recomputed
        .merged()
        .merge_records()
        .records()
        .iter()
        .filter(|record| match record.evidence() {
            MergeEvidence::Policy { .. } => true,
            MergeEvidence::SelectedAnalysis { namespace, .. } => *namespace == first_namespace,
            MergeEvidence::ClaimDeletion { .. }
            | MergeEvidence::ClaimEvaluation { .. }
            | MergeEvidence::PolicyEvaluation { .. }
            | MergeEvidence::SelectedAnalysisEvaluation { .. }
            | MergeEvidence::InputEvaluation { .. }
            | MergeEvidence::ProjectEvaluation { .. }
            | MergeEvidence::NotEvaluable { .. } => false,
        })
        .cloned()
        .collect();
    let committed = recomputed
        .merged()
        .clone()
        .with_merge_records(ManifestMergeRecords::new(records).unwrap());
    let evaluated =
        ManifestMergeEvaluation::evaluate(Some(&base), &first, &[&second], &committed, &bounds)
            .unwrap();
    assert_eq!(
        evaluated.policy().comparison().disposition(),
        MergeSubjectDisposition::DeferredToRecord
    );
    assert_eq!(
        evaluated
            .selections()
            .iter()
            .find(|selection| selection.namespace() == first_namespace)
            .unwrap()
            .comparison()
            .disposition(),
        MergeSubjectDisposition::DeferredToRecord
    );
    let disposition = evaluated
        .selections()
        .iter()
        .find(|selection| selection.namespace() == second_namespace)
        .unwrap()
        .comparison()
        .disposition();
    assert_eq!(disposition, MergeSubjectDisposition::Open);
}

#[test]
fn policy_record_identity_and_kept_value_control_deferral_in_every_parent_order() {
    use MergeSubjectDisposition::{DeferredToRecord, HandEdit, Open, SideTakenUnconfirmed};
    let bounds = ResourceBounds::default();
    let base = manifest(0, vec![]);
    let parents = [
        manifest(1, vec![]),
        manifest(2, vec![]),
        manifest(1, vec![]),
    ];
    let recomputed = ManifestMerge::merge_parents(
        Some(&base),
        &parents[0],
        &[&parents[1], &parents[2]],
        &bounds,
    )
    .unwrap();
    let original = &recomputed.merged().merge_records().records()[0];
    let exact = MergeRecord::builder()
        .merge(original.evidence().clone())
        .provenance(vec![merge_provenance('c')])
        .bounds(&bounds)
        .build()
        .unwrap();
    assert_eq!(exact.identity().unwrap(), original.identity().unwrap());
    for has_record in [false, true] {
        let records = ManifestMergeRecords::new(if has_record {
            vec![exact.clone()]
        } else {
            vec![]
        })
        .unwrap();
        for (index, without_record) in [
            (0, Open),
            (1, SideTakenUnconfirmed),
            (2, SideTakenUnconfirmed),
            (3, HandEdit),
        ] {
            let expected = if has_record {
                if index == 0 {
                    DeferredToRecord
                } else {
                    HandEdit
                }
            } else {
                without_record
            };
            let committed = manifest(index, vec![]).with_merge_records(records.clone());
            for order in ORDERS {
                let evaluated = ManifestMergeEvaluation::evaluate(
                    Some(&base),
                    &parents[order[0]],
                    &[&parents[order[1]], &parents[order[2]]],
                    &committed,
                    &bounds,
                )
                .unwrap();
                let policy = evaluated.policy();
                assert_eq!(policy.base(), Some(base.policy()));
                assert_eq!(
                    policy.comparison().parents(),
                    order.map(|index| parents[index].policy().clone())
                );
                assert_eq!(policy.comparison().recomputed(), base.policy());
                assert_eq!(policy.comparison().committed(), committed.policy());
                assert_eq!(
                    policy.comparison().recomputed_record(),
                    Some(exact.identity().unwrap())
                );
                assert_eq!(policy.comparison().disposition(), expected);
            }
        }
    }
}

#[test]
fn selection_absence_is_a_real_parent_value_and_other_evidence_cannot_authorize_deferral() {
    use MergeSubjectDisposition::{DeferredToRecord, HandEdit, SideTakenUnconfirmed};
    let bounds = ResourceBounds::default();
    let original = selected_analysis(b"shared", "base");
    let first = selected_analysis(b"shared", "first");
    let second = selected_analysis(b"shared", "second");
    let base = manifest(0, vec![original.clone()]);
    let parents = [
        manifest(0, vec![first.clone()]),
        manifest(0, vec![second.clone()]),
        manifest(0, vec![]),
    ];
    let recomputed = ManifestMerge::merge_parents(
        Some(&base),
        &parents[0],
        &[&parents[1], &parents[2]],
        &bounds,
    )
    .unwrap();
    let exact = recomputed.merged().merge_records().records()[0].clone();
    let stale = MergeRecord::builder()
        .merge(MergeEvidence::SelectedAnalysis {
            namespace: original.namespace,
            base: None,
            values: vec![Some(original.clone()), None],
        })
        .bounds(&bounds)
        .build()
        .unwrap();
    assert_ne!(stale.identity().unwrap(), exact.identity().unwrap());
    for (records, has_exact) in [
        (vec![], false),
        (vec![stale], false),
        (vec![exact.clone()], true),
    ] {
        for (committed_selection, without_record) in [
            (None, SideTakenUnconfirmed),
            (Some(first.clone()), SideTakenUnconfirmed),
            (Some(original.clone()), HandEdit),
        ] {
            let expected = if has_exact {
                if committed_selection.is_none() {
                    DeferredToRecord
                } else {
                    HandEdit
                }
            } else {
                without_record
            };
            let committed = manifest(0, committed_selection.clone().into_iter().collect())
                .with_merge_records(ManifestMergeRecords::new(records.clone()).unwrap());
            for order in ORDERS {
                let evaluated = ManifestMergeEvaluation::evaluate(
                    Some(&base),
                    &parents[order[0]],
                    &[&parents[order[1]], &parents[order[2]]],
                    &committed,
                    &bounds,
                )
                .unwrap();
                assert_eq!(evaluated.selections().len(), 1);
                let selection = &evaluated.selections()[0];
                assert_eq!(selection.namespace(), original.namespace);
                assert_eq!(selection.base(), Some(&original));
                let actual = [Some(first.clone()), Some(second.clone()), None];
                assert_eq!(
                    selection.comparison().parents(),
                    order.map(|index| actual[index].clone())
                );
                assert_eq!(selection.comparison().recomputed(), &None);
                assert_eq!(selection.comparison().committed(), &committed_selection);
                assert_eq!(
                    selection.comparison().recomputed_record(),
                    Some(exact.identity().unwrap())
                );
                assert_eq!(selection.comparison().disposition(), expected);
                assert_eq!(
                    evaluated.policy().comparison().disposition(),
                    MergeSubjectDisposition::Clean
                );
            }
        }
    }
}

#[test]
fn clean_losses_and_committed_only_namespace_additions_are_not_skipped() {
    use MergeSubjectDisposition::{CleanChangeLost, HandEdit};
    let bounds = ResourceBounds::default();
    let selection = selected_analysis(b"added", "first");
    let committed_only = selected_analysis(b"only committed", "editor");
    let base = manifest(0, vec![]);
    let first = manifest(1, vec![selection.clone()]);
    let committed = manifest(0, vec![committed_only.clone()]);
    let evaluated =
        ManifestMergeEvaluation::evaluate(Some(&base), &first, &[&base], &committed, &bounds)
            .unwrap();
    assert_eq!(
        evaluated.policy().comparison().disposition(),
        CleanChangeLost
    );
    assert_eq!(evaluated.policy().comparison().recomputed_record(), None);
    assert_eq!(evaluated.selections().len(), 2);
    assert!(
        evaluated
            .selections()
            .windows(2)
            .all(|pair| pair[0].namespace() < pair[1].namespace())
    );
    for (namespace, expected) in [
        (selection.namespace, CleanChangeLost),
        (committed_only.namespace, HandEdit),
    ] {
        let subject = evaluated
            .selections()
            .iter()
            .find(|subject| subject.namespace() == namespace)
            .unwrap();
        assert_eq!(subject.base(), None);
        assert_eq!(subject.comparison().recomputed_record(), None);
        assert_eq!(subject.comparison().disposition(), expected);
    }
}

#[test]
fn input_membership_compares_every_parent_and_committed_only_input() {
    use MergeSubjectDisposition::{CleanChangeLost, HandEdit};
    let bounds = ResourceBounds::default();
    let existing = InputIdentity::of_content(b"existing");
    let added = InputIdentity::of_content(b"added");
    let committed_only = InputIdentity::of_content(b"only committed");
    let base = manifest(0, vec![]).with_input(existing);
    let parents = [
        manifest(0, vec![]),
        base.clone(),
        base.clone().with_input(added),
    ];
    let committed = base.clone().with_input(committed_only);
    for order in ORDERS {
        let evaluated = ManifestMergeEvaluation::evaluate(
            Some(&base),
            &parents[order[0]],
            &[&parents[order[1]], &parents[order[2]]],
            &committed,
            &bounds,
        )
        .unwrap();
        assert_eq!(evaluated.recomputed().inputs(), &[added]);
        assert_eq!(evaluated.inputs().len(), 3);
        assert!(
            evaluated
                .inputs()
                .windows(2)
                .all(|pair| pair[0].input() < pair[1].input())
        );
        for (input, expected, ancestor, recomputed, committed) in [
            (existing, CleanChangeLost, true, false, true),
            (added, CleanChangeLost, false, true, false),
            (committed_only, HandEdit, false, false, true),
        ] {
            let subject = evaluated
                .inputs()
                .iter()
                .find(|subject| subject.input() == input)
                .unwrap();
            assert_eq!(subject.base(), ancestor);
            assert_eq!(*subject.comparison().recomputed(), recomputed);
            assert_eq!(*subject.comparison().committed(), committed);
            assert_eq!(subject.comparison().disposition(), expected);
            assert_eq!(subject.comparison().recomputed_record(), None);
        }
    }
}

#[test]
fn absent_manifest_ancestor_and_single_parent_projection_remain_distinct() {
    let bounds = ResourceBounds::default();
    let first = manifest(1, vec![selected_analysis(b"new", "first")]);
    let empty = manifest(0, vec![]);
    let single = ManifestMergeEvaluation::evaluate(None, &first, &[], &first, &bounds).unwrap();
    assert_eq!(single.recomputed(), &first);
    assert_eq!(single.policy().base(), None);
    assert_eq!(
        single.policy().comparison().disposition(),
        MergeSubjectDisposition::Clean
    );
    assert_eq!(single.selections()[0].base(), None);
    assert_eq!(
        single.selections()[0].comparison().disposition(),
        MergeSubjectDisposition::Clean
    );
    let added =
        ManifestMergeEvaluation::evaluate(None, &first, &[&empty], &empty, &bounds).unwrap();
    assert_eq!(added.policy().base(), None);
    assert_eq!(added.policy().comparison().recomputed(), empty.policy());
    assert_eq!(
        added.policy().comparison().disposition(),
        MergeSubjectDisposition::SideTakenUnconfirmed
    );
}

#[test]
fn manifest_evaluation_admits_the_complete_recomputed_output() {
    let bounds = ResourceBounds::default();
    let base = manifest(0, vec![]);
    let first = manifest(1, vec![]);
    let second = manifest(2, vec![]);
    let evaluated =
        ManifestMergeEvaluation::evaluate(Some(&base), &first, &[&second], &base, &bounds).unwrap();
    let size = u64::try_from(evaluated.recomputed().to_bytes().unwrap().len()).unwrap();
    let limited = ResourceBounds::builder()
        .project_file_size_bytes(size - 1)
        .build();
    let error = ManifestMergeEvaluation::evaluate(Some(&base), &first, &[&second], &base, &limited)
        .unwrap_err();
    assert!(matches!(error, MergeError::WriteManifest(_)));
    let mut cause: &dyn std::error::Error = &error;
    while cause.downcast_ref::<ResourceBoundError>().is_none() {
        cause = cause.source().unwrap();
    }
    assert!(
        matches!(cause.downcast_ref::<ResourceBoundError>().unwrap(), ResourceBoundError::LimitReached {
        bound:ResourceBound::ProjectFileSize, limit, attempted,
    } if *limit == size - 1 && *attempted == size)
    );
}
