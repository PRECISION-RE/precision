use crate::conflict_support::{field, listing_state, restated, seeded, target};
use crate::support::{Workspace, human, llm};
use precision_attribution::TrackingLevel;
use precision_claims::{
    ClaimId, ClaimStatus, ConflictResolutionAction, FactValue, NameRole, SymbolName,
};
use precision_journal::JournalError;
use precision_operations::{
    ConflictResolutionChoice, ConflictResolutionChoiceError, OperationError, OperationsConfig,
};
use precision_project::ProjectError;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn picked_values_preserve_originals_action_tracking_repeat_restart_and_undo() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let workspace = Workspace::new();
        let operations = seeded(&workspace, level);
        let originals = operations
            .claims(target())
            .unwrap()
            .continue_value()
            .expect("claims completed");
        let details = operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed")
            .remove(0);
        let revision = details.current().unwrap().revision();
        let choice = ConflictResolutionChoice::PickClaim {
            claim: originals[0].id(),
        };
        let who = human("cli", "reviewer");
        let receipt = operations
            .resolve_conflict(details.id(), revision, choice.clone(), &who)
            .unwrap()
            .continue_value()
            .expect("resolution completed");
        assert_eq!(receipt.claim(), None);
        let claims = operations
            .claims(target())
            .unwrap()
            .continue_value()
            .expect("claims completed");
        assert_eq!(claims.len(), originals.len() + 1);
        for original in &originals {
            assert!(claims.contains(original));
            assert_eq!(original.status(), ClaimStatus::Active);
        }
        let history = operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed");
        assert_eq!(history.len(), 1);
        assert!(history[0].current().is_none());
        let review = history[0].reviews()[0].acknowledgement();
        assert_eq!(review.claims(), originals);
        assert_eq!(review.reviewed_by(), &level.project(&who));
        let Some(ConflictResolutionAction::Claims { claims: added }) = review.resolution() else {
            panic!("the complete causal action must be retained");
        };
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].content().value(), originals[0].content().value());
        assert_eq!(added[0].content().attribution(), &level.project(&who));
        assert_eq!(
            added[0].content().decision().unwrap().predecessors(),
            review.conflict().claims()
        );
        assert_eq!(
            operations
                .resolve_conflict(details.id(), revision, choice.clone(), &who)
                .unwrap()
                .continue_value()
                .expect("resolution completed"),
            receipt
        );
        operations.end_session().unwrap();
        drop(operations);
        let operations =
            workspace.operations_with(OperationsConfig::builder().tracking_level(level).build());
        assert_eq!(
            operations
                .claims(target())
                .unwrap()
                .continue_value()
                .expect("claims completed"),
            claims
        );
        assert_eq!(
            listing_state(
                &operations
                    .conflict_details()
                    .unwrap()
                    .continue_value()
                    .expect("conflict details completed")
            ),
            listing_state(&history)
        );
        assert_eq!(
            operations
                .resolve_conflict(details.id(), revision, choice.clone(), &who)
                .unwrap()
                .continue_value()
                .expect("resolution completed"),
            receipt
        );
        for _ in 0..3 {
            operations
                .undo(Some(receipt.sequence()), &who)
                .unwrap()
                .continue_value()
                .expect("undo completed");
            assert_eq!(
                operations
                    .claims(target())
                    .unwrap()
                    .continue_value()
                    .expect("claims completed"),
                originals
            );
            assert_eq!(
                listing_state(
                    &operations
                        .conflict_details()
                        .unwrap()
                        .continue_value()
                        .expect("conflict details completed")
                ),
                listing_state(std::slice::from_ref(&details))
            );
            operations
                .redo(None, &who)
                .unwrap()
                .continue_value()
                .expect("redo completed");
            assert_eq!(
                operations
                    .claims(target())
                    .unwrap()
                    .continue_value()
                    .expect("claims completed"),
                claims
            );
            assert_eq!(
                listing_state(
                    &operations
                        .conflict_details()
                        .unwrap()
                        .continue_value()
                        .expect("conflict details completed")
                ),
                listing_state(&history)
            );
            assert!(matches!(
                operations.redo(None, &who),
                Err(OperationError::NothingToRedo)
            ));
        }
        let sequence = operations.project().journal().last_sequence().unwrap();
        assert_eq!(
            operations
                .resolve_conflict(details.id(), revision, choice, &who)
                .unwrap()
                .continue_value()
                .expect("resolution completed")
                .sequence(),
            sequence
        );
    }
}

#[test]
fn entered_values_use_examined_components_and_preserve_identical_policy_revisions() {
    let workspace = Workspace::new();
    let operations = seeded(&workspace, TrackingLevel::Complete);
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    let revision = details.current().unwrap().revision();
    let sequence = operations.project().journal().last_sequence().unwrap();
    let who = human("mcp", "reviewer");
    let unrelated = ConflictResolutionChoice::EnterValue {
        element: target(),
        value: field(1, 32),
    };
    assert!(matches!(
        operations.resolve_conflict(details.id(), revision, unrelated, &who),
        Err(OperationError::Project(cause))
            if matches!(*cause, ProjectError::Journal(JournalError::ConflictReviewEvidence(_)))
    ));
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
    let policy = operations
        .arbitration_policy()
        .unwrap()
        .for_fact(&details.current().unwrap().evidence().conflict().fact())
        .clone();
    operations
        .override_arbitration_policy(
            precision_claims::OverrideTarget::Fact {
                fact: details.current().unwrap().evidence().conflict().fact(),
            },
            policy.clone(),
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("policy override completed");
    // An identical effective policy keeps the complete examined revision unchanged.
    assert_eq!(
        operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed")[0]
            .current()
            .unwrap()
            .revision(),
        revision
    );
    let choice = ConflictResolutionChoice::EnterValue {
        element: target(),
        value: field(0, 24),
    };
    operations
        .resolve_conflict(details.id(), revision, choice, &who)
        .unwrap()
        .continue_value()
        .expect("resolution completed");
    assert!(
        operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed")[0]
            .current()
            .is_none()
    );
}

#[test]
fn aliases_retain_selected_names_and_exact_duplicate_actions_repeat() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let originals = ["first", "second"]
        .into_iter()
        .map(|name| {
            operations
                .decide_fact(
                    target(),
                    FactValue::Name {
                        name: SymbolName::new(name).unwrap(),
                        role: NameRole::Primary,
                    },
                    &human("cli", name),
                )
                .unwrap()
                .continue_value()
                .expect("fact decision completed")
                .claim()
                .unwrap()
        })
        .collect::<Vec<_>>();
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    let revision = details.current().unwrap().revision();
    let who = human("cli", "reviewer");
    let choice = ConflictResolutionChoice::KeepAliases {
        claims: originals.clone(),
    };
    let receipt = operations
        .resolve_conflict(details.id(), revision, choice, &who)
        .unwrap()
        .continue_value()
        .expect("resolution completed");
    let history = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed");
    assert!(history[0].current().is_none());
    let review = history[0].reviews()[0].acknowledgement();
    let Some(ConflictResolutionAction::Claims { claims }) = review.resolution() else {
        panic!("alias actions must retain every complete decision");
    };
    assert_eq!(claims.len(), 2);
    for claim in claims {
        assert!(matches!(
            claim.content().value(),
            FactValue::Name {
                role: NameRole::Alias,
                ..
            }
        ));
    }
    let duplicate = ConflictResolutionChoice::KeepAliases {
        claims: vec![originals[1], originals[0], originals[1]],
    };
    assert_eq!(
        operations
            .resolve_conflict(details.id(), revision, duplicate, &who)
            .unwrap()
            .continue_value()
            .expect("resolution completed"),
        receipt
    );
    assert_eq!(
        operations
            .claims(target())
            .unwrap()
            .continue_value()
            .expect("claims completed")
            .len(),
        4
    );
}

#[test]
fn unsuitable_participants_and_llm_origin_have_distinct_typed_refusals() {
    let workspace = Workspace::new();
    let operations = seeded(&workspace, TrackingLevel::Minimal);
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    let revision = details.current().unwrap().revision();
    let claim = details.current().unwrap().evidence().claims()[0].id();
    let unknown = ClaimId::from_digest([99; 32]);
    let who = human("cli", "reviewer");
    let sequence = operations.project().journal().last_sequence().unwrap();
    for (choice, expected) in [
        (
            ConflictResolutionChoice::KeepAliases { claims: vec![] },
            ConflictResolutionChoiceError::EmptyAliases,
        ),
        (
            ConflictResolutionChoice::PickClaim { claim: unknown },
            ConflictResolutionChoiceError::UnknownParticipant { claim: unknown },
        ),
        (
            ConflictResolutionChoice::KeepAliases {
                claims: vec![claim],
            },
            ConflictResolutionChoiceError::AliasRequiresName {
                claim,
                kind: precision_claims::FactKind::DataType,
            },
        ),
    ] {
        assert!(
            matches!(operations.resolve_conflict(details.id(), revision, choice, &who),
            Err(OperationError::ConflictResolutionChoice(found)) if found == expected)
        );
    }
    assert!(matches!(
        operations.resolve_conflict(
            details.id(),
            revision,
            ConflictResolutionChoice::PickClaim { claim: unknown },
            &llm("mcp", "reviewer", "model")
        ),
        Err(OperationError::ConflictRequiresHuman)
    ));
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
    assert_eq!(
        operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed")[0]
            .reviews()
            .len(),
        0
    );
}

#[test]
fn disappeared_current_evidence_allows_only_the_exact_retained_action_and_reviewer() {
    let workspace = Workspace::new();
    let operations = seeded(&workspace, TrackingLevel::Complete);
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    let revision = details.current().unwrap().revision();
    let who = human("cli", "reviewer");
    let choice = ConflictResolutionChoice::EnterValue {
        element: target(),
        value: field(0, 24),
    };
    let receipt = operations
        .resolve_conflict(details.id(), revision, choice.clone(), &who)
        .unwrap()
        .continue_value()
        .expect("resolution completed");
    for (choice, who) in [
        (choice, human("cli", "other-reviewer")),
        (
            ConflictResolutionChoice::EnterValue {
                element: target(),
                value: field(0, 32),
            },
            who,
        ),
    ] {
        assert!(
            matches!(operations.resolve_conflict(details.id(), revision, choice, &who),
            Err(OperationError::Project(cause)) if matches!(*cause, ProjectError::Journal(JournalError::UnknownConflict { conflict }) if conflict == details.id()))
        );
    }
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        receipt.sequence()
    );
}

#[test]
fn policy_actions_retain_human_contests_and_refuse_the_superseded_revision() {
    let workspace = Workspace::new();
    let operations = seeded(&workspace, TrackingLevel::Complete);
    let originals = operations
        .claims(target())
        .unwrap()
        .continue_value()
        .expect("claims completed");
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    let revision = details.current().unwrap().revision();
    let fact = details.current().unwrap().evidence().conflict().fact();
    let who = human("cli", "reviewer");
    let policy = precision_claims::KindPolicy::builder()
        .combiner(precision_claims::Combiner::PickOne)
        .ranking(Vec::new())
        .build();
    let choice = ConflictResolutionChoice::Policy {
        policy: policy.clone(),
    };
    let receipt = operations
        .resolve_conflict(details.id(), revision, choice.clone(), &who)
        .unwrap()
        .continue_value()
        .expect("resolution completed");
    assert_eq!(
        operations
            .claims(target())
            .unwrap()
            .continue_value()
            .expect("claims completed"),
        originals
    );
    let changed = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    assert!(changed.current().is_some());
    let found = changed.current().unwrap().revision();
    assert_ne!(found, revision);
    let review = changed.reviews()[0].acknowledgement();
    let Some(ConflictResolutionAction::Policy { decision }) = review.resolution() else {
        panic!("the complete targeted policy action must be retained");
    };
    assert_eq!(
        *decision.target(),
        precision_claims::OverrideTarget::Fact { fact }
    );
    assert_eq!(decision.policy(), &policy);
    assert_eq!(
        decision.decided_by(),
        &TrackingLevel::Complete.project(&who)
    );
    assert!(
        matches!(operations.resolve_conflict(details.id(), revision, choice, &who),
        Err(OperationError::ConflictRevisionChanged { expected, found: actual, .. })
        if expected == revision && actual == found)
    );
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        receipt.sequence()
    );
    operations
        .undo(Some(receipt.sequence()), &who)
        .unwrap()
        .continue_value()
        .expect("undo completed");
    assert_eq!(
        listing_state(
            &operations
                .conflict_details()
                .unwrap()
                .continue_value()
                .expect("conflict details completed")
        ),
        listing_state(std::slice::from_ref(&details))
    );
    operations
        .redo(None, &who)
        .unwrap()
        .continue_value()
        .expect("redo completed");
    assert_eq!(
        listing_state(
            &operations
                .conflict_details()
                .unwrap()
                .continue_value()
                .expect("conflict details completed")
        ),
        listing_state(std::slice::from_ref(&changed))
    );
}

#[test]
fn concurrent_distinct_values_admit_one_examined_preimage() {
    let workspace = Workspace::new();
    let operations = seeded(&workspace, TrackingLevel::Complete);
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    let revision = details.current().unwrap().revision();
    let examined = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("arbitration snapshot completed")
        .revision();
    let attempts = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            operations.resolve_conflict(
                details.id(),
                revision,
                ConflictResolutionChoice::EnterValue {
                    element: target(),
                    value: field(0, 24),
                },
                &human("cli", "reviewer"),
            )
        });
        let second = scope.spawn(|| {
            operations.resolve_conflict(
                details.id(),
                revision,
                ConflictResolutionChoice::EnterValue {
                    element: target(),
                    value: field(0, 32),
                },
                &human("cli", "reviewer"),
            )
        });
        [first.join().unwrap(), second.join().unwrap()]
            .map(|outcome| outcome.map(|flow| flow.continue_value().expect("resolution completed")))
    });
    assert_eq!(attempts.iter().filter(|attempt| attempt.is_ok()).count(), 1);
    for failure in attempts.into_iter().filter_map(Result::err) {
        let mut cause = Some(&failure as &dyn std::error::Error);
        let mut changed = None;
        while let Some(source) = cause {
            if let Some(conflict) =
                source.downcast_ref::<precision_journal::AnalysisRevisionConflict>()
            {
                changed = Some(conflict);
                break;
            }
            cause = source.source();
        }
        if let Some(conflict) = changed {
            assert!(matches!(&failure, OperationError::Project(_)));
            assert_eq!(conflict.expected, examined);
            assert_eq!(
                conflict.actual.canonical,
                examined.canonical.next().unwrap()
            );
            assert_eq!(conflict.actual.incarnation, examined.incarnation);
            assert_eq!(conflict.actual.view, examined.view);
        } else {
            assert!(matches!(
                failure,
                OperationError::Project(cause) if matches!(*cause, ProjectError::Journal(JournalError::UnknownConflict { .. }))
            ));
        }
    }
    assert_eq!(
        operations
            .claims(target())
            .unwrap()
            .continue_value()
            .expect("claims completed")
            .len(),
        3
    );
    assert_eq!(
        operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed")[0]
            .reviews()
            .len(),
        1
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn historical_repeats_preserve_original_producer_versions_without_admitting_foreign_names() {
    for (producer, evidence_class, matches) in [
        (
            precision_operations::constants::PRODUCER_NAME,
            precision_claims::EvidenceClass::Exact,
            true,
        ),
        (
            "foreign-operations",
            precision_claims::EvidenceClass::Exact,
            false,
        ),
        (
            precision_operations::constants::PRODUCER_NAME,
            precision_claims::EvidenceClass::Unanchored,
            false,
        ),
    ] {
        let workspace = Workspace::new();
        let operations = seeded(&workspace, TrackingLevel::Complete);
        let details = operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed")
            .remove(0);
        let revision = details.current().unwrap().revision();
        let who = human("cli", "reviewer");
        let choice = ConflictResolutionChoice::EnterValue {
            element: target(),
            value: field(0, 24),
        };
        let first = operations
            .resolve_conflict(details.id(), revision, choice.clone(), &who)
            .unwrap()
            .continue_value()
            .expect("resolution completed");
        let history = operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed");
        let action = history[0].reviews()[0]
            .acknowledgement()
            .resolution()
            .unwrap();
        let ConflictResolutionAction::Claims { claims } = action else {
            panic!("entered values retain causal claims");
        };
        let original = claims[0].content();
        let earlier = restated(
            original,
            producer,
            "earlier-product-version",
            evidence_class,
        );
        operations
            .undo(Some(first.sequence()), &who)
            .unwrap()
            .continue_value()
            .expect("undo completed");
        let evidence = details.current().unwrap().evidence();
        operations
            .project()
            .review_conflict(
                precision_journal::ConflictReviewRequest::builder()
                    .conflict(evidence.conflict().clone())
                    .policy(evidence.policy().clone())
                    .resolution(ConflictResolutionAction::Claims {
                        claims: vec![earlier.clone()],
                    })
                    .build(),
                TrackingLevel::Complete.project(&who),
            )
            .unwrap()
            .continue_value()
            .expect("review completed");
        let sequence = operations.project().journal().last_sequence().unwrap();
        let before = operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed");
        let repeated = operations.resolve_conflict(details.id(), revision, choice, &who);
        if matches {
            assert_eq!(
                repeated
                    .unwrap()
                    .continue_value()
                    .expect("resolution completed")
                    .sequence(),
                sequence
            );
        } else {
            assert!(matches!(
                repeated,
                Err(OperationError::Project(cause)) if matches!(*cause, ProjectError::Journal(JournalError::UnknownConflict { .. }))
            ));
        }
        assert_eq!(
            operations.project().journal().last_sequence().unwrap(),
            sequence
        );
        assert_eq!(
            listing_state(
                &operations
                    .conflict_details()
                    .unwrap()
                    .continue_value()
                    .expect("conflict details completed")
            ),
            listing_state(&before)
        );
        assert!(
            operations
                .claims(target())
                .unwrap()
                .continue_value()
                .expect("claims completed")
                .contains(&earlier)
        );
    }
}

#[test]
fn a_historical_repeat_pairs_with_the_review_it_repeats_on_the_same_revision() {
    // Two reviews share the expected revision.
    // The repeated one is recorded under an earlier product version.
    // A second reviewer's review without resolution is the candidate offered last.
    let workspace = Workspace::new();
    let operations = seeded(&workspace, TrackingLevel::Complete);
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    let revision = details.current().unwrap().revision();
    let who = human("cli", "reviewer");
    let choice = ConflictResolutionChoice::EnterValue {
        element: target(),
        value: field(0, 24),
    };
    operations
        .resolve_conflict(details.id(), revision, choice.clone(), &who)
        .unwrap()
        .continue_value()
        .expect("resolution completed");
    let recorded = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")[0]
        .reviews()[0]
        .acknowledgement()
        .clone();
    let ConflictResolutionAction::Claims { claims } = recorded.resolution().unwrap() else {
        panic!("entered values retain causal claims");
    };
    let original = claims[0].content();
    let earlier = restated(
        original,
        precision_operations::constants::PRODUCER_NAME,
        "earlier-product-version",
        precision_claims::EvidenceClass::Exact,
    );
    let repeated_review = precision_claims::ConflictAcknowledgement::builder()
        .conflict(recorded.conflict().clone())
        .policy(recorded.policy().clone())
        .claims(recorded.claims().to_vec())
        .reviewed_by(recorded.reviewed_by().clone())
        .maybe_analysis(recorded.analysis().cloned())
        .resolution(ConflictResolutionAction::Claims {
            claims: vec![earlier],
        })
        .build()
        .unwrap();
    let second_reviewer = TrackingLevel::Complete.project(&human("cli", "second-reviewer"));
    let second_review = precision_claims::ConflictAcknowledgement::builder()
        .conflict(recorded.conflict().clone())
        .policy(recorded.policy().clone())
        .claims(recorded.claims().to_vec())
        .reviewed_by(second_reviewer)
        .build()
        .unwrap();
    let conflict = recorded.conflict().id();
    let file =
        precision_project_format::ConflictFile::new(conflict, [repeated_review, second_review])
            .unwrap();
    std::fs::write(
        workspace
            .root()
            .join(precision_project_format::ConflictPath::for_conflict(conflict).relative_path()),
        file.to_bytes().unwrap(),
    )
    .unwrap();
    let tree = precision_project_format::TreeReader::new(
        &precision_resource_bounds::ResourceBounds::default(),
    )
    .read(workspace.root())
    .unwrap();
    assert!(matches!(
        operations
            .project()
            .journal()
            .import_external(
                &tree,
                None,
                TrackingLevel::Complete.project(&human("vcs", "external")),
            )
            .unwrap()
            .continue_value()
            .expect("external import completed"),
        precision_journal::AppendOutcome::Committed { .. }
    ));
    let sequence = operations.project().journal().last_sequence().unwrap();
    let repeated = operations
        .resolve_conflict(details.id(), revision, choice, &who)
        .unwrap()
        .continue_value()
        .expect("resolution completed");
    assert_eq!(repeated.sequence(), sequence);
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
}
