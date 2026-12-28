//! Return-property arbitration from retained assertions and execution refutations.
use crate::claim_fixtures::inputs::{current_input, element, other_input};
use crate::common::Spec;
use precision_claims::{
    Claim, ClaimStanding, ConflictCategory, EffectiveValue, EvidenceClass, FactKey, FactKind,
    FactValue, Policy, Resolution, ReturnBehavior, ScalarValue, SourceClass, resolve,
};
use proptest::prelude::*;

fn assertion(behavior: ReturnBehavior, source: SourceClass) -> Spec {
    Spec::new(0x1000, FactValue::NoReturn { behavior }, source)
}

fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}

fn behavior(resolution: &Resolution) -> &ScalarValue<ReturnBehavior> {
    let slot = FactKey::builder()
        .element(element(0x1000))
        .kind(FactKind::NoReturn)
        .build();
    let EffectiveValue::NoReturn { behavior } = resolution.fact(&slot).unwrap().value() else {
        panic!("return-property slot must hold return assertions")
    };
    behavior
}

fn resolved(resolution: &Resolution) -> ReturnBehavior {
    let ScalarValue::Resolved { support } = behavior(resolution) else {
        panic!("one return property must win")
    };
    *support.value()
}

#[test]
fn one_observed_return_refutes_every_automatic_declaration_and_retains_them() {
    let sources = [
        SourceClass::DebugInformation,
        SourceClass::ImportedSource,
        SourceClass::TypeLibrary,
        SourceClass::LibrarySignature,
        SourceClass::BinaryDerivedProof,
        SourceClass::LlmDecision,
        SourceClass::AnalysisHeuristic,
        SourceClass::LlmSuggestion,
    ];
    let mut claims: Vec<_> = sources
        .into_iter()
        .map(|source| assertion(ReturnBehavior::DoesNotReturn, source).build())
        .collect();
    let observed = assertion(ReturnBehavior::Returns, SourceClass::DynamicObservation).build();
    claims.push(observed.clone());
    let resolution = run(&claims);
    assert_eq!(resolved(&resolution), ReturnBehavior::Returns);
    let fact = resolution
        .fact(
            &FactKey::builder()
                .element(element(0x1000))
                .kind(FactKind::NoReturn)
                .build(),
        )
        .unwrap();
    assert_eq!(fact.standings().len(), claims.len());
    for claim in &claims[..claims.len() - 1] {
        assert_eq!(
            fact.standings().get(&claim.id()),
            Some(&ClaimStanding::Overruled)
        );
    }
    let [conflict] = resolution.conflicts() else {
        panic!("one refutation")
    };
    assert_eq!(conflict.category(), ConflictCategory::Refutation);
    assert!(!conflict.category().interrupts_by_default());
    assert_eq!(conflict.claims().len(), claims.len());
    let ScalarValue::Resolved { support } = behavior(&resolution) else {
        panic!("the observed return must win")
    };
    assert_eq!(support.claims(), &[observed.id()]);
}

#[test]
fn a_byte_derived_return_proof_also_refutes_a_debug_declaration() {
    let declaration =
        assertion(ReturnBehavior::DoesNotReturn, SourceClass::DebugInformation).build();
    let proof = assertion(ReturnBehavior::Returns, SourceClass::BinaryDerivedProof).build();
    let resolution = run(&[declaration, proof]);
    assert_eq!(resolved(&resolution), ReturnBehavior::Returns);
    assert_eq!(
        resolution.conflicts()[0].category(),
        ConflictCategory::Refutation
    );
}

#[test]
fn observation_cannot_displace_a_human_pin_and_two_human_values_stay_unresolved() {
    let human = assertion(ReturnBehavior::DoesNotReturn, SourceClass::HumanDecision)
        .evidence(EvidenceClass::Unanchored)
        .build();
    let observed = assertion(ReturnBehavior::Returns, SourceClass::DynamicObservation).build();
    let resolution = run(&[human.clone(), observed.clone()]);
    assert_eq!(resolved(&resolution), ReturnBehavior::DoesNotReturn);
    assert_eq!(
        resolution.conflicts()[0].category(),
        ConflictCategory::DecisionContested
    );
    let second = assertion(ReturnBehavior::Returns, SourceClass::HumanDecision).build();
    let tied = run(&[second, observed, human]);
    let ScalarValue::Unresolved { candidates } = behavior(&tied) else {
        panic!("human tie")
    };
    assert_eq!(candidates.len(), 2);
    assert_eq!(
        tied.conflicts()[0].category(),
        ConflictCategory::HumanDecisionsDisagree
    );
}

#[test]
fn no_return_observation_is_unranked_and_is_never_a_non_return_proof() {
    let observed = assertion(
        ReturnBehavior::DoesNotReturn,
        SourceClass::DynamicObservation,
    )
    .build();
    let resolution = run(std::slice::from_ref(&observed));
    assert_eq!(behavior(&resolution), &ScalarValue::Absent);
    let fact = resolution
        .fact(
            &FactKey::builder()
                .element(element(0x1000))
                .kind(FactKind::NoReturn)
                .build(),
        )
        .unwrap();
    assert_eq!(
        fact.standings().get(&observed.id()),
        Some(&ClaimStanding::Unranked)
    );
    assert_eq!(resolution.conflicts(), []);
}

#[test]
fn a_retracted_return_refutation_restores_the_retained_declaration() {
    let declaration = assertion(ReturnBehavior::DoesNotReturn, SourceClass::TypeLibrary).build();
    let observed = assertion(ReturnBehavior::Returns, SourceClass::DynamicObservation).build();
    assert_eq!(
        resolved(&run(&[declaration.clone(), observed.clone()])),
        ReturnBehavior::Returns
    );
    let resolution = run(&[declaration, observed.clone(), observed.retracted()]);
    assert_eq!(resolved(&resolution), ReturnBehavior::DoesNotReturn);
    assert_eq!(resolution.conflicts(), []);
}

#[test]
fn a_return_from_another_input_cannot_refute_this_inputs_declaration() {
    let declaration =
        assertion(ReturnBehavior::DoesNotReturn, SourceClass::DebugInformation).build();
    let mismatched = assertion(ReturnBehavior::Returns, SourceClass::DynamicObservation)
        .on(other_input())
        .build();
    let resolution = run(&[declaration, mismatched.clone()]);
    assert_eq!(resolved(&resolution), ReturnBehavior::DoesNotReturn);
    let other = FactKey::builder()
        .element(mismatched.content().element())
        .kind(FactKind::NoReturn)
        .build();
    assert_eq!(
        resolution
            .fact(&other)
            .unwrap()
            .standings()
            .get(&mismatched.id()),
        Some(&ClaimStanding::Inapplicable)
    );
    assert_eq!(resolution.conflicts(), []);
}

#[test]
fn equal_evidence_assertions_stay_unresolved() {
    let left = assertion(ReturnBehavior::Returns, SourceClass::AnalysisHeuristic).build();
    let right = assertion(
        ReturnBehavior::DoesNotReturn,
        SourceClass::AnalysisHeuristic,
    )
    .build();
    let resolution = run(&[left, right]);
    assert!(matches!(
        behavior(&resolution),
        ScalarValue::Unresolved { .. }
    ));
    assert_eq!(
        resolution.conflicts()[0].category(),
        ConflictCategory::EvidenceDisagreement
    );
}

#[test]
fn return_claims_round_trip_without_merging_opposite_properties() {
    let returning = assertion(ReturnBehavior::Returns, SourceClass::LibrarySignature).build();
    let non_returning =
        assertion(ReturnBehavior::DoesNotReturn, SourceClass::LibrarySignature).build();
    assert_ne!(returning.id(), non_returning.id());
    for claim in [returning, non_returning] {
        let json = serde_json::to_string(&claim).unwrap();
        assert_eq!(serde_json::from_str::<Claim>(&json).unwrap(), claim);
    }
    let mut policy_json = serde_json::to_value(Policy::default()).unwrap();
    policy_json.as_object_mut().unwrap().remove("no_return");
    assert_eq!(
        serde_json::from_value::<Policy>(policy_json).unwrap(),
        Policy::default()
    );
}

proptest! {
    #[test]
    fn arbitrary_automatic_claims_never_displace_a_pin_and_order_is_irrelevant(
        assertions in prop::collection::vec((any::<bool>(), 1usize..SourceClass::ALL.len()), 0..40),
        returning in any::<bool>(),
    ) {
        let chosen = if returning { ReturnBehavior::Returns } else { ReturnBehavior::DoesNotReturn };
        let mut claims: Vec<_> = assertions.into_iter().map(|(returns, source)| {
            let value = if returns { ReturnBehavior::Returns } else { ReturnBehavior::DoesNotReturn };
            assertion(value, SourceClass::ALL[source]).build()
        }).collect();
        claims.push(assertion(chosen, SourceClass::HumanDecision).build());
        let first = run(&claims);
        claims.reverse();
        let second = run(&claims);
        prop_assert_eq!(&first, &second);
        prop_assert_eq!(resolved(&first), chosen);
        let unique: std::collections::BTreeSet<_> = claims.iter().map(Claim::id).collect();
        let fact = first.fact(&FactKey::builder().element(element(0x1000)).kind(FactKind::NoReturn).build()).unwrap();
        prop_assert_eq!(fact.standings().len(), unique.len());
    }
}
