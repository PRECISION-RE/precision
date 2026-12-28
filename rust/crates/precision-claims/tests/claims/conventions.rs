//! Per-component ABI arbitration, common storage and byte-proof constraints.
use crate::claim_fixtures::inputs::{current_input, other_input};
use crate::common::Spec;
use precision_abi::{
    CallingConventionName, ParameterIndex, RegisterSlice, ReturnIndex, StorageLocation,
    StoragePiece, ValueStorage,
};
use precision_binary_model::{BitCount, ByteCount, ImageStage, X86Register, X86Register32};
use precision_claims::{
    Claim, ClaimStanding, Combiner, ConflictCategory, ConstraintViolation, ConventionAssertion,
    EffectiveValue, EvidenceClass, FactComponent, FactKind, FactValue, ImageAnchor, KindPolicy,
    Policy, RankEntry, Resolution, ScalarValue, SourceClass, resolve,
};
use proptest::prelude::*;

fn location(register: X86Register32, offset: u64) -> StoragePiece {
    StoragePiece::builder()
        .value_offset(BitCount::new(offset))
        .location(StorageLocation::Register {
            slice: RegisterSlice::builder()
                .register(X86Register::General { register })
                .offset(BitCount::new(0))
                .size(BitCount::new(32))
                .build()
                .unwrap(),
        })
        .build()
}
fn storage(registers: &[X86Register32]) -> ValueStorage {
    ValueStorage::builder()
        .size(BitCount::new(registers.len() as u64 * 32))
        .pieces(
            registers
                .iter()
                .enumerate()
                .map(|(index, &register)| location(register, index as u64 * 32))
                .collect(),
        )
        .build()
        .unwrap()
}
fn parameter(index: u32, register: X86Register32) -> ConventionAssertion {
    ConventionAssertion::ParameterLocation {
        index: ParameterIndex::new(index),
        storage: storage(&[register]),
    }
}
fn cleanup(bytes: u64) -> ConventionAssertion {
    ConventionAssertion::StackCleanup {
        bytes: ByteCount::new(bytes),
    }
}
fn claim(assertion: ConventionAssertion, source: SourceClass) -> Spec {
    Spec::new(0x1000, FactValue::CallingConvention { assertion }, source)
}
fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}
fn effective<'a>(result: &'a Resolution, claim: &Claim) -> &'a ScalarValue<ConventionAssertion> {
    let EffectiveValue::CallingConvention { assertion, .. } =
        result.fact(&claim.content().fact()).unwrap().value()
    else {
        panic!("convention fact")
    };
    assertion
}
fn selected(result: &Resolution, claim: &Claim) -> ConventionAssertion {
    let ScalarValue::Resolved { support } = effective(result, claim) else {
        panic!("resolved convention")
    };
    support.value().clone()
}

#[test]
fn prototype_components_resolve_independently_without_a_whole_signature_winner() {
    let assertions = [
        ConventionAssertion::Label {
            name: CallingConventionName::new("__fastcall").unwrap(),
        },
        parameter(0, X86Register32::Ecx),
        parameter(1, X86Register32::Edx),
        ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(0),
            storage: storage(&[X86Register32::Eax, X86Register32::Edx]),
        },
        ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(1),
            storage: storage(&[X86Register32::Ecx, X86Register32::Ebx]),
        },
        cleanup(4),
    ];
    let mut claims: Vec<_> = assertions
        .iter()
        .cloned()
        .map(|assertion| claim(assertion, SourceClass::ImportedSource).build())
        .collect();
    let corrected = claim(
        parameter(1, X86Register32::Esi),
        SourceClass::BinaryDerivedProof,
    )
    .build();
    claims.push(corrected.clone());
    let result = run(&claims);
    assert_eq!(result.facts().len(), 6);
    for (original, expected) in claims.iter().take(6).zip(&assertions) {
        assert_eq!(
            selected(&result, original),
            if matches!(expected, ConventionAssertion::ParameterLocation { index, .. } if index.get() == 1)
            {
                parameter(1, X86Register32::Esi)
            } else {
                expected.clone()
            }
        );
    }
    assert_eq!(
        corrected.content().fact().component(),
        Some(FactComponent::Parameter {
            index: ParameterIndex::new(1)
        })
    );
    assert_ne!(claims[1].content().fact(), claims[3].content().fact());
    assert_eq!(result.conflicts().len(), 1);
}

#[test]
fn tied_locations_retain_the_exact_common_bits_and_all_support() {
    let first = claim(
        ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(1),
            storage: storage(&[X86Register32::Eax, X86Register32::Ecx]),
        },
        SourceClass::ImportedSource,
    )
    .build();
    let second = claim(
        ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(1),
            storage: storage(&[X86Register32::Eax, X86Register32::Edx]),
        },
        SourceClass::ImportedSource,
    )
    .build();
    let independent = claim(
        parameter(0, X86Register32::Ecx),
        SourceClass::ImportedSource,
    )
    .build();
    let result = run(&[first.clone(), second.clone(), independent.clone()]);
    let EffectiveValue::CallingConvention {
        assertion: ScalarValue::Unresolved { candidates },
        common_storage: Some(common),
    } = result.fact(&first.content().fact()).unwrap().value()
    else {
        panic!("tied locations retain common mapping")
    };
    assert_eq!(candidates.len(), 2);
    assert_eq!(common.value().size(), BitCount::new(64));
    assert!(!common.value().is_complete());
    assert_eq!(
        common.value().pieces().copied().collect::<Vec<_>>(),
        [location(X86Register32::Eax, 0)]
    );
    let mut ids = [first.id(), second.id()];
    ids.sort();
    assert_eq!(common.claims(), ids);
    assert_eq!(
        selected(&result, &independent),
        parameter(0, X86Register32::Ecx)
    );
    assert_eq!(result.conflicts().len(), 1);
    assert_eq!(
        result.conflicts()[0].fact().component(),
        Some(FactComponent::Return {
            index: ReturnIndex::new(1)
        })
    );
}

#[test]
fn human_pins_survive_proofs_with_explicit_constraint_evidence_and_retraction() {
    let human = claim(cleanup(0), SourceClass::HumanDecision).build();
    let proof = claim(cleanup(4), SourceClass::BinaryDerivedProof).build();
    let result = run(&[human.clone(), proof.clone()]);
    assert_eq!(selected(&result, &human), cleanup(0));
    assert!(
        result
            .conflicts()
            .iter()
            .any(|conflict| conflict.category() == ConflictCategory::DecisionContested)
    );
    let constraint = result
        .conflicts()
        .iter()
        .find(|conflict| conflict.category() == ConflictCategory::ConstraintViolation)
        .unwrap();
    let ConstraintViolation::CallingConventionProof { effective, proofs } =
        constraint.constraint().unwrap()
    else {
        panic!("typed ABI evidence")
    };
    assert_eq!(effective[0].value(), &cleanup(0));
    assert_eq!(effective[0].claims(), [human.id()]);
    assert_eq!(proofs[0].value(), &cleanup(4));
    assert_eq!(proofs[0].claims(), [proof.id()]);
    assert!(constraint.category().interrupts_by_default());
    let result = run(&[
        claim(cleanup(0), SourceClass::HumanDecision)
            .retracted()
            .build(),
        proof.clone(),
    ]);
    assert_eq!(selected(&result, &proof), cleanup(4));
    assert_eq!(result.conflicts(), []);
}

#[test]
fn proof_constraints_ignore_policy_rank_but_respect_applicability_and_retirement() {
    let debug = claim(cleanup(0), SourceClass::DebugInformation).build();
    let proof = claim(cleanup(4), SourceClass::BinaryDerivedProof).build();
    let defaults = Policy::default();
    let policy = Policy::builder()
        .names(defaults.base(FactKind::Name).clone())
        .comments(defaults.base(FactKind::Comment).clone())
        .calling_convention(
            KindPolicy::builder()
                .combiner(Combiner::PickOne)
                .ranking(vec![RankEntry::any(SourceClass::DebugInformation)])
                .build(),
        )
        .build()
        .unwrap();
    let result = resolve(&[debug.clone(), proof.clone()], &policy, &[current_input()]);
    assert_eq!(selected(&result, &debug), cleanup(0));
    assert_eq!(
        result.fact(&debug.content().fact()).unwrap().standings()[&proof.id()],
        ClaimStanding::Unranked
    );
    assert_eq!(result.conflicts().len(), 1);
    assert_eq!(
        result.conflicts()[0].category(),
        ConflictCategory::ConstraintViolation
    );
    for excluded in [
        claim(cleanup(4), SourceClass::BinaryDerivedProof)
            .retracted()
            .build(),
        claim(cleanup(4), SourceClass::BinaryDerivedProof)
            .anchor(
                ImageAnchor::builder()
                    .input(other_input())
                    .stage(ImageStage::RuntimeImage)
                    .build(),
            )
            .build(),
    ] {
        let result = resolve(
            &[debug.clone(), excluded],
            &policy,
            &[current_input(), other_input()],
        );
        assert_eq!(result.conflicts(), []);
    }
}

#[test]
fn partial_matching_locations_do_not_fabricate_byte_proof_constraints() {
    let full = storage(&[X86Register32::Eax, X86Register32::Ecx]);
    let partial = ValueStorage::builder()
        .size(BitCount::new(64))
        .pieces(vec![location(X86Register32::Eax, 0)])
        .build()
        .unwrap();
    let debug = claim(
        ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(0),
            storage: full,
        },
        SourceClass::DebugInformation,
    )
    .build();
    let proof = claim(
        ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(0),
            storage: partial,
        },
        SourceClass::BinaryDerivedProof,
    )
    .build();
    let result = run(&[debug.clone(), proof]);
    assert!(
        result
            .conflicts()
            .iter()
            .all(|conflict| conflict.constraint().is_none())
    );
    let incompatible = claim(
        ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(0),
            storage: storage(&[X86Register32::Ebx, X86Register32::Edx]),
        },
        SourceClass::BinaryDerivedProof,
    )
    .build();
    assert!(
        run(&[debug, incompatible])
            .conflicts()
            .iter()
            .any(|conflict| conflict.constraint().is_some())
    );
}

#[test]
fn default_convention_priorities_follow_the_decided_evidence_rows() {
    let expected = vec![
        RankEntry::any(SourceClass::HumanDecision),
        RankEntry::only()
            .source(SourceClass::DebugInformation)
            .evidence(EvidenceClass::Exact)
            .build(),
        RankEntry::any(SourceClass::BinaryDerivedProof),
        RankEntry::any(SourceClass::ImportedSource),
        RankEntry::only()
            .source(SourceClass::LibrarySignature)
            .evidence(EvidenceClass::Exact)
            .build(),
        RankEntry::any(SourceClass::TypeLibrary),
        RankEntry::only()
            .source(SourceClass::DebugInformation)
            .evidence(EvidenceClass::Reanchored)
            .build(),
        RankEntry::any(SourceClass::ForeignImport),
        RankEntry::any(SourceClass::LlmDecision),
        RankEntry::any(SourceClass::AnalysisHeuristic),
        RankEntry::any(SourceClass::LlmSuggestion),
    ];
    assert_eq!(
        Policy::default()
            .base(FactKind::CallingConvention)
            .ranking(),
        expected
    );
    let claims = [
        claim(cleanup(0), SourceClass::ImportedSource).build(),
        claim(cleanup(4), SourceClass::BinaryDerivedProof).build(),
        claim(cleanup(8), SourceClass::DebugInformation).build(),
    ];
    assert_eq!(selected(&run(&claims), &claims[0]), cleanup(8));
    let dynamic = claim(cleanup(4), SourceClass::DynamicObservation).build();
    assert_eq!(
        run(std::slice::from_ref(&dynamic))
            .fact(&dynamic.content().fact())
            .unwrap()
            .standings()[&dynamic.id()],
        ClaimStanding::Unranked
    );
    let nonexact = claim(cleanup(4), SourceClass::LibrarySignature)
        .evidence(EvidenceClass::Reanchored)
        .build();
    assert_eq!(
        run(std::slice::from_ref(&nonexact))
            .fact(&nonexact.content().fact())
            .unwrap()
            .standings()[&nonexact.id()],
        ClaimStanding::Unranked
    );
}

#[test]
fn convention_identifiers_include_scope_storage_and_every_semantic_quantity() {
    let base = claim(
        parameter(0, X86Register32::Ecx),
        SourceClass::ImportedSource,
    )
    .build();
    let mut values = vec![
        parameter(0, X86Register32::Ecx),
        parameter(1, X86Register32::Ecx),
        parameter(0, X86Register32::Edx),
        ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(0),
            storage: storage(&[X86Register32::Ecx]),
        },
        cleanup(0),
        cleanup(4),
        ConventionAssertion::Label {
            name: CallingConventionName::new("__fastcall").unwrap(),
        },
    ];
    values.push(ConventionAssertion::ParameterLocation {
        index: ParameterIndex::new(0),
        storage: ValueStorage::builder()
            .size(BitCount::new(32))
            .pieces(vec![
                StoragePiece::builder()
                    .value_offset(BitCount::new(8))
                    .location(StorageLocation::Register {
                        slice: RegisterSlice::builder()
                            .register(X86Register::General {
                                register: X86Register32::Ecx,
                            })
                            .offset(BitCount::new(8))
                            .size(BitCount::new(8))
                            .build()
                            .unwrap(),
                    })
                    .build(),
            ])
            .build()
            .unwrap(),
    });
    let claims: Vec<_> = values
        .into_iter()
        .map(|value| claim(value, SourceClass::ImportedSource).build())
        .collect();
    let ids: std::collections::BTreeSet<_> = claims.iter().map(Claim::id).collect();
    assert_eq!(ids.len(), claims.len());
    assert_eq!(claims[0].id(), base.id());
    for claim in claims {
        assert_eq!(
            serde_json::from_str::<Claim>(&serde_json::to_string(&claim).unwrap()).unwrap(),
            claim
        );
    }
}

proptest! {
    #[test]
    fn parameter_ties_are_scoped_and_independent_of_claim_order(index in any::<u32>(), cleanup_bytes in any::<u64>()) {
        let claims = [claim(parameter(index, X86Register32::Ecx), SourceClass::ImportedSource).build(),
            claim(parameter(index, X86Register32::Edx), SourceClass::ImportedSource).build(),
            claim(cleanup(cleanup_bytes), SourceClass::ImportedSource).build()];
        let result = run(&claims);
        prop_assert!(matches!(effective(&result, &claims[0]), ScalarValue::Unresolved { .. }), "equal parameter evidence remains unresolved");
        prop_assert_eq!(selected(&result, &claims[2]), cleanup(cleanup_bytes));
        prop_assert_eq!(result.conflicts().len(), 1);
        prop_assert_eq!(result.conflicts()[0].fact().component(), Some(FactComponent::Parameter { index: ParameterIndex::new(index) }));
        let repeated: Vec<_> = claims.iter().rev().chain(&claims).cloned().collect();
        prop_assert_eq!(run(&repeated), result);
    }
}
