//! Atomic owner-scoped replacement and retraction over durable journal transactions.

use precision_attribution::{TrackedAttribution, TrackingLevel};
use precision_binary_model::{BitCount, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, ClaimOwner, ClaimStatus, CommentText, CrossReference, CrossReferenceKind,
    DataTypeAssertion, EvidenceClass, FactValue, Membership, NameRole, Producer, ProducerName,
    ProducerVersion, ReferenceAssertion, SourceClass, SymbolName,
};
use precision_journal::{AppendOutcome, ClaimEdit, EntityEdit, JournalError};
use precision_types::FieldIndex;

use crate::common::{Project, assert_request, attribution, element, person, request};

fn producer(name: &str, version: &str) -> Producer {
    Producer::builder()
        .name(ProducerName::new(name).unwrap())
        .version(ProducerVersion::new(version).unwrap())
        .build()
}

fn claim(
    value: FactValue,
    source: SourceClass,
    producer: Producer,
    who: TrackedAttribution,
) -> Claim {
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(element(0x1000))
            .value(value)
            .source(source)
            .producer(producer)
            .attribution(who)
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap(),
    )
}

fn name(text: &str, role: NameRole) -> FactValue {
    FactValue::Name {
        name: SymbolName::new(text).unwrap(),
        role,
    }
}

fn decide(project: &Project, claim: Claim) -> AppendOutcome {
    project
        .journal
        .append(&request(
            person(),
            vec![EntityEdit::new(
                claim.content().element(),
                vec![ClaimEdit::replace_owned(claim)],
            )],
        ))
        .unwrap()
        .continue_value()
        .expect("decision completed")
}

fn status(project: &Project, claim: &Claim) -> ClaimStatus {
    project
        .journal
        .entity(claim.content().element())
        .unwrap()
        .claims()
        .iter()
        .find(|stored| stored.id() == claim.id())
        .unwrap()
        .status()
}

#[test]
fn replacement_uses_full_component_owner_and_stable_producer_across_versions() {
    let project = Project::new();
    let field = |index, bits| FactValue::DataType {
        assertion: DataTypeAssertion::FieldSize {
            index: FieldIndex::new(index),
            bits: BitCount::new(bits),
        },
    };
    let prior = claim(
        field(0, 8),
        SourceClass::HumanDecision,
        producer("first", "1"),
        person(),
    );
    let unrelated = [
        claim(
            field(1, 8),
            SourceClass::HumanDecision,
            producer("first", "1"),
            person(),
        ),
        claim(
            field(0, 8),
            SourceClass::HumanDecision,
            producer("other", "1"),
            person(),
        ),
        claim(
            field(0, 8),
            SourceClass::LlmDecision,
            producer("first", "1"),
            person(),
        ),
        claim(
            field(0, 8),
            SourceClass::HumanDecision,
            producer("first", "1"),
            attribution(TrackingLevel::Complete, "cli", "another"),
        ),
    ];
    let mut initial = unrelated.to_vec();
    initial.push(prior.clone());
    project
        .journal
        .append(&assert_request(&initial))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let replacement = claim(
        field(0, 16),
        SourceClass::HumanDecision,
        producer("first", "2"),
        person(),
    );
    let owner = ClaimOwner::of(replacement.content());
    assert!(owner.owns(prior.content()));
    for other in &unrelated[1..] {
        assert!(!owner.owns(other.content()));
    }
    let outcome = decide(&project, replacement.clone());
    assert_eq!(status(&project, &prior), ClaimStatus::Retracted);
    assert_eq!(status(&project, &replacement), ClaimStatus::Active);
    for other in &unrelated {
        assert_eq!(status(&project, other), ClaimStatus::Active);
    }
    assert_eq!(
        decide(&project, replacement.clone()),
        AppendOutcome::Unchanged
    );
    let entry = project
        .journal
        .entry(outcome.sequence().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(entry.changes().len(), 1);
    assert_eq!(entry.changes()[0].before_file().unwrap().claims().len(), 5);
    assert_eq!(entry.changes()[0].after_file().unwrap().claims().len(), 6);
    let project = project.reopened();
    assert_eq!(status(&project, &prior), ClaimStatus::Retracted);
    assert_eq!(status(&project, &replacement), ClaimStatus::Active);
}

#[test]
fn primary_names_preserve_aliases_and_comments_accumulate() {
    let project = Project::new();
    let values = [
        name("first", NameRole::Primary),
        name("alias", NameRole::Alias),
        FactValue::Comment {
            text: CommentText::new("first comment").unwrap(),
        },
        FactValue::Comment {
            text: CommentText::new("second comment").unwrap(),
        },
        name("second", NameRole::Primary),
        name("other_alias", NameRole::Alias),
    ];
    let claims: Vec<_> = values
        .into_iter()
        .map(|value| {
            claim(
                value,
                SourceClass::HumanDecision,
                producer("surface", "1"),
                person(),
            )
        })
        .collect();
    for item in &claims {
        decide(&project, item.clone());
    }
    assert_eq!(status(&project, &claims[0]), ClaimStatus::Retracted);
    for item in &claims[1..] {
        assert_eq!(status(&project, item), ClaimStatus::Active);
    }
}

#[test]
fn constraint_only_type_evidence_never_replaces_declarations_or_other_constraints() {
    use precision_types::{IntegerValue, TypeId};

    let project = Project::new();
    let exact = |bits| DataTypeAssertion::Size {
        bits: BitCount::new(bits),
    };
    let minimum = |bits| DataTypeAssertion::MinimumSize {
        bits: BitCount::new(bits),
    };
    let assigned = |digest| DataTypeAssertion::Type {
        type_id: TypeId::from_digest([digest; 32]),
    };
    let field = |digest| DataTypeAssertion::FieldType {
        index: FieldIndex::new(0),
        type_id: TypeId::from_digest([digest; 32]),
    };
    let observed = IntegerValue::from_signed_bytes_be(&[8]);
    let groups = [
        vec![exact(8), minimum(16), minimum(32), exact(64)],
        vec![
            assigned(1),
            DataTypeAssertion::ObservedInteger {
                value: observed.clone(),
            },
            assigned(2),
        ],
        vec![
            field(1),
            DataTypeAssertion::FieldObservedInteger {
                index: FieldIndex::new(0),
                value: observed,
            },
            field(2),
        ],
        vec![
            DataTypeAssertion::FieldSize {
                index: FieldIndex::new(1),
                bits: BitCount::new(8),
            },
            DataTypeAssertion::FieldMinimumSize {
                index: FieldIndex::new(1),
                bits: BitCount::new(16),
            },
            DataTypeAssertion::FieldSize {
                index: FieldIndex::new(1),
                bits: BitCount::new(32),
            },
        ],
    ];
    for assertions in groups {
        let claims: Vec<_> = assertions
            .into_iter()
            .map(|assertion| {
                claim(
                    FactValue::DataType { assertion },
                    SourceClass::HumanDecision,
                    producer("surface", "1"),
                    person(),
                )
            })
            .collect();
        for (index, item) in claims.iter().enumerate() {
            decide(&project, item.clone());
            if index < claims.len() - 1 {
                assert_eq!(status(&project, &claims[0]), ClaimStatus::Active);
            }
        }
        assert_eq!(status(&project, &claims[0]), ClaimStatus::Retracted);
        for item in &claims[1..] {
            assert_eq!(status(&project, item), ClaimStatus::Active);
        }
        assert_eq!(
            decide(&project, claims[1].clone()),
            AppendOutcome::Unchanged
        );
    }
}

#[test]
fn a_reference_removal_replaces_only_the_same_typed_edge() {
    let project = Project::new();
    let reference = |target, kind, membership| FactValue::CrossReferences {
        assertion: ReferenceAssertion::builder()
            .reference(
                CrossReference::builder()
                    .target(StageAddress::RuntimeImage(VirtualAddress::new(target)))
                    .kind(kind)
                    .build(),
            )
            .membership(membership)
            .build(),
    };
    let claims: Vec<_> = [
        reference(0x2000, CrossReferenceKind::Data, Membership::Included),
        reference(0x2000, CrossReferenceKind::Call, Membership::Included),
        reference(0x3000, CrossReferenceKind::Data, Membership::Included),
        reference(0x2000, CrossReferenceKind::Data, Membership::Excluded),
    ]
    .into_iter()
    .map(|value| {
        claim(
            value,
            SourceClass::HumanDecision,
            producer("surface", "1"),
            person(),
        )
    })
    .collect();
    for item in &claims {
        decide(&project, item.clone());
    }
    assert_eq!(status(&project, &claims[0]), ClaimStatus::Retracted);
    for item in &claims[1..] {
        assert_eq!(status(&project, item), ClaimStatus::Active);
    }
}

#[test]
fn owned_retraction_checks_before_any_change_and_repeated_retraction_is_idempotent() {
    let project = Project::new();
    let own = claim(
        name("own", NameRole::Primary),
        SourceClass::HumanDecision,
        producer("surface", "1"),
        person(),
    );
    let foreign = claim(
        name("foreign", NameRole::Primary),
        SourceClass::HumanDecision,
        producer("other", "1"),
        person(),
    );
    project
        .journal
        .append(&assert_request(&[own.clone(), foreign.clone()]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let owner = ClaimOwner::of(own.content());
    let retract = |id| {
        request(
            person(),
            vec![EntityEdit::new(
                element(0x1000),
                vec![ClaimEdit::retract_owned(id, owner.clone())],
            )],
        )
    };
    let before = project.journal.last_sequence().unwrap();
    assert!(matches!(project.journal.append(&retract(foreign.id())),
        Err(JournalError::ClaimNotOwned { claim, .. }) if claim == foreign.id()));
    let absent = claim(
        name("absent", NameRole::Primary),
        SourceClass::HumanDecision,
        producer("surface", "1"),
        person(),
    );
    assert!(matches!(project.journal.append(&retract(absent.id())),
        Err(JournalError::UnknownClaim { claim, .. }) if claim == absent.id()));
    assert_eq!(project.journal.last_sequence().unwrap(), before);
    assert_eq!(status(&project, &foreign), ClaimStatus::Active);
    let sequence = project
        .journal
        .append(&retract(own.id()))
        .unwrap()
        .continue_value()
        .expect("retraction completed")
        .sequence()
        .unwrap();
    assert_eq!(
        project
            .journal
            .append(&retract(own.id()))
            .unwrap()
            .continue_value()
            .expect("retraction completed"),
        AppendOutcome::Unchanged
    );
    let undo = project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed")
        .sequence()
        .unwrap();
    assert_eq!(status(&project, &own), ClaimStatus::Active);
    assert!(
        project
            .journal
            .revert(undo, None, person())
            .unwrap()
            .is_continue()
    );
    assert_eq!(status(&project.reopened(), &own), ClaimStatus::Retracted);
}

#[test]
fn concurrent_replacements_leave_one_active_decision_and_retain_every_loser() {
    let project = Project::new();
    let claims: Vec<_> = (0..8)
        .map(|index| {
            claim(
                name(&format!("choice_{index}"), NameRole::Primary),
                SourceClass::HumanDecision,
                producer("surface", "1"),
                person(),
            )
        })
        .collect();
    let barrier = std::sync::Barrier::new(claims.len());
    std::thread::scope(|scope| {
        for item in &claims {
            scope.spawn(|| {
                barrier.wait();
                decide(&project, item.clone());
            });
        }
    });
    let file = project.journal.entity(element(0x1000)).unwrap();
    assert_eq!(file.claims().len(), claims.len());
    assert_eq!(
        file.claims()
            .iter()
            .filter(|item| item.status() == ClaimStatus::Active)
            .count(),
        1
    );
    let sequence = project.journal.last_sequence().unwrap();
    let undo = project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed")
        .sequence()
        .unwrap();
    let file = project.journal.entity(element(0x1000)).unwrap();
    assert_eq!(file.claims().len(), claims.len() - 1);
    assert_eq!(
        file.claims()
            .iter()
            .filter(|item| item.status() == ClaimStatus::Active)
            .count(),
        1
    );
    project
        .journal
        .revert(undo, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(
        project
            .reopened()
            .journal
            .entity(element(0x1000))
            .unwrap()
            .claims()
            .len(),
        claims.len()
    );
}
