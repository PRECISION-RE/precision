//! Ranked discontiguous function coverage through the shared claim resolver.
use crate::claim_fixtures::inputs::{current_input, element, other_input};
use crate::common::{Spec, runtime_body};
use precision_binary_model::{FileOffset, StageAddress, StageRange, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, ClaimError, ClaimStanding, ConflictCategory, EffectiveValue,
    EvidenceClass, FactKey, FactKind, FactValue, FunctionBody, FunctionBodyError, Policy,
    Resolution, ScalarValue, SourceClass, resolve,
};
use proptest::prelude::*;

fn assertion(body: FunctionBody, source: SourceClass) -> Spec {
    Spec::new(0x1000, FactValue::FunctionBoundaries { body }, source)
}

fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}

fn coverage(resolution: &Resolution) -> &ScalarValue<FunctionBody> {
    let slot = FactKey::builder()
        .element(element(0x1000))
        .kind(FactKind::FunctionBoundaries)
        .build();
    let EffectiveValue::FunctionBoundaries { body } = resolution.fact(&slot).unwrap().value()
    else {
        panic!("boundary slot must hold coverage")
    };
    body
}

#[test]
fn exact_debug_coverage_wins_without_erasing_discontiguous_proposals() {
    let exact = runtime_body(&[(0x1000, 8), (0x2000, 4)]);
    let debug = assertion(exact.clone(), SourceClass::DebugInformation).build();
    let proof = assertion(
        runtime_body(&[(0x1000, 12)]),
        SourceClass::BinaryDerivedProof,
    )
    .build();
    let result = run(&[proof.clone(), debug.clone()]);
    let ScalarValue::Resolved { support } = coverage(&result) else {
        panic!("debug wins")
    };
    assert_eq!(support.value(), &exact);
    assert_eq!(support.claims(), &[debug.id()]);
    let fact = result
        .fact(
            &FactKey::builder()
                .element(element(0x1000))
                .kind(FactKind::FunctionBoundaries)
                .build(),
        )
        .unwrap();
    assert_eq!(fact.standings().len(), 2);
    assert_eq!(fact.standings()[&proof.id()], ClaimStanding::Overruled);
    assert_eq!(
        result.conflicts()[0].category(),
        ConflictCategory::EvidenceDisagreement
    );
}

#[test]
fn human_coverage_is_pinned_and_contradicting_humans_remain_unresolved() {
    let human = assertion(runtime_body(&[(0x1000, 8)]), SourceClass::HumanDecision)
        .evidence(EvidenceClass::Unanchored)
        .build();
    let automatic = assertion(runtime_body(&[(0x1000, 12)]), SourceClass::DebugInformation).build();
    let chosen = run(&[automatic.clone(), human.clone()]);
    let ScalarValue::Resolved { support } = coverage(&chosen) else {
        panic!("human pin")
    };
    assert_eq!(support.claims(), &[human.id()]);
    assert_eq!(
        chosen.conflicts()[0].category(),
        ConflictCategory::DecisionContested
    );
    let other = assertion(runtime_body(&[(0x1000, 16)]), SourceClass::HumanDecision).build();
    let tied = run(&[other, automatic, human]);
    assert!(
        matches!(coverage(&tied), ScalarValue::Unresolved { candidates } if candidates.len() == 2)
    );
    assert_eq!(
        tied.conflicts()[0].category(),
        ConflictCategory::HumanDecisionsDisagree
    );
}

#[test]
fn equal_evidence_is_unresolved_and_retraction_restores_the_remaining_body() {
    let first = assertion(
        runtime_body(&[(0x1000, 8)]),
        SourceClass::BinaryDerivedProof,
    )
    .build();
    let second = assertion(
        runtime_body(&[(0x1000, 12)]),
        SourceClass::BinaryDerivedProof,
    )
    .build();
    assert!(matches!(
        coverage(&run(&[first.clone(), second.clone()])),
        ScalarValue::Unresolved { .. }
    ));
    let result = run(&[first.retracted(), second.clone()]);
    let ScalarValue::Resolved { support } = coverage(&result) else {
        panic!("remaining body")
    };
    assert_eq!(support.claims(), &[second.id()]);
    assert_eq!(result.conflicts(), []);
}

#[test]
fn equivalent_partitions_share_identity_and_support_without_a_conflict() {
    let first = assertion(
        runtime_body(&[(0x1000, 8), (0x2000, 4)]),
        SourceClass::BinaryDerivedProof,
    );
    let second = assertion(
        runtime_body(&[(0x2002, 2), (0x1004, 4), (0x1000, 4), (0x2000, 2)]),
        SourceClass::BinaryDerivedProof,
    );
    assert_eq!(first.build().id(), second.build().id());
    let claims = [first.build(), second.by("another producer author").build()];
    let result = run(&claims);
    assert_eq!(result.conflicts(), []);
    let ScalarValue::Resolved { support } = coverage(&result) else {
        panic!("same coverage")
    };
    assert_eq!(support.claims().len(), 2);
    assert_eq!(support.value().ranges().len(), 2);
}

#[test]
fn mismatched_input_and_unanchored_foreign_coverage_do_not_compete() {
    let valid = assertion(
        runtime_body(&[(0x1000, 8)]),
        SourceClass::BinaryDerivedProof,
    )
    .build();
    let mismatched = assertion(runtime_body(&[(0x1000, 12)]), SourceClass::HumanDecision)
        .on(other_input())
        .build();
    let unanchored = assertion(runtime_body(&[(0x1000, 16)]), SourceClass::ForeignImport)
        .evidence(EvidenceClass::Unanchored)
        .build();
    let result = run(&[valid.clone(), mismatched.clone(), unanchored.clone()]);
    let ScalarValue::Resolved { support } = coverage(&result) else {
        panic!("applicable proof")
    };
    assert_eq!(support.claims(), &[valid.id()]);
    assert_eq!(result.conflicts(), []);
    assert_eq!(
        result
            .fact(&mismatched.content().fact())
            .unwrap()
            .standings()[&mismatched.id()],
        ClaimStanding::Inapplicable
    );
    assert_eq!(
        result.fact(&valid.content().fact()).unwrap().standings()[&unanchored.id()],
        ClaimStanding::Unranked
    );
}

#[test]
fn boundary_claim_creation_and_deserialization_reject_a_missing_or_wrong_stage_entry() {
    let valid = assertion(runtime_body(&[(0x1000, 8)]), SourceClass::HumanDecision).build();
    let content = valid.content();
    for invalid in [
        runtime_body(&[(0x2000, 8)]),
        FunctionBody::new(vec![
            StageRange::new(StageAddress::FileImage(FileOffset::new(0x1000)), 8).unwrap(),
        ])
        .unwrap(),
    ] {
        let refused = ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(content.element())
            .value(FactValue::FunctionBoundaries { body: invalid })
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build();
        let refused = refused.unwrap_err();
        let expected = FunctionBodyError::EntryOutside {
            entry: content.element().address().unwrap(),
        };
        assert_eq!(refused, ClaimError::FunctionBody(expected));
        let source = std::error::Error::source(&refused).unwrap();
        assert_eq!(source.downcast_ref::<FunctionBodyError>(), Some(&expected));
        assert_eq!(refused.to_string(), expected.to_string());
    }
    let mut encoded = serde_json::to_value(content).unwrap();
    encoded["element"]["address"] =
        serde_json::to_value(StageAddress::RuntimeImage(VirtualAddress::new(0x2000))).unwrap();
    assert!(serde_json::from_value::<ClaimContent>(encoded).is_err());
    let stored = serde_json::to_string(&valid).unwrap();
    assert_eq!(serde_json::from_str::<Claim>(&stored).unwrap(), valid);
}

#[test]
fn boundary_default_row_orders_each_source_and_rejects_inapplicable_evidence_classes() {
    let sequence = [
        (SourceClass::DebugInformation, EvidenceClass::Exact),
        (SourceClass::BinaryDerivedProof, EvidenceClass::Exact),
        (SourceClass::DynamicObservation, EvidenceClass::Exact),
        (SourceClass::LibrarySignature, EvidenceClass::Exact),
        (SourceClass::ForeignImport, EvidenceClass::Exact),
        (SourceClass::DebugInformation, EvidenceClass::Reanchored),
        (SourceClass::LlmDecision, EvidenceClass::Exact),
        (SourceClass::AnalysisHeuristic, EvidenceClass::Exact),
        (SourceClass::LlmSuggestion, EvidenceClass::Exact),
    ];
    for pair in sequence.windows(2) {
        let higher = assertion(runtime_body(&[(0x1000, 8)]), pair[0].0)
            .evidence(pair[0].1)
            .build();
        let lower = assertion(runtime_body(&[(0x1000, 12)]), pair[1].0)
            .evidence(pair[1].1)
            .build();
        let result = run(&[lower, higher.clone()]);
        let ScalarValue::Resolved { support } = coverage(&result) else {
            panic!("ranked boundary")
        };
        assert_eq!(support.claims(), &[higher.id()]);
    }
    for (source, evidence) in [
        (SourceClass::DebugInformation, EvidenceClass::Unanchored),
        (SourceClass::ForeignImport, EvidenceClass::Reanchored),
        (SourceClass::LibrarySignature, EvidenceClass::Reanchored),
        (SourceClass::ImportedSource, EvidenceClass::Exact),
        (SourceClass::TypeLibrary, EvidenceClass::Exact),
    ] {
        let omitted = assertion(runtime_body(&[(0x1000, 8)]), source)
            .evidence(evidence)
            .build();
        let result = run(std::slice::from_ref(&omitted));
        assert_eq!(coverage(&result), &ScalarValue::Absent);
        assert_eq!(
            result.fact(&omitted.content().fact()).unwrap().standings()[&omitted.id()],
            ClaimStanding::Unranked
        );
    }
}

proptest! {
    #[test]
    fn claim_order_repetition_and_partition_never_change_resolution(first in 1u64..128, second in 1u64..128) {
        let human = assertion(runtime_body(&[(0x1000, first)]), SourceClass::HumanDecision).build();
        let automatic = assertion(runtime_body(&[(0x1000, second)]), SourceClass::DebugInformation).build();
        let expected = run(&[human.clone(), automatic.clone()]);
        prop_assert_eq!(&expected, &run(&[automatic.clone(), human.clone(), automatic]));
        let ScalarValue::Resolved { support } = coverage(&expected) else { panic!("pin survives") };
        prop_assert_eq!(support.value(), &runtime_body(&[(0x1000, first)]));
        prop_assert!(support.claims().contains(&human.id()));
    }
}
