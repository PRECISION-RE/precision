use std::error::Error;

use precision_binary_model::InputIdentity;
use precision_claims::{ProducerVersion, SelectedAnalysisSet};
use precision_project_format::{
    ClaimState, EntityFile, EntityFileError, EntityMergeEvaluation, ManifestMerge,
    ManifestMergeEvaluation, ManifestMergeRecords, MergeEvidence, MergeProvenance, MergeRecord,
    MergeRecordError, MergeResolution, MergeReview, MergeReviewError, MergeSubjectDisposition,
    ProjectManifest,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_version_control::RevisionId;

use crate::common::{
    divergent_policy, element, merge_provenance, merge_review, numbered_claim, selected_analysis,
    selected_analysis_with_minimum,
};

const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

fn provenance(order: [usize; 3]) -> MergeProvenance {
    let parents = ['a', 'b', 'd'];
    MergeProvenance::builder()
        .merge(RevisionId::new("c".repeat(40)).unwrap())
        .parents(
            order
                .map(|index| RevisionId::new(parents[index].to_string().repeat(40)).unwrap())
                .to_vec(),
        )
        .recompute_version(ProducerVersion::new("0.0.21").unwrap())
        .build()
}

fn manifest(policy: usize, author: &str, inputs: Vec<InputIdentity>) -> ProjectManifest {
    ProjectManifest::builder()
        .policy(divergent_policy(policy))
        .inputs(inputs)
        .selected_analysis(
            SelectedAnalysisSet::new(vec![selected_analysis(b"evaluated namespace", author)])
                .unwrap(),
        )
        .build()
}

#[test]
fn entity_producer_keeps_exact_record_presence_and_semantic_identity_in_every_order() {
    let bounds = ResourceBounds::default();
    let claim = numbered_claim(0x1000, 0);
    let base = EntityFile::builder()
        .element(element(0x1000))
        .claims([claim.clone()])
        .build()
        .unwrap();
    let parents = [
        EntityFile::empty(base.element()),
        EntityFile::builder()
            .element(base.element())
            .claims([claim.retracted()])
            .build()
            .unwrap(),
        base.clone(),
    ];
    let initial = EntityMergeEvaluation::evaluate(
        Some(&base),
        &parents[0],
        &[&parents[1], &parents[2]],
        &parents[0],
        &bounds,
    )
    .unwrap();
    for committed in parents.iter().chain(std::iter::once(initial.recomputed())) {
        let mut identities = None;
        for order in ORDERS {
            let evaluated = EntityMergeEvaluation::evaluate(
                Some(&base),
                &parents[order[0]],
                &[&parents[order[1]], &parents[order[2]]],
                committed,
                &bounds,
            )
            .unwrap();
            let origin = provenance(order);
            let findings = evaluated.findings(&origin, &bounds).unwrap();
            let subject = &evaluated.subjects()[0];
            if subject.disposition() == MergeSubjectDisposition::DeferredToRecord {
                assert_eq!(findings, []);
            } else {
                assert_eq!(findings.len(), 1);
                let record = &findings[0];
                let MergeEvidence::ClaimEvaluation {
                    element,
                    claim,
                    base,
                    comparison,
                } = record.evidence()
                else {
                    panic!("wrong evidence")
                };
                assert_eq!(*element, committed.element());
                assert_eq!(*claim, subject.claim());
                assert_eq!(*base, subject.base());
                assert_eq!(comparison.disposition(), subject.disposition());
                assert_eq!(*comparison.recomputed(), subject.recomputed());
                assert_eq!(*comparison.committed(), subject.committed());
                assert_eq!(comparison.parents().len(), 3);
                for state in subject.parents() {
                    assert!(comparison.parents().contains(state));
                }
                assert_eq!(comparison.recomputed_record(), subject.recomputed_record());
                assert_eq!(
                    comparison.has_recomputed_record(),
                    committed
                        .records()
                        .iter()
                        .any(|record| Some(record.identity().unwrap())
                            == subject.recomputed_record())
                );
                assert_eq!(record.provenance(), [origin]);
                let bytes = record.to_bytes_bounded(&bounds).unwrap();
                assert_eq!(MergeRecord::parse(&bytes, &bounds).unwrap(), *record);
            }
            let actual: Vec<_> = findings
                .iter()
                .map(|record| record.identity().unwrap())
                .collect();
            if let Some(expected) = &identities {
                assert_eq!(&actual, expected);
            } else {
                identities = Some(actual);
            }
        }
    }
}

#[test]
fn clean_entity_losses_and_committed_only_edits_emit_findings_but_clean_values_do_not() {
    let bounds = ResourceBounds::default();
    let claim = numbered_claim(0x1000, 0);
    let base = EntityFile::builder()
        .element(element(0x1000))
        .claims([claim.clone()])
        .build()
        .unwrap();
    let changed = EntityFile::builder()
        .element(base.element())
        .claims([claim.retracted()])
        .build()
        .unwrap();
    let absent = EntityFile::empty(base.element());
    for (committed, expected) in [
        (&base, Some(MergeSubjectDisposition::CleanChangeLost)),
        (&absent, Some(MergeSubjectDisposition::HandEdit)),
        (&changed, None),
    ] {
        let evaluated = EntityMergeEvaluation::evaluate(
            Some(&base),
            &changed,
            &[&base, &base],
            committed,
            &bounds,
        )
        .unwrap();
        let findings = evaluated.findings(&provenance([0, 1, 2]), &bounds).unwrap();
        if let Some(expected) = expected {
            let MergeEvidence::ClaimEvaluation { comparison, .. } = findings[0].evidence() else {
                panic!("wrong evidence")
            };
            assert_eq!(comparison.disposition(), expected);
            assert_eq!(comparison.recomputed_record(), None);
        } else {
            assert_eq!(findings, []);
        }
    }
    let evaluated =
        EntityMergeEvaluation::evaluate(None, &absent, &[&absent, &absent], &base, &bounds)
            .unwrap();
    let findings = evaluated.findings(&provenance([0, 1, 2]), &bounds).unwrap();
    let MergeEvidence::ClaimEvaluation {
        base, comparison, ..
    } = findings[0].evidence()
    else {
        panic!("wrong evidence")
    };
    assert_eq!(*base, ClaimState::Absent);
    assert_eq!(comparison.disposition(), MergeSubjectDisposition::HandEdit);
}

#[test]
fn manifest_producer_covers_policy_selection_and_each_input_without_changing_effective_values() {
    let bounds = ResourceBounds::default();
    let old = InputIdentity::of_content(b"old input");
    let added = InputIdentity::of_content(b"added input");
    let base = manifest(0, "base", vec![old]);
    let parents = [
        manifest(1, "first", vec![]),
        manifest(2, "second", vec![old, added]),
        manifest(1, "first", vec![old]),
    ];
    let mut identities = None;
    for order in ORDERS {
        let evaluated = ManifestMergeEvaluation::evaluate(
            Some(&base),
            &parents[order[0]],
            &[&parents[order[1]], &parents[order[2]]],
            &base,
            &bounds,
        )
        .unwrap();
        let origin = provenance(order);
        let findings = evaluated.findings(&origin, &bounds).unwrap();
        assert_eq!(findings.len(), 4);
        for record in &findings {
            assert_eq!(record.provenance(), std::slice::from_ref(&origin));
            match record.evidence() {
                MergeEvidence::PolicyEvaluation {
                    base: ancestor,
                    comparison,
                } => {
                    assert_eq!(ancestor.as_deref(), Some(base.policy()));
                    assert_eq!(comparison.disposition(), MergeSubjectDisposition::Open);
                    assert_eq!(comparison.committed(), base.policy());
                    assert_eq!(comparison.parents().len(), 2);
                }
                MergeEvidence::SelectedAnalysisEvaluation {
                    namespace,
                    base: ancestor,
                    comparison,
                } => {
                    assert_eq!(*namespace, base.selected_analysis()[0].namespace);
                    assert_eq!(ancestor.as_deref(), base.selected_analysis().first());
                    assert_eq!(comparison.disposition(), MergeSubjectDisposition::HandEdit);
                    assert_eq!(
                        comparison.committed().as_ref(),
                        base.selected_analysis().first()
                    );
                }
                MergeEvidence::InputEvaluation {
                    input,
                    base: ancestor,
                    comparison,
                } => {
                    assert!([old, added].contains(input));
                    assert_eq!(*ancestor, *input == old);
                    assert_eq!(*comparison.committed(), *input == old);
                    assert_eq!(
                        comparison.disposition(),
                        MergeSubjectDisposition::CleanChangeLost
                    );
                    assert_eq!(comparison.recomputed_record(), None);
                }
                _ => panic!("unexpected driver or entity evidence"),
            }
            let bytes = record.to_bytes_bounded(&bounds).unwrap();
            assert_eq!(MergeRecord::parse(&bytes, &bounds).unwrap(), *record);
        }
        let actual: Vec<_> = findings
            .iter()
            .map(|record| record.identity().unwrap())
            .collect();
        if let Some(expected) = &identities {
            assert_eq!(&actual, expected);
        } else {
            identities = Some(actual);
        }
        let recorded = base
            .clone()
            .with_merge_records(ManifestMergeRecords::new(findings).unwrap());
        let parsed =
            ProjectManifest::parse(&recorded.to_bytes_bounded(&bounds).unwrap(), &bounds).unwrap();
        assert_eq!(parsed.policy(), base.policy());
        assert_eq!(parsed.selected_analysis(), base.selected_analysis());
        assert_eq!(parsed.inputs(), base.inputs());
    }
}

#[test]
fn exact_manifest_records_defer_unchanged_kept_values_but_not_parent_equal_edits() {
    let bounds = ResourceBounds::default();
    let base = manifest(0, "base", vec![]);
    let first = manifest(1, "first", vec![]);
    let second = ProjectManifest::builder()
        .policy(divergent_policy(2))
        .inputs(vec![])
        .selected_analysis(
            SelectedAnalysisSet::new(vec![selected_analysis_with_minimum(
                b"evaluated namespace",
                "second",
                9,
            )])
            .unwrap(),
        )
        .build();
    let merged = ManifestMerge::merge(Some(&base), &first, &second, &bounds).unwrap();
    let deferred = ManifestMergeEvaluation::evaluate(
        Some(&base),
        &first,
        &[&second],
        merged.merged(),
        &bounds,
    )
    .unwrap();
    assert_eq!(
        deferred.findings(&merge_provenance('c'), &bounds).unwrap(),
        []
    );
    let committed = first
        .clone()
        .with_merge_records(merged.merged().merge_records().clone());
    let edited =
        ManifestMergeEvaluation::evaluate(Some(&base), &first, &[&second], &committed, &bounds)
            .unwrap();
    let findings = edited.findings(&merge_provenance('c'), &bounds).unwrap();
    assert_eq!(findings.len(), 2);
    for record in findings {
        match record.evidence() {
            MergeEvidence::PolicyEvaluation { comparison, .. } => {
                assert!(comparison.has_recomputed_record());
                assert_eq!(comparison.disposition(), MergeSubjectDisposition::HandEdit);
            }
            MergeEvidence::SelectedAnalysisEvaluation { comparison, .. } => {
                assert!(comparison.has_recomputed_record());
                assert_eq!(comparison.disposition(), MergeSubjectDisposition::HandEdit);
            }
            _ => panic!("unexpected finding"),
        }
    }
}

#[test]
fn manifest_finding_reviews_validate_recorded_choices_and_own_input_actions() {
    let bounds = ResourceBounds::default();
    let input = InputIdentity::of_content(b"lost input");
    let base = manifest(0, "base", vec![]);
    let first = manifest(1, "first", vec![input]);
    let second = ProjectManifest::builder()
        .policy(divergent_policy(2))
        .inputs(vec![])
        .selected_analysis(
            SelectedAnalysisSet::new(vec![selected_analysis_with_minimum(
                b"evaluated namespace",
                "second",
                9,
            )])
            .unwrap(),
        )
        .build();
    let evaluated =
        ManifestMergeEvaluation::evaluate(Some(&base), &first, &[&second], &base, &bounds).unwrap();
    let findings = evaluated.findings(&merge_provenance('c'), &bounds).unwrap();
    assert_eq!(findings.len(), 3);
    for record in findings {
        let actions =
            match record.evidence() {
                MergeEvidence::PolicyEvaluation { .. } => {
                    assert!(matches!(
                        merge_review(
                            record.clone(),
                            "reviewer",
                            Some(MergeResolution::Policy {
                                value: Box::new(divergent_policy(3))
                            })
                        ),
                        Err(MergeReviewError::PolicyValueNotRecorded { .. })
                    ));
                    [0, 1, 2]
                        .map(|index| MergeResolution::Policy {
                            value: Box::new(divergent_policy(index)),
                        })
                        .to_vec()
                }
                MergeEvidence::SelectedAnalysisEvaluation { .. } => {
                    let foreign = selected_analysis(b"foreign namespace", "other");
                    assert!(matches!(
                        merge_review(
                            record.clone(),
                            "reviewer",
                            Some(MergeResolution::SelectedAnalysis {
                                value: Some(Box::new(foreign))
                            })
                        ),
                        Err(MergeReviewError::SelectionNamespace { .. })
                    ));
                    let unknown = selected_analysis(b"evaluated namespace", "unknown choice");
                    assert!(matches!(
                        merge_review(
                            record.clone(),
                            "reviewer",
                            Some(MergeResolution::SelectedAnalysis {
                                value: Some(Box::new(unknown))
                            })
                        ),
                        Err(MergeReviewError::SelectionValueNotRecorded { .. })
                    ));
                    std::iter::once(MergeResolution::SelectedAnalysis { value: None })
                        .chain([("base", 4), ("first", 4), ("second", 9)].map(
                            |(author, minimum)| MergeResolution::SelectedAnalysis {
                                value: Some(Box::new(selected_analysis_with_minimum(
                                    b"evaluated namespace",
                                    author,
                                    minimum,
                                ))),
                            },
                        ))
                        .collect()
                }
                MergeEvidence::InputEvaluation { .. } => {
                    assert!(matches!(
                        EntityFile::builder()
                            .element(element(0x1000))
                            .claims([])
                            .records(vec![record.clone()])
                            .build(),
                        Err(EntityFileError::ForeignMergeRecord { found: None, .. })
                    ));
                    vec![
                        MergeResolution::Input { present: false },
                        MergeResolution::Input { present: true },
                    ]
                }
                _ => panic!("unexpected finding"),
            };
        for action in actions {
            let reviewed = merge_review(record.clone(), "reviewer", Some(action.clone())).unwrap();
            assert_eq!(reviewed.resolution(), Some(&action));
            assert_eq!(
                MergeReview::parse(&reviewed.to_bytes_bounded(&bounds).unwrap(), &bounds).unwrap(),
                reviewed
            );
        }
    }
}

#[test]
fn finding_production_checks_complete_count_and_actual_provenance_parent_count() {
    let bounds = ResourceBounds::default();
    let base = manifest(0, "base", vec![]);
    let first = manifest(1, "first", vec![]);
    let second = ProjectManifest::builder()
        .policy(divergent_policy(2))
        .inputs(vec![])
        .selected_analysis(
            SelectedAnalysisSet::new(vec![selected_analysis_with_minimum(
                b"evaluated namespace",
                "second",
                9,
            )])
            .unwrap(),
        )
        .build();
    let evaluated =
        ManifestMergeEvaluation::evaluate(Some(&base), &first, &[&second, &first], &base, &bounds)
            .unwrap();
    let error = evaluated
        .findings(&merge_provenance('c'), &bounds)
        .unwrap_err();
    let mut cause: &dyn Error = &error;
    while cause.downcast_ref::<MergeRecordError>().is_none() {
        cause = cause.source().unwrap();
    }
    assert!(matches!(
        cause.downcast_ref::<MergeRecordError>(),
        Some(MergeRecordError::EvaluationProvenanceParentCount {
            expected: 3,
            found: 2
        })
    ));
    let restricted = ResourceBounds::builder().project_record_count(1).build();
    let error = evaluated
        .findings(&provenance([0, 1, 2]), &restricted)
        .unwrap_err();
    let mut cause: &dyn Error = &error;
    while cause.downcast_ref::<ResourceBoundError>().is_none() {
        cause = cause.source().unwrap();
    }
    assert!(matches!(
        cause.downcast_ref::<ResourceBoundError>(),
        Some(ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordCount,
            limit: 1,
            attempted: 2
        })
    ));
    assert_eq!(
        evaluated
            .findings(
                &provenance([0, 1, 2]),
                &ResourceBounds::builder().project_record_count(2).build()
            )
            .unwrap()
            .len(),
        2
    );
}
