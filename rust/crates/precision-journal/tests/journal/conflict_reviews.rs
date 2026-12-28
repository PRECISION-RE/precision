use crate::common::{
    Project, assert_edit, attribution, element, input, manifest_request, name_claim, person,
};
use crate::review_support::{conflicting_names, current_review, review_append};
use precision_attribution::TrackingLevel;
use precision_claims::{
    Claim, ClaimContent, ClaimDecision, Combiner, ConflictOutcome, KindPolicy, RankEntry,
    SourceClass,
};
use precision_journal::{
    AppendOutcome, AppendRequest, ConflictReviewRequest, JournalError, ManifestEdit, Sequence,
};
use precision_project_format::{ConflictFileError, RecordFileError};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

fn changed_policy(project: &Project) -> precision_claims::Policy {
    let review = current_review(project);
    project
        .journal
        .manifest()
        .unwrap()
        .policy()
        .clone()
        .with_override(
            precision_claims::PolicyOverride::builder()
                .target(precision_claims::OverrideTarget::Fact {
                    fact: review.conflict().fact(),
                })
                .policy(
                    KindPolicy::builder()
                        .combiner(Combiner::PrimaryWithAliases)
                        .ranking(vec![RankEntry::any(SourceClass::DebugInformation)])
                        .build(),
                )
                .decided_by(person())
                .build(),
        )
        .unwrap()
}

#[test]
fn current_reviews_capture_complete_claims_tracking_and_idempotent_receipts() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let project = conflicting_names(ResourceBounds::default());
        let review = current_review(&project);
        let before = project.journal.entity(element(0x1000)).unwrap();
        let who = attribution(level, "cli", "alice");
        let append = review_append(&review, who.clone());
        assert_eq!(append.reviews(), std::slice::from_ref(&review));
        assert_eq!(
            project
                .journal
                .append(&append)
                .unwrap()
                .continue_value()
                .expect("append completed")
                .sequence(),
            Some(Sequence::new(2))
        );
        let file = project
            .journal
            .conflict_file(review.conflict().id())
            .unwrap();
        assert_eq!(file.acknowledgements().len(), 1);
        let acknowledgement = &file.acknowledgements()[0];
        assert_eq!(acknowledgement.conflict(), review.conflict());
        assert_eq!(acknowledgement.policy(), review.policy());
        assert_eq!(acknowledgement.claims(), before.claims());
        assert_eq!(acknowledgement.reviewed_by(), &who);
        assert_eq!(project.journal.entity(element(0x1000)).unwrap(), before);
        assert_eq!(
            project.journal.append(&append).unwrap(),
            std::ops::ControlFlow::Continue(AppendOutcome::Unchanged)
        );
        assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
        let project = project.reopened();
        assert_eq!(
            project
                .journal
                .conflict_file(review.conflict().id())
                .unwrap(),
            file
        );
        project
            .journal
            .revert(Sequence::new(2), None, person())
            .unwrap()
            .continue_value()
            .expect("revert completed");
        assert!(
            project
                .journal
                .conflict_file(review.conflict().id())
                .unwrap()
                .is_empty()
        );
        project
            .journal
            .revert(Sequence::new(3), None, person())
            .unwrap()
            .continue_value()
            .expect("revert completed");
        assert_eq!(
            project
                .journal
                .conflict_file(review.conflict().id())
                .unwrap(),
            file
        );
    }
}

#[test]
fn changed_policy_and_changed_evidence_are_refused_without_a_durable_review() {
    let project = conflicting_names(ResourceBounds::default());
    let original = current_review(&project);
    let modified_conflict = precision_claims::Conflict::builder()
        .id(original.conflict().id())
        .fact(original.conflict().fact())
        .category(original.conflict().category())
        .outcome(ConflictOutcome::Chosen {
            claims: vec![original.conflict().claims()[0]],
        })
        .claims(original.conflict().claims().to_vec())
        .build();
    let modified = ConflictReviewRequest::builder()
        .conflict(modified_conflict)
        .policy(original.policy().clone())
        .build();
    assert!(matches!(
        project.journal.append(&review_append(&modified, person())),
        Err(JournalError::ConflictReviewChanged { .. })
    ));
    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::set_policy(changed_policy(&project))],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(current_review(&project).conflict(), original.conflict());
    assert!(matches!(
        project.journal.append(&review_append(&original, person())),
        Err(JournalError::ConflictReviewChanged { .. })
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
    assert!(
        project
            .journal
            .conflict_file(original.conflict().id())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn disappearing_conflicts_have_a_distinct_refusal_and_invalid_batches_write_nothing() {
    let project = conflicting_names(ResourceBounds::default());
    let original = current_review(&project);
    let participant = original.conflict().claims()[0];
    let retract = precision_journal::EntityEdit::new(
        element(0x1000),
        vec![precision_journal::ClaimEdit::retract(participant)],
    );
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(vec![retract])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    let new_claim = name_claim(0x2000, "unwritten", SourceClass::HumanDecision);
    let refused = AppendRequest::builder()
        .attribution(person())
        .edits(vec![assert_edit(&new_claim)])
        .reviews(vec![original.clone()])
        .build();
    assert!(matches!(
        project.journal.append(&refused),
        Err(JournalError::UnknownConflict { .. })
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
    assert!(project.journal.entity(element(0x2000)).unwrap().is_empty());
    assert!(
        project
            .journal
            .conflict_file(original.conflict().id())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn concurrent_distinct_reviewers_are_retained_without_read_then_write_loss() {
    let project = conflicting_names(ResourceBounds::default());
    let original = current_review(&project);
    std::thread::scope(|threads| {
        for index in 0..8 {
            let append = review_append(
                &original,
                attribution(TrackingLevel::Complete, "cli", &format!("reviewer-{index}")),
            );
            let journal = &project.journal;
            threads.spawn(move || journal.append(&append).unwrap());
        }
    });
    let file = project
        .journal
        .conflict_file(original.conflict().id())
        .unwrap();
    assert_eq!(file.acknowledgements().len(), 8);
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(9));
    assert_eq!(
        project
            .journal
            .entity(element(0x1000))
            .unwrap()
            .claims()
            .len(),
        2
    );
    let project = project.reopened();
    assert_eq!(
        project
            .journal
            .conflict_file(original.conflict().id())
            .unwrap(),
        file
    );
}

#[test]
fn policy_races_either_keep_the_reviewed_preimage_or_refuse_the_changed_policy() {
    let project = conflicting_names(ResourceBounds::default());
    let original = current_review(&project);
    let append = review_append(&original, person());
    let policy = manifest_request(
        person(),
        vec![ManifestEdit::set_policy(changed_policy(&project))],
    );
    let barrier = std::sync::Barrier::new(2);
    let acknowledgement = std::thread::scope(|threads| {
        let journal = &project.journal;
        let ready = &barrier;
        let writer = threads.spawn(move || {
            ready.wait();
            journal
                .append(&policy)
                .unwrap()
                .continue_value()
                .expect("append completed");
        });
        barrier.wait();
        let outcome = project.journal.append(&append);
        writer.join().unwrap();
        outcome
    });
    let file = project
        .journal
        .conflict_file(original.conflict().id())
        .unwrap();
    match acknowledgement {
        Ok(std::ops::ControlFlow::Continue(AppendOutcome::Committed { .. })) => {
            assert_eq!(file.acknowledgements().len(), 1);
            assert_eq!(file.acknowledgements()[0].policy(), original.policy());
            let now = current_review(&project);
            assert!(!file.acknowledgements()[0].applies_to(now.conflict(), now.policy()));
        }
        Err(JournalError::ConflictReviewChanged { .. }) => assert!(file.is_empty()),
        other => panic!("unexpected transactional review outcome: {other:?}"),
    }
}

#[test]
fn cumulative_review_bounds_roll_back_combined_claim_edits_and_remain_usable() {
    let project = conflicting_names(ResourceBounds::builder().project_record_count(2).build());
    let original = current_review(&project);
    for author in ["alice", "bob"] {
        project
            .journal
            .append(&review_append(
                &original,
                attribution(TrackingLevel::Complete, "cli", author),
            ))
            .unwrap()
            .continue_value()
            .expect("append completed");
    }
    let file = project
        .journal
        .conflict_file(original.conflict().id())
        .unwrap();
    let new_claim = name_claim(0x2000, "unwritten", SourceClass::HumanDecision);
    let refused = AppendRequest::builder()
        .attribution(attribution(TrackingLevel::Complete, "cli", "carol"))
        .edits(vec![assert_edit(&new_claim)])
        .reviews(vec![original.clone()])
        .build();
    assert!(matches!(
        project.journal.append(&refused),
        Err(JournalError::ConflictFile(ConflictFileError::File(
            RecordFileError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordCount,
                ..
            })
        )))
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(3));
    assert_eq!(
        project
            .journal
            .conflict_file(original.conflict().id())
            .unwrap(),
        file
    );
    assert!(project.journal.entity(element(0x2000)).unwrap().is_empty());
    assert_eq!(
        project
            .journal
            .append(&review_append(
                &original,
                attribution(TrackingLevel::Complete, "cli", "alice")
            ))
            .unwrap(),
        std::ops::ControlFlow::Continue(AppendOutcome::Unchanged)
    );
}

#[test]
fn combined_reviews_and_policy_edits_capture_the_original_preimage_atomically() {
    let project = conflicting_names(ResourceBounds::default());
    let original = current_review(&project);
    let before = project.journal.entity(element(0x1000)).unwrap();
    let append = AppendRequest::builder()
        .attribution(person())
        .edits(Vec::new())
        .reviews(vec![original.clone()])
        .manifest_edits(vec![ManifestEdit::set_policy(changed_policy(&project))])
        .build();
    assert_eq!(
        project
            .journal
            .append(&append)
            .unwrap()
            .continue_value()
            .expect("append completed")
            .sequence(),
        Some(Sequence::new(2))
    );
    let entry = project.journal.entry(Sequence::new(2)).unwrap().unwrap();
    assert_eq!(entry.conflicts().len(), 1);
    assert!(entry.manifest().is_some());
    assert_eq!(
        entry.conflicts()[0]
            .after_file()
            .unwrap()
            .acknowledgements()[0]
            .claims(),
        before.claims()
    );
    assert_eq!(
        entry.conflicts()[0]
            .after_file()
            .unwrap()
            .acknowledgements()[0]
            .policy(),
        original.policy()
    );
    project
        .journal
        .revert(Sequence::new(2), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(current_review(&project), original);
    assert!(
        project
            .journal
            .conflict_file(original.conflict().id())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn structural_reviews_capture_participants_from_every_original_fact() {
    use precision_binary_model::{StageAddress, StageRange, VirtualAddress};
    use precision_claims::{Claim, ClaimContent, FactValue, FunctionBody};

    let project = Project::new();
    let mut claims = [0x1000, 0x1008].map(|address| {
        let original = name_claim(address, "template", SourceClass::HumanDecision);
        Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(element(address))
                .value(FactValue::FunctionBoundaries {
                    body: FunctionBody::new(vec![
                        StageRange::new(
                            StageAddress::RuntimeImage(VirtualAddress::new(address)),
                            16,
                        )
                        .unwrap(),
                    ])
                    .unwrap(),
                })
                .source(original.content().source())
                .producer(original.content().producer().clone())
                .attribution(original.content().attribution().clone())
                .evidence(original.content().evidence())
                .build()
                .unwrap(),
        )
    });
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(claims.iter().map(assert_edit).collect())
                .manifest_edits(vec![ManifestEdit::add_input(input())])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    let review = current_review(&project);
    claims.sort_by_key(Claim::id);
    assert_eq!(review.conflict().claims(), claims.map(|claim| claim.id()));
    project
        .journal
        .append(&review_append(&review, person()))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let file = project
        .journal
        .conflict_file(review.conflict().id())
        .unwrap();
    assert_eq!(file.acknowledgements().len(), 1);
    let participants = file.acknowledgements()[0].claims();
    assert_eq!(participants.len(), 2);
    assert_ne!(
        participants[0].content().fact(),
        participants[1].content().fact()
    );
    for claim in participants {
        assert_eq!(
            project
                .journal
                .entity(claim.content().element())
                .unwrap()
                .claims(),
            std::slice::from_ref(claim),
        );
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
        [review.conflict().clone()]
    );
}

#[test]
fn a_review_record_above_the_record_size_is_refused_and_names_its_conflict() {
    let project = conflicting_names(ResourceBounds::default());
    let original = current_review(&project);
    let who = attribution(TrackingLevel::Complete, "cli", "alice");
    project
        .journal
        .append(&review_append(&original, who.clone()))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let file = project
        .journal
        .conflict_file(original.conflict().id())
        .unwrap();
    let record_bytes = u64::try_from(
        precision_project_format::encode_record(&file.acknowledgements()[0])
            .unwrap()
            .len(),
    )
    .unwrap();
    let limit = record_bytes - 1;
    let small = conflicting_names(
        ResourceBounds::builder()
            .project_record_size_bytes(limit)
            .build(),
    );
    let small_review = current_review(&small);
    let before = small.journal.last_sequence().unwrap();
    let failure = small
        .journal
        .append(&review_append(&small_review, who))
        .unwrap_err();
    assert!(matches!(
        failure,
        JournalError::ConflictReviewRecordTooLarge {
            conflict,
            source: ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordSize,
                limit: refused_limit,
                attempted,
            },
        } if conflict == small_review.conflict().id()
            && refused_limit == limit
            && attempted == record_bytes
    ));
    assert_eq!(small.journal.last_sequence().unwrap(), before);
}

/// Characters of the name of the decision claim, large enough to exceed the record bound below.
const LONG_NAME_CHARACTERS: usize = 900;

fn with_decision(claim: &Claim, decision: ClaimDecision) -> Claim {
    let content = claim.content();
    let rebuilt = ClaimContent::builder()
        .bounds(&ResourceBounds::default())
        .element(content.element())
        .value(content.value().clone())
        .source(content.source())
        .producer(content.producer().clone())
        .attribution(content.attribution().clone())
        .evidence(content.evidence())
        .maybe_decision(Some(decision))
        .build()
        .unwrap();
    Claim::new(rebuilt)
}

#[test]
fn a_decision_claim_above_the_record_size_is_refused_and_names_the_claim() {
    let limit = 1024;
    let project = conflicting_names(
        ResourceBounds::builder()
            .project_record_size_bytes(limit)
            .build(),
    );
    let conflict = current_review(&project).conflict().id();
    let anchor = name_claim(0x2100, "anchor", SourceClass::HumanDecision).id();
    let decision = ClaimDecision::builder()
        .conflict(conflict)
        .predecessors(vec![anchor])
        .build()
        .unwrap();
    let long_name = "x".repeat(LONG_NAME_CHARACTERS);
    let claim = with_decision(
        &name_claim(0x2000, &long_name, SourceClass::HumanDecision),
        decision,
    );
    let request = AppendRequest::builder()
        .attribution(attribution(TrackingLevel::Complete, "cli", "carol"))
        .edits(vec![assert_edit(&claim)])
        .build();
    let before = project.journal.last_sequence().unwrap();
    let failure = project.journal.append(&request).unwrap_err();
    assert!(matches!(
        failure,
        JournalError::DecisionClaimTooLarge {
            claim: refused,
            source: ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordSize,
                limit: refused_limit,
                ..
            },
        } if refused == claim.id() && refused_limit == limit
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), before);
}
