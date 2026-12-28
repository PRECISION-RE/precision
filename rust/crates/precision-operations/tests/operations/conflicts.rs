use crate::conflict_support::{field, journal_error, listing_state, seeded, target};
use crate::support::{Workspace, human, llm};
use precision_attribution::TrackingLevel;
use precision_claims::{Combiner, ConflictStatus, KindPolicy, OverrideTarget};
use precision_journal::{ClaimEdit, EntityEdit, JournalError};
use precision_operations::{
    ConflictAttention, ConflictReviewState, OperationError, OperationsConfig,
};

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn acknowledgements_preserve_original_claims_tracking_checkpoint_restart_and_undo() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let workspace = Workspace::new();
        let operations = seeded(&workspace, level);
        let claims = operations
            .claims(target())
            .unwrap()
            .continue_value()
            .expect("claims completed");
        let facts = operations
            .element_facts(target())
            .unwrap()
            .continue_value()
            .expect("facts completed");
        let details = operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed");
        assert_eq!(details.len(), 1);
        let current = details[0].current().unwrap();
        assert_eq!(current.evidence().claims(), claims);
        assert_eq!(current.attention(), ConflictAttention::Open);
        assert_eq!(details[0].reviews().len(), 0);
        let who = human("cli", "reviewer");
        let receipt = operations
            .acknowledge_conflict(details[0].id(), current.revision(), &who)
            .unwrap()
            .continue_value()
            .expect("acknowledgement completed");
        assert_eq!(receipt.claim(), None);
        assert_eq!(
            operations
                .acknowledge_conflict(details[0].id(), current.revision(), &who)
                .unwrap()
                .continue_value()
                .expect("acknowledgement completed"),
            receipt
        );
        let reviewed = operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed");
        assert_eq!(
            reviewed[0].current().unwrap().attention(),
            ConflictAttention::Acknowledged
        );
        assert_eq!(reviewed[0].reviews().len(), 1);
        let review = &reviewed[0].reviews()[0];
        assert_eq!(review.state(), ConflictReviewState::Current);
        assert_eq!(review.revision(), current.revision());
        assert_eq!(review.acknowledgement().claims(), claims);
        assert_eq!(review.acknowledgement().reviewed_by(), &level.project(&who));
        assert_eq!(
            operations
                .conflicts(None)
                .unwrap()
                .continue_value()
                .expect("conflicts completed")[0]
                .status(),
            ConflictStatus::Acknowledged
        );
        assert_eq!(
            operations
                .claims(target())
                .unwrap()
                .continue_value()
                .expect("claims completed"),
            claims
        );
        assert_eq!(
            operations
                .element_facts(target())
                .unwrap()
                .continue_value()
                .expect("facts completed"),
            facts
        );
        operations.end_session().unwrap();
        drop(operations);
        let operations =
            workspace.operations_with(OperationsConfig::builder().tracking_level(level).build());
        assert_eq!(
            listing_state(
                &operations
                    .conflict_details()
                    .unwrap()
                    .continue_value()
                    .expect("conflict details completed"),
            ),
            listing_state(&reviewed)
        );
        for _ in 0..3 {
            operations
                .undo(Some(receipt.sequence()), &who)
                .unwrap()
                .continue_value()
                .expect("undo completed");
            assert_eq!(
                operations
                    .conflict_details()
                    .unwrap()
                    .continue_value()
                    .expect("conflict details completed")[0]
                    .current()
                    .unwrap()
                    .attention(),
                ConflictAttention::Open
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
                        .expect("conflict details completed"),
                ),
                listing_state(&reviewed)
            );
            assert!(matches!(
                operations.redo(None, &who),
                Err(OperationError::NothingToRedo)
            ));
        }
    }
}

#[test]
fn changed_policy_keeps_superseded_history_and_refuses_the_old_revision() {
    let workspace = Workspace::new();
    let operations = seeded(&workspace, TrackingLevel::Complete);
    let who = human("cli", "reviewer");
    let first = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    let current = first.current().unwrap();
    operations
        .acknowledge_conflict(first.id(), current.revision(), &who)
        .unwrap()
        .continue_value()
        .expect("acknowledgement completed");
    operations
        .override_arbitration_policy(
            OverrideTarget::Fact {
                fact: current.evidence().conflict().fact(),
            },
            KindPolicy::builder()
                .combiner(Combiner::PickOne)
                .ranking(Vec::new())
                .build(),
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("policy override completed");
    let sequence = operations.project().journal().last_sequence().unwrap();
    let changed = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    assert_eq!(changed.id(), first.id());
    assert_eq!(
        changed.current().unwrap().evidence().conflict(),
        current.evidence().conflict()
    );
    assert_ne!(changed.current().unwrap().revision(), current.revision());
    assert_eq!(
        changed.current().unwrap().attention(),
        ConflictAttention::Open
    );
    assert_eq!(
        changed.reviews()[0].state(),
        ConflictReviewState::Superseded
    );
    assert!(
        matches!(operations.acknowledge_conflict(first.id(), current.revision(), &who), Err(OperationError::ConflictRevisionChanged { conflict, expected, found }) if conflict == first.id() && expected == current.revision() && found == changed.current().unwrap().revision())
    );
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
    operations
        .acknowledge_conflict(first.id(), changed.current().unwrap().revision(), &who)
        .unwrap()
        .continue_value()
        .expect("acknowledgement completed");
    let reviewed = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    assert_eq!(reviewed.reviews().len(), 2);
    assert_eq!(
        reviewed
            .reviews()
            .iter()
            .filter(|review| review.state() == ConflictReviewState::Current)
            .count(),
        1
    );
    assert_eq!(
        reviewed
            .reviews()
            .iter()
            .filter(|review| review.state() == ConflictReviewState::Superseded)
            .count(),
        1
    );
}

#[test]
fn removed_conflicts_keep_their_original_history_and_restore_it_on_undo() {
    let workspace = Workspace::new();
    let operations = seeded(&workspace, TrackingLevel::Complete);
    let who = human("cli", "reviewer");
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    let current = details.current().unwrap();
    operations
        .acknowledge_conflict(details.id(), current.revision(), &who)
        .unwrap()
        .continue_value()
        .expect("acknowledgement completed");
    let removal = operations
        .project()
        .append(
            TrackingLevel::Complete.project(&who),
            vec![EntityEdit::new(
                target(),
                vec![ClaimEdit::retract(current.evidence().claims()[0].id())],
            )],
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    let history = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed");
    assert_eq!(history.len(), 1);
    assert!(history[0].current().is_none());
    assert_eq!(
        history[0].reviews()[0].state(),
        ConflictReviewState::Superseded
    );
    assert_eq!(
        history[0].reviews()[0].acknowledgement().claims(),
        current.evidence().claims()
    );
    assert_eq!(
        operations
            .conflicts(None)
            .unwrap()
            .continue_value()
            .expect("conflicts completed")
            .len(),
        0
    );
    assert!(
        matches!(operations.acknowledge_conflict(details.id(), current.revision(), &who), Err(OperationError::Journal(cause)) if matches!(*cause, JournalError::UnknownConflict { conflict } if conflict == details.id()))
    );
    operations
        .undo(removal.sequence(), &who)
        .unwrap()
        .continue_value()
        .expect("undo completed");
    assert_eq!(
        operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed")[0]
            .current()
            .unwrap()
            .attention(),
        ConflictAttention::Acknowledged
    );
}

#[test]
fn context_origin_is_checked_before_writes_and_unrelated_changes_preserve_revisions() {
    let workspace = Workspace::new();
    let operations = seeded(&workspace, TrackingLevel::Minimal);
    let details = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed")
        .remove(0);
    let revision = details.current().unwrap().revision();
    let sequence = operations.project().journal().last_sequence().unwrap();
    assert!(matches!(
        operations.acknowledge_conflict(
            details.id(),
            revision,
            &llm("mcp", "reviewer", "exact-model")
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
    operations
        .decide_fact(target(), field(1, 32), &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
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
    operations
        .acknowledge_conflict(details.id(), revision, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("acknowledgement completed");
    assert_eq!(
        operations
            .conflict_details()
            .unwrap()
            .continue_value()
            .expect("conflict details completed")[0]
            .current()
            .unwrap()
            .attention(),
        ConflictAttention::Acknowledged
    );
}

/// Dependency slots each claim of the oversized conflict lists: valid, and enough to make the review record of their
/// conflict larger than any single claim.
const DEPENDENCY_SLOTS: u64 = 12;

/// Two conflicting field-size claims on a second element, each listing many dependency slots.
fn heavy_claims() -> (precision_claims::Element, Vec<precision_claims::Claim>) {
    use precision_claims::{
        Claim, ClaimContent, Element, EvidenceClass, FactKey, FactKind, Producer, ProducerName,
        ProducerVersion, SourceClass,
    };
    let element = Element::Type {
        type_id: precision_types::TypeId::from_digest([8; 32]),
    };
    let dependencies: Vec<FactKey> = (0..DEPENDENCY_SLOTS)
        .map(|slot| {
            FactKey::builder()
                .element(Element::new(
                    precision_binary_model::InputIdentity::of_content(b"oversized-review-image"),
                    precision_binary_model::StageAddress::RuntimeImage(
                        precision_binary_model::VirtualAddress::new(0x4000 + slot),
                    ),
                ))
                .kind(FactKind::Name)
                .build()
        })
        .collect();
    let claims = [("carol", 8), ("dave", 16)]
        .map(|(author, bits)| {
            Claim::new(
                ClaimContent::builder()
                    .bounds(&precision_resource_bounds::ResourceBounds::default())
                    .element(element)
                    .value(field(0, bits))
                    .source(SourceClass::HumanDecision)
                    .producer(
                        Producer::builder()
                            .name(ProducerName::new("imported-human-source").unwrap())
                            .version(ProducerVersion::new("1").unwrap())
                            .build(),
                    )
                    .attribution(TrackingLevel::Complete.project(&human("import", author)))
                    .evidence(EvidenceClass::Exact)
                    .dependencies(dependencies.clone())
                    .build()
                    .unwrap(),
            )
        })
        .to_vec();
    (element, claims)
}

fn review_record_bytes(acknowledgement: &precision_claims::ConflictAcknowledgement) -> u64 {
    u64::try_from(
        precision_project_format::encode_record(acknowledgement)
            .unwrap()
            .len(),
    )
    .unwrap()
}

/// The two conflicts of the oversized scenario and the record bound that admits every claim and the small review.
struct ReviewScenario {
    small: precision_claims::ConflictId,
    oversized: precision_claims::ConflictId,
    bound: u64,
}

/// Stores a small conflict with one review and a conflict whose review would hold two heavy claims, then ends the
/// session so the project can be reopened under the bound.
fn oversized_scenario(workspace: &Workspace) -> ReviewScenario {
    let operations = seeded(workspace, TrackingLevel::Complete);
    let (element, claims) = heavy_claims();
    let largest_claim = claims
        .iter()
        .map(|claim| {
            u64::try_from(
                precision_project_format::encode_record(claim)
                    .unwrap()
                    .len(),
            )
            .unwrap()
        })
        .max()
        .unwrap();
    operations
        .project()
        .append(
            TrackingLevel::Complete.project(&human("import", "operator")),
            vec![EntityEdit::new(
                element,
                claims.into_iter().map(ClaimEdit::assert).collect(),
            )],
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    let listing = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed");
    assert_eq!(listing.len(), 2);
    let small = listing
        .iter()
        .find(|item| {
            item.current().unwrap().evidence().claims()[0]
                .content()
                .element()
                == target()
        })
        .unwrap();
    let oversized = listing
        .iter()
        .find(|item| item.id() != small.id())
        .unwrap()
        .id();
    operations
        .acknowledge_conflict(
            small.id(),
            small.current().unwrap().revision(),
            &human("cli", "alice"),
        )
        .unwrap()
        .continue_value()
        .expect("acknowledgement completed");
    let small_review = operations
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed");
    let small_record = review_record_bytes(
        small_review
            .iter()
            .find(|item| item.id() == small.id())
            .unwrap()
            .reviews()[0]
            .acknowledgement(),
    );
    // The bound admits every claim and the small conflict's review, and refuses the review that holds both heavy claims.
    assert!(
        small_record <= largest_claim,
        "{small_record} > {largest_claim}"
    );
    let scenario = ReviewScenario {
        small: small.id(),
        oversized,
        bound: largest_claim,
    };
    operations.end_session().unwrap();
    scenario
}

#[test]
fn a_conflict_with_an_oversized_review_record_leaves_every_other_conflict_listable_and_reviewable()
{
    let workspace = Workspace::new();
    let ReviewScenario {
        small,
        oversized,
        bound,
    } = oversized_scenario(&workspace);
    let first_reviewer = human("cli", "alice");
    let bounded = workspace.operations_with(
        precision_operations::OperationsConfig::builder()
            .tracking_level(TrackingLevel::Complete)
            .bounds(
                precision_resource_bounds::ResourceBounds::builder()
                    .project_record_size_bytes(bound)
                    .build(),
            )
            .build(),
    );
    let listing = bounded
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed");
    assert_eq!(listing.len(), 2, "both conflicts stay listable");
    assert!(listing.iter().all(|item| item.history_refusal().is_none()));
    let other = human("cli", "bob");
    let small_revision = listing
        .iter()
        .find(|item| item.id() == small)
        .unwrap()
        .current()
        .unwrap()
        .revision();
    bounded
        .acknowledge_conflict(small, small_revision, &other)
        .unwrap()
        .continue_value()
        .expect("acknowledgement completed");
    let oversized_revision = listing
        .iter()
        .find(|item| item.id() == oversized)
        .unwrap()
        .current()
        .unwrap()
        .revision();
    let sequence = bounded.project().journal().last_sequence().unwrap();
    let failure = bounded
        .acknowledge_conflict(oversized, oversized_revision, &first_reviewer)
        .unwrap_err();
    assert!(
        matches!(
            journal_error(&failure),
            Some(JournalError::ConflictReviewRecordTooLarge { conflict, .. }) if *conflict == oversized
        ),
        "the refused review write names its conflict: {failure:?}"
    );
    assert_eq!(
        bounded.project().journal().last_sequence().unwrap(),
        sequence,
        "the refused write leaves the journal unchanged"
    );
    let after = bounded
        .conflict_details()
        .unwrap()
        .continue_value()
        .expect("conflict details completed");
    assert_eq!(after.len(), 2);
    assert_eq!(
        after
            .iter()
            .find(|item| item.id() == oversized)
            .unwrap()
            .reviews()
            .len(),
        0
    );
}
