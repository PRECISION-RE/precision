use std::error::Error;

use precision_attribution::{AttributionRecord, TrackingLevel};
use precision_claims::{
    Claim, ClaimContent, ClaimError, Element, EvidenceClass, FactKey, FactKind, FactValue,
    NameRole, Producer, ProducerName, ProducerVersion, SourceClass, SymbolName,
};
use precision_journal::{ClaimEdit, EntityEdit, JournalError};
use precision_operations::{OperationError, OperationsConfig};
use precision_project::ProjectError;
use precision_project_format::{EntityFileError, encode_record};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_types::TypeId;

use crate::support::{Workspace, human};

fn subject(index: u64) -> Element {
    let mut digest = [0; 32];
    digest[..8].copy_from_slice(&index.to_be_bytes());
    Element::Type {
        type_id: TypeId::from_digest(digest),
    }
}

fn name(text: &str) -> FactValue {
    FactValue::Name {
        name: SymbolName::new(text).unwrap(),
        role: NameRole::Primary,
    }
}

fn retained_claim(bounds: &ResourceBounds, who: &AttributionRecord) -> Claim {
    Claim::new(
        ClaimContent::builder()
            .bounds(bounds)
            .element(subject(1))
            .value(name("retained"))
            .source(SourceClass::HumanDecision)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("fixture").unwrap())
                    .version(ProducerVersion::new("1").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(who))
            .evidence(EvidenceClass::Exact)
            .dependencies(
                (0..300)
                    .map(|index| {
                        FactKey::builder()
                            .element(subject(index))
                            .kind(FactKind::Name)
                            .build()
                    })
                    .collect(),
            )
            .build()
            .unwrap(),
    )
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn explicit_operation_policy_controls_retained_claims_and_public_edits_after_restart() {
    let workspace = Workspace::new();
    let lifted = ResourceBounds::builder().entry_count(300).build();
    let who = human("cli", "operator");
    let claim = retained_claim(&lifted, &who);
    let canonical = encode_record(&claim).unwrap();
    let operations = workspace.operations_with(OperationsConfig::builder().bounds(lifted).build());
    operations
        .project()
        .append(
            TrackingLevel::Complete.project(&who),
            vec![EntityEdit::new(
                subject(1),
                vec![ClaimEdit::assert(claim.clone())],
            )],
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    let through = operations.project().journal().last_sequence().unwrap();
    let original = operations
        .project()
        .journal()
        .entry(through)
        .unwrap()
        .unwrap();
    drop(operations);

    for limit in [0, 257, 299] {
        let tight = ResourceBounds::builder().entry_count(limit).build();
        let operations =
            workspace.operations_with(OperationsConfig::builder().bounds(tight).build());
        assert_eq!(operations.bounds(), operations.project().journal().bounds());
        let error = operations.claims(subject(1)).unwrap_err();
        let journal = error
            .source()
            .unwrap()
            .downcast_ref::<JournalError>()
            .unwrap();
        let file = journal
            .source()
            .unwrap()
            .downcast_ref::<EntityFileError>()
            .unwrap();
        let claim_error = file.source().unwrap().downcast_ref::<ClaimError>().unwrap();
        assert!(
            matches!(claim_error, ClaimError::TooManyDependencies { count: 300, max, .. } if *max == limit)
        );
        assert_eq!(
            claim_error
                .source()
                .unwrap()
                .downcast_ref::<ResourceBoundError>(),
            Some(&ResourceBoundError::LimitReached {
                bound: ResourceBound::EntryCount,
                limit,
                attempted: 300,
            })
        );
        assert!(matches!(
            operations.decide_fact(subject(1), name("refused"), &who),
            Err(OperationError::Project(cause))
                if matches!(&*cause, ProjectError::Journal(JournalError::CorruptIndex {
                    source,
                    ..
                }
                ) if matches!(source.as_ref(), EntityFileError::Claim { .. }))
        ));
        assert_eq!(
            operations.project().journal().last_sequence().unwrap(),
            through
        );
    }

    let operations = workspace.operations_with(OperationsConfig::builder().bounds(lifted).build());
    assert_eq!(
        operations
            .claims(subject(1))
            .unwrap()
            .continue_value()
            .expect("claims completed"),
        std::slice::from_ref(&claim)
    );
    assert_eq!(
        encode_record(
            &operations
                .claims(subject(1))
                .unwrap()
                .continue_value()
                .expect("claims completed")[0]
        )
        .unwrap(),
        canonical
    );
    assert_eq!(
        operations
            .project()
            .journal()
            .entry(through)
            .unwrap()
            .unwrap(),
        original
    );
    drop(operations);
}

#[test]
fn zero_dependency_policy_admits_an_independent_public_decision() {
    let who = human("cli", "operator");
    let workspace = Workspace::new();
    let zero = ResourceBounds::builder().entry_count(0).build();
    let operations = workspace.operations_with(OperationsConfig::builder().bounds(zero).build());
    operations
        .decide_fact(subject(900), name("independent"), &who)
        .unwrap()
        .continue_value()
        .expect("fact decision completed");
    assert_eq!(
        operations
            .claims(subject(900))
            .unwrap()
            .continue_value()
            .expect("claims completed")[0]
            .content()
            .dependencies(),
        [] as [FactKey; 0]
    );
}
