//! Independent layout/prototype arbitration and retained observation constraints.
use super::common::Spec;
use crate::claim_fixtures::inputs::{current_input, other_input};
use precision_binary_model::{BitCount, ElementCount, ImageStage};
use precision_claims::*;
use precision_types::{FieldIndex, FieldName, ParameterListKind, TypeId};

fn size(bits: u64) -> DataTypeAssertion {
    DataTypeAssertion::Size {
        bits: BitCount::new(bits),
    }
}
fn minimum(bits: u64) -> DataTypeAssertion {
    DataTypeAssertion::MinimumSize {
        bits: BitCount::new(bits),
    }
}
fn data(assertion: DataTypeAssertion, source: SourceClass) -> Claim {
    Spec::new(0x1000, FactValue::DataType { assertion }, source).build()
}
fn independent(claim: &Claim) -> Claim {
    let content = claim.content();
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(Element::Type {
                type_id: TypeId::from_digest([1; 32]),
            })
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .maybe_anchor(content.anchor())
            .build()
            .unwrap(),
    )
}
fn selected<'a>(result: &'a Resolution, claim: &Claim) -> &'a ScalarValue<DataTypeAssertion> {
    let EffectiveValue::DataType { assertion } =
        result.fact(&claim.content().fact()).unwrap().value()
    else {
        panic!("data slot")
    };
    assertion
}
fn support<T>(value: &ScalarValue<T>) -> &ValueSupport<T> {
    let ScalarValue::Resolved { support } = value else {
        panic!("resolved assertion")
    };
    support
}
fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}

#[test]
fn observations_refute_small_automatic_sizes_without_inventing_a_replacement() {
    let declared = data(size(32), SourceClass::DebugInformation);
    let observed = data(minimum(64), SourceClass::DynamicObservation);
    let result = run(&[declared.clone(), observed.clone()]);
    assert_eq!(selected(&result, &declared), &ScalarValue::Absent);
    let fact = result.fact(&declared.content().fact()).unwrap();
    assert_eq!(fact.standings()[&declared.id()], ClaimStanding::Overruled);
    assert_eq!(fact.standings()[&observed.id()], ClaimStanding::Unranked);
    let constraint = result
        .conflicts()
        .iter()
        .find_map(Conflict::constraint)
        .unwrap();
    let ConstraintViolation::DataTypeEvidence {
        declarations,
        evidence,
        ..
    } = constraint
    else {
        panic!("typed data evidence")
    };
    assert_eq!(declarations[0].value(), &size(32));
    assert_eq!(declarations[0].claims(), [declared.id()]);
    assert_eq!(evidence[0].value(), &minimum(64));
    assert_eq!(evidence[0].claims(), [observed.id()]);
    let restored = run(&[observed.retracted(), declared.clone()]);
    assert_eq!(support(selected(&restored, &declared)).value(), &size(32));
    assert_eq!(restored.conflicts(), []);
}

#[test]
fn compatible_surviving_declarations_remain_effective_but_human_sizes_stay_pinned() {
    let small = data(size(32), SourceClass::DebugInformation);
    let wide = data(size(128), SourceClass::ImportedSource);
    let observation = data(minimum(64), SourceClass::DynamicObservation);
    let result = run(&[small.clone(), wide.clone(), observation.clone()]);
    assert_eq!(support(selected(&result, &small)).value(), &size(128));
    let human = data(size(32), SourceClass::HumanDecision);
    let pinned = run(&[human.clone(), observation, wide]);
    assert_eq!(support(selected(&pinned, &human)).claims(), [human.id()]);
    assert!(pinned.conflicts().iter().any(|conflict| matches!(
        conflict.constraint(),
        Some(ConstraintViolation::DataTypeEvidence { .. })
    )));
}

#[test]
fn compatible_survivor_support_is_retained_in_checked_constraint_reviews() {
    let small = data(size(32), SourceClass::DebugInformation);
    let wide = data(size(128), SourceClass::ImportedSource);
    let observation = data(minimum(64), SourceClass::DynamicObservation);
    let mut claims = vec![small.clone(), wide.clone(), observation.clone()];
    claims.sort_unstable_by_key(Claim::id);
    let result = run(&claims);
    let conflict = result
        .conflicts()
        .iter()
        .find(|conflict| {
            matches!(
                conflict.constraint(),
                Some(ConstraintViolation::DataTypeEvidence { .. })
            )
        })
        .unwrap();
    assert_eq!(support(selected(&result, &small)).claims(), [wide.id()]);
    assert_eq!(
        conflict.claims(),
        claims.iter().map(Claim::id).collect::<Vec<_>>()
    );
    assert_eq!(
        conflict.outcome(),
        &ConflictOutcome::Chosen {
            claims: vec![wide.id()]
        }
    );
    let without_survivor = run(&[small.clone(), observation.clone()]);
    let original = without_survivor
        .conflicts()
        .iter()
        .find(|conflict| {
            matches!(
                conflict.constraint(),
                Some(ConstraintViolation::DataTypeEvidence { .. })
            )
        })
        .unwrap();
    assert_ne!(conflict.id(), original.id());
    let Some(ConstraintViolation::DataTypeEvidence {
        declarations,
        evidence,
        ..
    }) = conflict.constraint()
    else {
        panic!("typed data constraint");
    };
    assert_eq!(declarations[0].claims(), [small.id()]);
    assert_eq!(declarations[0].value(), &size(32));
    assert_eq!(evidence[0].claims(), [observation.id()]);
    assert_eq!(evidence[0].value(), &minimum(64));
    conflict.validate().unwrap();
    let restored: Conflict =
        serde_json::from_slice(&serde_json::to_vec(conflict).unwrap()).unwrap();
    assert_eq!(restored, *conflict);
    let review = ConflictAcknowledgement::builder()
        .conflict(conflict.clone())
        .policy(Policy::default().for_fact(&conflict.fact()).clone())
        .claims(claims.clone())
        .reviewed_by(wide.content().attribution().clone())
        .build()
        .unwrap();
    assert_eq!(review.claims(), claims);
    let restored: ConflictAcknowledgement =
        serde_json::from_slice(&serde_json::to_vec(&review).unwrap()).unwrap();
    assert_eq!(restored, review);
    let reordered = run(&[observation, wide, small]);
    assert_eq!(reordered, result);
}

#[test]
fn field_ties_do_not_erase_other_fields_or_other_properties() {
    let field = FieldIndex::new(0);
    let left = independent(&data(
        DataTypeAssertion::FieldName {
            index: field,
            name: FieldName::new("left").unwrap(),
        },
        SourceClass::DebugInformation,
    ));
    let right = independent(&data(
        DataTypeAssertion::FieldName {
            index: field,
            name: FieldName::new("right").unwrap(),
        },
        SourceClass::DebugInformation,
    ));
    let offset = independent(&data(
        DataTypeAssertion::FieldOffset {
            index: field,
            bits: BitCount::new(7),
        },
        SourceClass::DebugInformation,
    ));
    let next = independent(&data(
        DataTypeAssertion::FieldName {
            index: FieldIndex::new(1),
            name: FieldName::new("next").unwrap(),
        },
        SourceClass::DebugInformation,
    ));
    let claims = [left.clone(), right.clone(), offset.clone(), next.clone()];
    let result = resolve(&claims, &Policy::default(), &[]);
    assert!(
        matches!(selected(&result, &left), ScalarValue::Unresolved { candidates } if candidates.len() == 2)
    );
    for claim in [offset, next] {
        assert_eq!(support(selected(&result, &claim)).claims(), [claim.id()]);
    }
    assert_eq!(result.conflicts().len(), 1);
    assert_eq!(result.conflicts()[0].fact(), left.content().fact());
}

#[test]
fn unanchored_debug_definitions_apply_but_address_assignments_never_rank_under_custom_policy() {
    let original = data(size(32), SourceClass::DebugInformation);
    let content = original.content();
    let definition = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(Element::Type {
                type_id: TypeId::from_digest([1; 32]),
            })
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(EvidenceClass::Exact)
            .anchor(
                ImageAnchor::builder()
                    .input(other_input())
                    .stage(ImageStage::RuntimeImage)
                    .build(),
            )
            .build()
            .unwrap(),
    );
    let result = resolve(std::slice::from_ref(&definition), &Policy::default(), &[]);
    assert_eq!(
        support(selected(&result, &definition)).claims(),
        [definition.id()]
    );
    let custom = KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(vec![
            RankEntry::any(SourceClass::DebugInformation),
            RankEntry::any(SourceClass::DynamicObservation),
        ])
        .build();
    let policy = Policy::builder()
        .names(Policy::default().base(FactKind::Name).clone())
        .comments(Policy::default().base(FactKind::Comment).clone())
        .data_type(custom)
        .build()
        .unwrap();
    let unanchored = Spec::new(
        0x1000,
        FactValue::DataType {
            assertion: size(32),
        },
        SourceClass::DebugInformation,
    )
    .evidence(EvidenceClass::Unanchored)
    .build();
    let dynamic = data(size(128), SourceClass::DynamicObservation);
    let result = resolve(
        &[unanchored.clone(), dynamic.clone()],
        &policy,
        &[current_input()],
    );
    assert_eq!(selected(&result, &unanchored), &ScalarValue::Absent);
    for claim in [unanchored, dynamic] {
        assert_eq!(
            result.facts()[0].standings()[&claim.id()],
            ClaimStanding::Unranked
        );
    }
}

#[test]
fn redundant_function_type_wrappers_have_one_canonical_value_and_claim_identity() {
    let type_id = TypeId::from_digest([7; 32]);
    let direct = data(
        DataTypeAssertion::Type { type_id },
        SourceClass::TypeLibrary,
    );
    let nested = data(
        DataTypeAssertion::Prototype {
            assertion: PrototypeAssertion::Type { type_id },
        },
        SourceClass::TypeLibrary,
    );
    assert_eq!(direct, nested);
    assert_eq!(
        serde_json::to_vec(&direct).unwrap(),
        serde_json::to_vec(&nested).unwrap()
    );
    assert_eq!(run(&[direct, nested]).conflicts(), []);
}

#[test]
fn prototype_count_proofs_preserve_pins_and_separate_parameter_and_return_types() {
    let count = |count| FactValue::Prototype {
        assertion: PrototypeAssertion::ParameterCount {
            count: ElementCount::new(count),
        },
    };
    let declared = Spec::new(0x1000, count(2), SourceClass::ImportedSource).build();
    let proof = Spec::new(0x1000, count(3), SourceClass::BinaryDerivedProof).build();
    let observation = Spec::new(0x1000, count(3), SourceClass::DynamicObservation).build();
    let observed = run(&[declared.clone(), observation]);
    let EffectiveValue::Prototype { assertion } =
        observed.fact(&declared.content().fact()).unwrap().value()
    else {
        panic!("prototype")
    };
    assert_eq!(support(assertion).claims(), [declared.id()]);
    assert_eq!(observed.conflicts(), []);
    let result = run(&[declared.clone(), proof.clone()]);
    assert!(matches!(
        result.fact(&declared.content().fact()).unwrap().value(),
        EffectiveValue::Prototype {
            assertion: ScalarValue::Absent
        }
    ));
    assert!(result.conflicts().iter().any(|c| matches!(
        c.constraint(),
        Some(ConstraintViolation::PrototypeEvidence { .. })
    )));
    let human = Spec::new(0x1000, count(2), SourceClass::HumanDecision).build();
    let result = run(&[human.clone(), proof]);
    let EffectiveValue::Prototype { assertion } =
        result.fact(&human.content().fact()).unwrap().value()
    else {
        panic!("prototype")
    };
    assert_eq!(support(assertion).claims(), [human.id()]);
    let type_id = TypeId::from_digest([1; 32]);
    let assertions = [
        PrototypeAssertion::ParameterType {
            index: precision_abi::ParameterIndex::new(0),
            type_id,
        },
        PrototypeAssertion::ReturnType {
            index: precision_abi::ReturnIndex::new(0),
            type_id,
        },
        PrototypeAssertion::ParameterList {
            kind: ParameterListKind::Variadic,
        },
    ];
    let claims: Vec<_> = assertions
        .into_iter()
        .map(|assertion| {
            Spec::new(
                0x1000,
                FactValue::Prototype { assertion },
                SourceClass::DebugInformation,
            )
            .build()
        })
        .collect();
    let result = run(&claims);
    assert_eq!(result.facts().len(), 3);
    assert_eq!(result.conflicts(), []);
}

proptest::proptest! {
    #[test]
    fn minimum_width_constraints_match_numeric_order_and_ignore_claim_order(declared in proptest::prelude::any::<u64>(), observed in proptest::prelude::any::<u64>()) {
        let declaration = data(size(declared), SourceClass::DebugInformation);
        let observation = data(minimum(observed), SourceClass::DynamicObservation);
        let result = run(&[declaration.clone(), observation.clone()]);
        proptest::prop_assert_eq!(&result, &run(&[observation.clone(), declaration.clone(), observation]));
        let value = selected(&result, &declaration);
        proptest::prop_assert_eq!(matches!(value, ScalarValue::Absent), observed > declared);
        proptest::prop_assert_eq!(result.conflicts().iter().any(|c| c.constraint().is_some()), observed > declared);
    }
}

#[test]
fn downgraded_debug_evidence_cannot_win_a_tie_using_its_original_exact_metadata() {
    let source = data(size(32), SourceClass::DebugInformation);
    let template = source.content();
    let subject = Element::Type {
        type_id: TypeId::from_digest([1; 32]),
    };
    let claim = |assertion, evidence| {
        Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(subject)
                .value(FactValue::DataType { assertion })
                .source(template.source())
                .producer(template.producer().clone())
                .attribution(template.attribution().clone())
                .evidence(evidence)
                .anchor(
                    ImageAnchor::builder()
                        .input(other_input())
                        .stage(ImageStage::RuntimeImage)
                        .build(),
                )
                .build()
                .unwrap(),
        )
    };
    let exact_metadata = claim(size(32), EvidenceClass::Exact);
    let unanchored = claim(size(64), EvidenceClass::Unanchored);
    let result = resolve(
        &[exact_metadata.clone(), unanchored],
        &Policy::default(),
        &[],
    );
    assert!(
        matches!(selected(&result, &exact_metadata), ScalarValue::Unresolved { candidates } if candidates.len() == 2)
    );
    assert_eq!(exact_metadata.content().evidence(), EvidenceClass::Exact);
}
