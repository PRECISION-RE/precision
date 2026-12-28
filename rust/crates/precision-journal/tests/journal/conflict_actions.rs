use crate::common::{
    Project, assert_edit, attribution, element, input, manifest_request, name_claim, person,
};
use crate::review_support::{conflicting_names, current_review, review_append};
use precision_attribution::{TrackedAttribution, TrackingLevel};
use precision_claims::*;
use precision_journal::{
    AppendOutcome, AppendRequest, ConflictReviewRequest, JournalError, ManifestEdit, Sequence,
};
use precision_project_format::{ConflictFileError, EntityFileError, RecordFileError, TreeReader};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use std::fs;

/// A human claim decided by the conflict, produced by `producer` at `version` with `evidence`.
fn asserted_by(
    subject: Element,
    value: FactValue,
    who: &TrackedAttribution,
    decision: Option<ClaimDecision>,
    producer: Producer,
    evidence: EvidenceClass,
) -> Claim {
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(subject)
            .value(value)
            .source(SourceClass::HumanDecision)
            .producer(producer)
            .attribution(who.clone())
            .evidence(evidence)
            .maybe_decision(decision)
            .build()
            .unwrap(),
    )
}
fn asserted(
    subject: Element,
    value: FactValue,
    who: &TrackedAttribution,
    decision: Option<ClaimDecision>,
) -> Claim {
    asserted_by(
        subject,
        value,
        who,
        decision,
        producer("resolution-test", "1"),
        EvidenceClass::Exact,
    )
}
fn producer(name: &str, version: &str) -> Producer {
    Producer::builder()
        .name(ProducerName::new(name).unwrap())
        .version(ProducerVersion::new(version).unwrap())
        .build()
}
/// A Claims action deciding `values` for the review's conflict, as the given producer and evidence class.
fn claim_action_by(
    review: &ConflictReviewRequest,
    who: &TrackedAttribution,
    values: Vec<FactValue>,
    producer: &Producer,
    evidence: EvidenceClass,
) -> ConflictResolutionAction {
    let decision = ClaimDecision::builder()
        .conflict(review.conflict().id())
        .maybe_member(review.conflict().member())
        .predecessors(review.conflict().claims().to_vec())
        .build()
        .unwrap();
    ConflictResolutionAction::Claims {
        claims: values
            .into_iter()
            .map(|value| {
                asserted_by(
                    review.conflict().fact().element(),
                    value,
                    who,
                    Some(decision.clone()),
                    producer.clone(),
                    evidence,
                )
            })
            .collect(),
    }
}
fn claim_action(
    review: &ConflictReviewRequest,
    who: &TrackedAttribution,
    values: Vec<FactValue>,
) -> ConflictResolutionAction {
    claim_action_by(
        review,
        who,
        values,
        &producer("resolution-test", "1"),
        EvidenceClass::Exact,
    )
}
fn resolving(
    review: &ConflictReviewRequest,
    action: ConflictResolutionAction,
) -> ConflictReviewRequest {
    ConflictReviewRequest::builder()
        .conflict(review.conflict().clone())
        .policy(review.policy().clone())
        .resolution(action)
        .build()
}
fn picked(
    project: &Project,
    review: &ConflictReviewRequest,
    who: &TrackedAttribution,
) -> ConflictResolutionAction {
    let original = project
        .journal
        .entity(review.conflict().fact().element())
        .unwrap();
    claim_action(
        review,
        who,
        vec![original.claims()[0].content().value().clone()],
    )
}
fn empty_policy(
    review: &ConflictReviewRequest,
    who: &TrackedAttribution,
) -> ConflictResolutionAction {
    ConflictResolutionAction::Policy {
        decision: PolicyOverride::builder()
            .target(OverrideTarget::Fact {
                fact: review.conflict().fact(),
            })
            .policy(
                KindPolicy::builder()
                    .combiner(review.policy().combiner())
                    .ranking(vec![])
                    .build(),
            )
            .decided_by(who.clone())
            .build(),
    }
}

/// Appends `request` and returns what the completed append reports.
fn appended(project: &Project, request: &AppendRequest) -> AppendOutcome {
    project
        .journal
        .append(request)
        .unwrap()
        .continue_value()
        .expect("append completed")
}

/// Reverts the entry of `sequence` alone.
fn revert(project: &Project, sequence: u64) {
    project
        .journal
        .revert(Sequence::new(sequence), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
}

#[test]
fn claim_action_and_full_review_commit_once_restore_and_repeat_after_restart() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let project = conflicting_names(ResourceBounds::default());
        let expected = current_review(&project);
        let before = project.journal.entity(element(0x1000)).unwrap();
        let who = attribution(level, "cli", "reviewer");
        let action = picked(&project, &expected, &who);
        let request = review_append(&resolving(&expected, action.clone()), who.clone());
        assert_eq!(
            appended(&project, &request),
            AppendOutcome::Committed {
                sequence: Sequence::new(2)
            }
        );
        let after = project.journal.entity(element(0x1000)).unwrap();
        let history = project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap();
        assert_eq!(history.acknowledgements().len(), 1);
        let review = &history.acknowledgements()[0];
        assert_eq!(review.claims(), before.claims());
        assert_eq!(review.reviewed_by(), &who);
        assert_eq!(review.resolution(), Some(&action));
        assert_eq!(after.claims().len(), 3);
        for original in before.claims() {
            assert!(after.claims().contains(original));
        }
        assert_eq!(
            project
                .journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed")
                .resolution()
                .conflicts(),
            []
        );
        assert_eq!(appended(&project, &request), AppendOutcome::Unchanged);
        assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
        let project = project.reopened();
        assert_eq!(project.journal.entity(element(0x1000)).unwrap(), after);
        assert_eq!(
            project
                .journal
                .conflict_file(expected.conflict().id())
                .unwrap(),
            history
        );
        revert(&project, 2);
        assert_eq!(project.journal.entity(element(0x1000)).unwrap(), before);
        assert_eq!(current_review(&project), expected);
        assert!(
            project
                .journal
                .conflict_file(expected.conflict().id())
                .unwrap()
                .is_empty()
        );
        revert(&project, 3);
        assert_eq!(project.journal.entity(element(0x1000)).unwrap(), after);
        assert_eq!(
            project
                .journal
                .conflict_file(expected.conflict().id())
                .unwrap(),
            history
        );
        assert_eq!(appended(&project, &request), AppendOutcome::Unchanged);
        assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(4));
    }
}

#[test]
fn policy_action_keeps_unrelated_overrides_original_claims_and_atomic_history() {
    let project = conflicting_names(ResourceBounds::default());
    let who = attribution(TrackingLevel::Complete, "cli", "reviewer");
    let unrelated = PolicyOverride::builder()
        .target(OverrideTarget::Kind {
            kind: FactKind::NoReturn,
        })
        .policy(
            KindPolicy::builder()
                .combiner(Policy::default().base(FactKind::NoReturn).combiner())
                .ranking(vec![])
                .build(),
        )
        .decided_by(person())
        .build();
    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::override_policy(unrelated.clone())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let expected = current_review(&project);
    let before_manifest = project.journal.manifest().unwrap();
    let before = project.journal.entity(element(0x1000)).unwrap();
    let action = empty_policy(&expected, &who);
    let request = review_append(&resolving(&expected, action.clone()), who.clone());
    project
        .journal
        .append(&request)
        .unwrap()
        .continue_value()
        .expect("append completed");
    let after_manifest = project.journal.manifest().unwrap();
    let history = project
        .journal
        .conflict_file(expected.conflict().id())
        .unwrap();
    assert_eq!(project.journal.entity(element(0x1000)).unwrap(), before);
    assert!(after_manifest.policy().overrides().contains(&unrelated));
    assert_eq!(history.acknowledgements()[0].policy(), expected.policy());
    assert_eq!(history.acknowledgements()[0].resolution(), Some(&action));
    assert_eq!(
        project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed")
            .resolution()
            .conflicts(),
        []
    );
    assert_eq!(
        project
            .journal
            .append(&request)
            .unwrap()
            .continue_value()
            .expect("append completed"),
        AppendOutcome::Unchanged
    );
    let project = project.reopened();
    assert_eq!(project.journal.manifest().unwrap(), after_manifest);
    assert_eq!(
        project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap(),
        history
    );
    project
        .journal
        .revert(Sequence::new(3), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(project.journal.manifest().unwrap(), before_manifest);
    assert_eq!(current_review(&project), expected);
    project
        .journal
        .revert(Sequence::new(4), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(project.journal.manifest().unwrap(), after_manifest);
    assert_eq!(
        project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap(),
        history
    );
}

#[test]
fn invalid_or_changed_actions_roll_back_every_offered_edit() {
    let project = conflicting_names(ResourceBounds::default());
    let expected = current_review(&project);
    let who = attribution(TrackingLevel::Complete, "cli", "reviewer");
    let original = project.journal.entity(element(0x1000)).unwrap();
    let automatic = name_claim(0x1000, "automatic", SourceClass::AnalysisHeuristic);
    let invalid = resolving(
        &expected,
        ConflictResolutionAction::Claims {
            claims: vec![automatic],
        },
    );
    let extra = name_claim(0x2000, "unwritten", SourceClass::HumanDecision);
    let request = AppendRequest::builder()
        .attribution(who.clone())
        .edits(vec![assert_edit(&extra)])
        .reviews(vec![invalid])
        .build();
    assert!(
        matches!(project.journal.append(&request),Err(JournalError::ConflictReviewEvidence(source)) if matches!(*source,ConflictAcknowledgementError::Resolution(ConflictResolutionError::ClaimNotHuman{..})))
    );
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
    assert!(project.journal.entity(element(0x2000)).unwrap().is_empty());
    let action = picked(&project, &expected, &who);
    let changed = PolicyOverride::builder()
        .target(OverrideTarget::Fact {
            fact: expected.conflict().fact(),
        })
        .policy(
            KindPolicy::builder()
                .combiner(expected.policy().combiner())
                .ranking(vec![RankEntry::any(SourceClass::DebugInformation)])
                .build(),
        )
        .decided_by(person())
        .build();
    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::override_policy(changed)],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let request = review_append(&resolving(&expected, action), who);
    assert!(matches!(
        project.journal.append(&request),
        Err(JournalError::ConflictReviewChanged { .. })
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
    assert_eq!(project.journal.entity(element(0x1000)).unwrap(), original);
    assert!(
        project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn concurrent_distinct_resolutions_admit_one_examined_preimage() {
    let project = conflicting_names(ResourceBounds::default());
    let expected = current_review(&project);
    let original = project.journal.entity(element(0x1000)).unwrap();
    let mut results = Vec::new();
    std::thread::scope(|threads| {
        let mut handles = Vec::new();
        for (index, claim) in original.claims().iter().enumerate() {
            let who = attribution(TrackingLevel::Complete, "cli", &format!("reviewer-{index}"));
            let action = claim_action(&expected, &who, vec![claim.content().value().clone()]);
            let append = review_append(&resolving(&expected, action), who);
            let journal = &project.journal;
            handles.push(threads.spawn(move || journal.append(&append)));
        }
        results.extend(handles.into_iter().map(|handle| handle.join().unwrap()));
    });
    assert_eq!(
        results
            .iter()
            .filter(|outcome| matches!(
                outcome,
                Ok(std::ops::ControlFlow::Continue(
                    AppendOutcome::Committed { .. }
                ))
            ))
            .count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|outcome| matches!(outcome, Err(JournalError::UnknownConflict { .. })))
            .count(),
        1
    );
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
    assert_eq!(
        project
            .journal
            .entity(element(0x1000))
            .unwrap()
            .claims()
            .len(),
        3
    );
    assert_eq!(
        project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap()
            .acknowledgements()
            .len(),
        1
    );
}

#[test]
fn entity_and_review_growth_refusals_leave_actions_and_history_unwritten() {
    let bounds = ResourceBounds::builder().project_record_count(2).build();
    let project = conflicting_names(bounds);
    let expected = current_review(&project);
    let before = project.journal.entity(element(0x1000)).unwrap();
    let who = attribution(TrackingLevel::Complete, "cli", "reviewer");
    let request = review_append(
        &resolving(&expected, picked(&project, &expected, &who)),
        who.clone(),
    );
    assert!(matches!(
        project.journal.append(&request),
        Err(JournalError::EntityFile(EntityFileError::Bound(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordCount,
                ..
            }
        )))
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
    assert_eq!(project.journal.entity(element(0x1000)).unwrap(), before);
    assert!(
        project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap()
            .is_empty()
    );
    for author in ["alice", "bob"] {
        project
            .journal
            .append(&review_append(
                &expected,
                attribution(TrackingLevel::Complete, "cli", author),
            ))
            .unwrap()
            .continue_value()
            .expect("append completed");
    }
    let before_manifest = project.journal.manifest().unwrap();
    let before_history = project
        .journal
        .conflict_file(expected.conflict().id())
        .unwrap();
    let extra = name_claim(0x2000, "unwritten", SourceClass::HumanDecision);
    let request = AppendRequest::builder()
        .attribution(who.clone())
        .edits(vec![assert_edit(&extra)])
        .reviews(vec![resolving(&expected, empty_policy(&expected, &who))])
        .build();
    assert!(matches!(
        project.journal.append(&request),
        Err(JournalError::ConflictFile(ConflictFileError::File(
            RecordFileError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordCount,
                ..
            })
        )))
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(3));
    assert_eq!(project.journal.manifest().unwrap(), before_manifest);
    assert_eq!(
        project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap(),
        before_history
    );
    assert!(project.journal.entity(element(0x2000)).unwrap().is_empty());
    let project = project.reopened_with_bounds(ResourceBounds::default());
    project
        .journal
        .append(&request)
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(
        project.journal.entity(element(0x2000)).unwrap().claims(),
        [extra]
    );
    assert_eq!(
        project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap()
            .acknowledgements()
            .len(),
        3
    );
}

#[test]
fn absent_conflicts_require_exact_retained_action_evidence_and_actual_reviewer() {
    let project = conflicting_names(ResourceBounds::default());
    let expected = current_review(&project);
    let who = attribution(TrackingLevel::Complete, "cli", "alice");
    let action = picked(&project, &expected, &who);
    let request = review_append(&resolving(&expected, action.clone()), who.clone());
    project
        .journal
        .append(&request)
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(
        project
            .journal
            .append(&request)
            .unwrap()
            .continue_value()
            .expect("append completed"),
        AppendOutcome::Unchanged
    );
    assert!(matches!(
        project
            .journal
            .append(&review_append(&expected, who.clone())),
        Err(JournalError::UnknownConflict { .. })
    ));
    let other = attribution(TrackingLevel::Complete, "cli", "bob");
    let different = picked(&project, &expected, &other);
    assert!(matches!(
        project
            .journal
            .append(&review_append(&resolving(&expected, different), other)),
        Err(JournalError::UnknownConflict { .. })
    ));
    let different = empty_policy(&expected, &who);
    assert!(matches!(
        project.journal.append(&review_append(
            &resolving(&expected, different),
            who.clone()
        )),
        Err(JournalError::UnknownConflict { .. })
    ));
    let ConflictResolutionAction::Claims { mut claims } = action else {
        panic!("claim action required")
    };
    claims.push(claims[0].clone());
    let duplicate = review_append(
        &resolving(&expected, ConflictResolutionAction::Claims { claims }),
        who,
    );
    assert_eq!(
        project
            .journal
            .append(&duplicate)
            .unwrap()
            .continue_value()
            .expect("append completed"),
        AppendOutcome::Unchanged
    );
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
}

#[cfg(feature = "fault-injection")]
#[test]
fn interrupted_publication_replays_claim_and_review_actions_together() {
    use precision_cut_points::CutAt;
    use precision_journal::constants::{
        JOURNAL_COMMITTED_BEFORE_MATERIALIZATION, MATERIALIZATION_PARTIAL,
    };
    use std::sync::Arc;
    for point in [
        JOURNAL_COMMITTED_BEFORE_MATERIALIZATION,
        MATERIALIZATION_PARTIAL,
    ] {
        let mut project = conflicting_names(ResourceBounds::default());
        let expected = current_review(&project);
        let who = attribution(TrackingLevel::Complete, "cli", "reviewer");
        let action = picked(&project, &expected, &who);
        let request = review_append(&resolving(&expected, action.clone()), who);
        let hook = Arc::new(CutAt::new(point));
        project.journal = project.journal.with_cut_hook(hook.clone());
        assert!(matches!(
            project.journal.append(&request),
            Err(JournalError::Cut(_))
        ));
        assert_eq!(hook.hits(), 1);
        let project = project.reopened();
        let report = project
            .recover()
            .unwrap()
            .continue_value()
            .expect("recovery completed");
        assert_eq!(report.replayed(), [Sequence::new(2)]);
        let file = project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap();
        assert_eq!(file.acknowledgements()[0].resolution(), Some(&action));
        assert_eq!(
            project
                .journal
                .entity(element(0x1000))
                .unwrap()
                .claims()
                .len(),
            3
        );
        assert_eq!(
            std::fs::read(project.root().join(file.path().relative_path())).unwrap(),
            file.to_bytes().unwrap()
        );
        assert_eq!(
            project
                .journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed")
                .resolution()
                .conflicts(),
            []
        );
        assert_eq!(
            project
                .journal
                .append(&request)
                .unwrap()
                .continue_value()
                .expect("append completed"),
            AppendOutcome::Unchanged
        );
    }
}

#[test]
fn member_actions_change_only_the_examined_target_and_preserve_other_contests() {
    use precision_binary_model::{StageAddress, VirtualAddress};
    let first = StageAddress::RuntimeImage(VirtualAddress::new(0x2000));
    let second = StageAddress::RuntimeImage(VirtualAddress::new(0x3000));
    let common = StageAddress::RuntimeImage(VirtualAddress::new(0x4000));
    for switch in [false, true] {
        let project = Project::new();
        let who = attribution(TrackingLevel::Complete, "cli", "reviewer");
        let originals = [[first, common], [second, common]].map(|members| {
            let targets = SetAssertion::builder()
                .members(members.into())
                .extent(SetExtent::Closed)
                .build();
            let value = if switch {
                FactValue::SwitchTargets { targets }
            } else {
                FactValue::CallTargets { targets }
            };
            asserted(element(0x1000), value, &who, None)
        });
        project
            .journal
            .append(
                &AppendRequest::builder()
                    .attribution(who.clone())
                    .edits(originals.iter().map(assert_edit).collect())
                    .manifest_edits(vec![ManifestEdit::add_input(input())])
                    .build(),
            )
            .unwrap()
            .continue_value()
            .expect("append completed");
        let expected = current_review(&project);
        assert_eq!(
            project
                .journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed")
                .resolution()
                .conflicts()
                .len(),
            2
        );
        let negative = SetAssertion::builder()
            .members(std::collections::BTreeSet::default())
            .extent(SetExtent::Closed)
            .build();
        let value = if switch {
            FactValue::SwitchTargets { targets: negative }
        } else {
            FactValue::CallTargets { targets: negative }
        };
        let request = review_append(
            &resolving(&expected, claim_action(&expected, &who, vec![value])),
            who,
        );
        project
            .journal
            .append(&request)
            .unwrap()
            .continue_value()
            .expect("append completed");
        let snapshot = project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed");
        let resolved = snapshot.resolution();
        assert_eq!(resolved.conflicts().len(), 1);
        assert_ne!(
            resolved.conflicts()[0].member(),
            expected.conflict().member()
        );
        let after = project.journal.entity(element(0x1000)).unwrap();
        for original in originals {
            assert!(after.claims().contains(&original));
        }
        assert_eq!(
            project
                .journal
                .append(&request)
                .unwrap()
                .continue_value()
                .expect("append completed"),
            AppendOutcome::Unchanged
        );
        assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
    }
}

#[test]
fn structural_actions_retain_all_original_subjects_and_real_remaining_constraints() {
    use precision_binary_model::{StageAddress, StageRange, VirtualAddress};
    for length in [8, 16] {
        let project = Project::new();
        let who = attribution(TrackingLevel::Complete, "cli", "reviewer");
        let originals = [0x1000, 0x1008].map(|address| {
            let body = FunctionBody::new(vec![
                StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(address)), 16)
                    .unwrap(),
            ])
            .unwrap();
            asserted(
                element(address),
                FactValue::FunctionBoundaries { body },
                &who,
                None,
            )
        });
        project
            .journal
            .append(
                &AppendRequest::builder()
                    .attribution(who.clone())
                    .edits(originals.iter().map(assert_edit).collect())
                    .manifest_edits(vec![ManifestEdit::add_input(input())])
                    .build(),
            )
            .unwrap()
            .continue_value()
            .expect("append completed");
        let expected = current_review(&project);
        assert_eq!(expected.conflict().fact().element(), element(0x1000));
        let body = FunctionBody::new(vec![
            StageRange::new(
                StageAddress::RuntimeImage(VirtualAddress::new(0x1000)),
                length,
            )
            .unwrap(),
        ])
        .unwrap();
        let action = claim_action(
            &expected,
            &who,
            vec![FactValue::FunctionBoundaries { body }],
        );
        let request = review_append(&resolving(&expected, action.clone()), who);
        appended(&project, &request);
        let history = project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap();
        assert_eq!(history.acknowledgements()[0].claims().len(), 2);
        assert_eq!(history.acknowledgements()[0].resolution(), Some(&action));
        for original in &originals {
            assert!(
                project
                    .journal
                    .entity(original.content().element())
                    .unwrap()
                    .claims()
                    .contains(original)
            );
        }
        let snapshot = project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed");
        let resolved = snapshot.resolution();
        if length == 8 {
            assert_eq!(resolved.conflicts(), []);
        } else {
            assert_eq!(resolved.conflicts().len(), 1);
            assert!(resolved.conflicts()[0].constraint().is_some());
            assert_ne!(resolved.conflicts()[0].id(), expected.conflict().id());
        }
        assert_eq!(appended(&project, &request), AppendOutcome::Unchanged);
        revert(&project, 2);
        assert_eq!(current_review(&project), expected);
        for original in &originals {
            assert_eq!(
                project
                    .journal
                    .entity(original.content().element())
                    .unwrap()
                    .claims(),
                std::slice::from_ref(original)
            );
        }
    }
}

/// Records `retained` on the conflict, then restores the entity file outside the project.
///
/// The conflict is current again at the same review revision, and the acknowledgement keeps `retained`.
fn current_again_with_retained(
    project: &Project,
    expected: &ConflictReviewRequest,
    retained: ConflictResolutionAction,
    who: &TrackedAttribution,
) {
    let before_resolution = project.read_file(0x1000).unwrap();
    project
        .journal
        .append(&review_append(&resolving(expected, retained), who.clone()))
        .unwrap()
        .continue_value()
        .expect("append completed");
    fs::write(project.file_of(0x1000), before_resolution).unwrap();
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    assert!(matches!(
        project
            .journal
            .import_external(&tree, None, person())
            .unwrap()
            .continue_value()
            .expect("import completed"),
        AppendOutcome::Committed { .. }
    ));
}

#[test]
fn a_repeat_matches_the_retained_resolution_up_to_the_producer_version() {
    let who = attribution(TrackingLevel::Complete, "cli", "reviewer");
    let earlier = || producer("resolution-test", "earlier-product-version");
    for (name, version, evidence, repeats) in [
        ("resolution-test", "1", EvidenceClass::Exact, true),
        ("foreign-operations", "1", EvidenceClass::Exact, false),
        ("resolution-test", "1", EvidenceClass::Unanchored, false),
    ] {
        let project = conflicting_names(ResourceBounds::default());
        let expected = current_review(&project);
        let value = project.journal.entity(element(0x1000)).unwrap().claims()[0]
            .content()
            .value()
            .clone();
        let retained = claim_action_by(
            &expected,
            &who,
            vec![value.clone()],
            &earlier(),
            EvidenceClass::Exact,
        );
        current_again_with_retained(&project, &expected, retained, &who);
        let history = project
            .journal
            .conflict_file(expected.conflict().id())
            .unwrap();
        let offered = claim_action_by(
            &expected,
            &who,
            vec![value],
            &producer(name, version),
            evidence,
        );
        let outcome = project
            .journal
            .append(&review_append(&resolving(&expected, offered), who.clone()))
            .unwrap()
            .continue_value()
            .expect("append completed");
        if repeats {
            assert_eq!(outcome, AppendOutcome::Unchanged);
            assert_eq!(
                project
                    .journal
                    .conflict_file(expected.conflict().id())
                    .unwrap(),
                history
            );
        } else {
            assert!(matches!(outcome, AppendOutcome::Committed { .. }));
        }
    }
}
