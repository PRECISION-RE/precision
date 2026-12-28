//! Referenced definition proofs, retained graph support and stable human decisions.
use super::common::Spec;
use crate::claim_fixtures::inputs::{current_input, other_input};
use precision_abi::{ParameterIndex, ReturnIndex};
use precision_binary_model::{BitCount, ImageStage};
use precision_claims::*;
use precision_types::{
    FieldIndex, PrimitiveEncoding, TypeId, TypeMismatch, TypeRelation, TypeShape,
};

fn identity(index: u8) -> TypeId {
    TypeId::from_digest([index; 32])
}
fn definition(type_id: TypeId, assertion: DataTypeAssertion) -> Claim {
    let template = Spec::new(
        1,
        FactValue::DataType { assertion },
        SourceClass::HumanDecision,
    )
    .build();
    let content = template.content();
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(Element::Type { type_id })
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build()
            .unwrap(),
    )
}
fn definitions() -> Vec<Claim> {
    let mut claims = Vec::new();
    for (index, bits) in [(1, 32), (2, 64)] {
        claims.push(definition(
            identity(index),
            DataTypeAssertion::Shape {
                shape: TypeShape::Primitive {
                    encoding: PrimitiveEncoding::SignedInteger,
                },
            },
        ));
        claims.push(definition(
            identity(index),
            DataTypeAssertion::Size {
                bits: BitCount::new(bits),
            },
        ));
    }
    claims
}
fn assigned(type_id: TypeId, source: SourceClass) -> Claim {
    Spec::new(
        0x1000,
        FactValue::DataType {
            assertion: DataTypeAssertion::Type { type_id },
        },
        source,
    )
    .build()
}
fn run(claims: &[Claim]) -> Resolution {
    resolve(claims, &Policy::default(), &[current_input()])
}
fn selected(result: &Resolution, claim: &Claim) -> Option<TypeId> {
    match result.fact(&claim.content().fact()).unwrap().value() {
        EffectiveValue::DataType {
            assertion: ScalarValue::Resolved { support },
        } => support.value().referenced_type(),
        EffectiveValue::Prototype {
            assertion: ScalarValue::Resolved { support },
        } => support.value().referenced_type(),
        EffectiveValue::DataType {
            assertion: ScalarValue::Absent,
        }
        | EffectiveValue::Prototype {
            assertion: ScalarValue::Absent,
        } => None,
        _ => panic!("resolved or absent type assertion"),
    }
}

fn observed(value: i128, field: Option<FieldIndex>, source: SourceClass) -> Claim {
    let value = precision_types::IntegerValue::from_signed_bytes_be(&value.to_be_bytes());
    let assertion = field.map_or_else(
        || DataTypeAssertion::ObservedInteger {
            value: value.clone(),
        },
        |index| DataTypeAssertion::FieldObservedInteger {
            index,
            value: value.clone(),
        },
    );
    Spec::new(0x1000, FactValue::DataType { assertion }, source).build()
}

#[test]
fn integer_observations_refute_out_of_range_assignments_and_retain_exact_proof() {
    let declared = assigned(identity(1), SourceClass::DebugInformation);
    let observation = observed(1_i128 << 31, None, SourceClass::DynamicObservation);
    let mut claims = definitions();
    claims.extend([declared.clone(), observation.clone()]);
    let result = run(&claims);
    assert_eq!(selected(&result, &declared), None);
    let conflict = result
        .conflicts()
        .iter()
        .find(|conflict| conflict.constraint().is_some())
        .unwrap();
    let ConstraintViolation::DataTypeEvidence {
        integers,
        definitions,
        declarations,
        evidence,
        comparisons,
    } = conflict.constraint().unwrap()
    else {
        panic!("integer constraint");
    };
    assert_eq!(comparisons.as_slice(), []);
    assert_eq!(integers.len(), 1);
    assert_eq!(integers[0].declared_type(), identity(1));
    assert_eq!(
        integers[0].value(),
        &precision_types::IntegerValue::from_signed_bytes_be(&(1_i128 << 31).to_be_bytes())
    );
    assert_eq!(
        integers[0].violation(),
        Some(&precision_types::IntegerRangeViolation::Signed {
            type_id: identity(1),
            bits: BitCount::new(32)
        })
    );
    assert_eq!(integers[0].definitions(), &[identity(1)]);
    assert_eq!(definitions.len(), 2);
    assert_eq!(declarations[0].claims(), [declared.id()]);
    assert_eq!(evidence[0].claims(), [observation.id()]);
    let mut expected = vec![
        claims[0].id(),
        claims[1].id(),
        declared.id(),
        observation.id(),
    ];
    expected.sort_unstable();
    assert_eq!(conflict.claims(), expected);
    let mut reversed = claims.clone();
    reversed.reverse();
    reversed.extend(claims.clone());
    assert_eq!(run(&reversed), result);
    claims.pop();
    claims.push(observation.retracted());
    assert_eq!(selected(&run(&claims), &declared), Some(identity(1)));
}

#[test]
fn observed_values_preserve_surviving_types_and_human_pins() {
    let declared = assigned(identity(1), SourceClass::DebugInformation);
    let survivor = assigned(identity(2), SourceClass::ImportedSource);
    let observation = observed(1_i128 << 31, None, SourceClass::DynamicObservation);
    let mut claims = definitions();
    claims.extend([declared.clone(), survivor, observation]);
    assert_eq!(selected(&run(&claims), &declared), Some(identity(2)));
    let pin = assigned(identity(1), SourceClass::HumanDecision);
    claims.push(pin.clone());
    let result = run(&claims);
    assert_eq!(selected(&result, &pin), Some(identity(1)));
    assert!(result.conflicts().iter().any(|conflict|matches!(conflict.constraint(),Some(ConstraintViolation::DataTypeEvidence {integers,..}) if integers.len()==1)));
}

#[test]
fn integer_evidence_obeys_image_anchors_and_never_becomes_a_ranked_replacement() {
    let declared = assigned(identity(1), SourceClass::DebugInformation);
    let mismatched = Spec::new(
        0x1000,
        FactValue::DataType {
            assertion: DataTypeAssertion::ObservedInteger {
                value: precision_types::IntegerValue::from_signed_bytes_be(&[0, 128, 0, 0, 0]),
            },
        },
        SourceClass::DynamicObservation,
    )
    .anchor(
        ImageAnchor::builder()
            .input(other_input())
            .stage(ImageStage::RuntimeImage)
            .build(),
    )
    .build();
    let mut claims = definitions();
    claims.extend([declared.clone(), mismatched]);
    assert_eq!(
        selected(
            &resolve(
                &claims,
                &Policy::default(),
                &[current_input(), other_input()]
            ),
            &declared
        ),
        Some(identity(1))
    );
    let observation = observed(9999, None, SourceClass::HumanDecision);
    let policy = Policy::builder()
        .names(Policy::default().base(FactKind::Name).clone())
        .comments(Policy::default().base(FactKind::Comment).clone())
        .data_type(
            KindPolicy::builder()
                .combiner(Combiner::PickOne)
                .ranking(vec![
                    RankEntry::any(SourceClass::HumanDecision),
                    RankEntry::any(SourceClass::DynamicObservation),
                ])
                .build(),
        )
        .build()
        .unwrap();
    let result = resolve(
        std::slice::from_ref(&observation),
        &policy,
        &[current_input()],
    );
    assert_eq!(selected(&result, &observation), None);
    assert_eq!(
        result
            .fact(&observation.content().fact())
            .unwrap()
            .standings()[&observation.id()],
        ClaimStanding::Unranked
    );
}

#[test]
fn field_integer_observations_constrain_only_the_matching_field_type() {
    let field = |index| {
        Spec::new(
            0x1000,
            FactValue::DataType {
                assertion: DataTypeAssertion::FieldType {
                    index: FieldIndex::new(index),
                    type_id: identity(1),
                },
            },
            SourceClass::DebugInformation,
        )
        .build()
    };
    let first = field(0);
    let second = field(1);
    let assigned = assigned(identity(1), SourceClass::DebugInformation);
    let mut claims = definitions();
    claims.extend([
        first.clone(),
        second.clone(),
        assigned.clone(),
        observed(
            1_i128 << 31,
            Some(FieldIndex::new(0)),
            SourceClass::BinaryDerivedProof,
        ),
    ]);
    let result = run(&claims);
    assert_eq!(selected(&result, &first), None);
    assert_eq!(selected(&result, &second), Some(identity(1)));
    assert_eq!(selected(&result, &assigned), Some(identity(1)));
}

#[test]
fn unavailable_or_tied_integer_definitions_cannot_refute_a_type() {
    let declared = assigned(identity(1), SourceClass::DebugInformation);
    let observation = observed(1_i128 << 31, None, SourceClass::DynamicObservation);
    let mut claims = vec![declared.clone(), observation.clone()];
    assert_eq!(selected(&run(&claims), &declared), Some(identity(1)));
    claims.extend(definitions());
    claims.push(definition(
        identity(1),
        DataTypeAssertion::Size {
            bits: BitCount::new(64),
        },
    ));
    assert_eq!(selected(&run(&claims), &declared), Some(identity(1)));
    assert!(!run(&claims).conflicts().iter().any(|conflict| matches!(
        conflict.constraint(),
        Some(ConstraintViolation::DataTypeEvidence { .. })
    )));
}

#[test]
fn enum_alias_integer_constraints_retain_each_consulted_definition() {
    let alias = identity(3);
    let enumeration = identity(4);
    let declared = assigned(alias, SourceClass::DebugInformation);
    let mut claims = definitions();
    claims.extend([
        definition(
            alias,
            DataTypeAssertion::Shape {
                shape: TypeShape::Alias {
                    target: enumeration,
                },
            },
        ),
        definition(
            enumeration,
            DataTypeAssertion::Shape {
                shape: TypeShape::Enumeration {
                    underlying: Some(identity(1)),
                },
            },
        ),
        declared.clone(),
        observed(1_i128 << 31, None, SourceClass::DynamicObservation),
    ]);
    let result = run(&claims);
    assert_eq!(selected(&result, &declared), None);
    let conflict = result
        .conflicts()
        .iter()
        .find(|conflict| conflict.constraint().is_some())
        .unwrap();
    let ConstraintViolation::DataTypeEvidence {
        integers,
        definitions,
        ..
    } = conflict.constraint().unwrap()
    else {
        panic!("integer constraint");
    };
    assert_eq!(
        integers[0].definitions(),
        &[identity(1), alias, enumeration]
    );
    assert_eq!(definitions.len(), 4);
    assert_eq!(conflict.claims().len(), 6);
}
#[test]
fn data_observations_refute_incompatible_assignments_with_every_definition_claim_retained() {
    let declared = assigned(identity(1), SourceClass::DebugInformation);
    let observed = assigned(identity(2), SourceClass::DynamicObservation);
    let mut claims = definitions();
    claims.extend([declared.clone(), observed.clone()]);
    let result = run(&claims);
    assert_eq!(selected(&result, &declared), None);
    let constraint = result
        .conflicts()
        .iter()
        .find(|conflict| conflict.constraint().is_some())
        .unwrap();
    assert_eq!(constraint.claims().len(), claims.len());
    for claim in &claims {
        assert!(constraint.claims().contains(&claim.id()));
    }
    let ConstraintViolation::DataTypeEvidence {
        comparisons,
        definitions,
        declarations,
        evidence,
        ..
    } = constraint.constraint().unwrap()
    else {
        panic!("data proof")
    };
    assert_eq!(comparisons.len(), 1);
    assert_eq!(definitions.len(), 4);
    assert_eq!(declarations[0].claims(), [declared.id()]);
    assert_eq!(evidence[0].claims(), [observed.id()]);
    assert!(
        matches!(comparisons[0].relation(), TypeRelation::Incompatible { mismatch }
            if matches!(mismatch, TypeMismatch::Width {left_bits,right_bits,..}
                if left_bits.get()==64 && right_bits.get()==32))
    );
    assert!(
        definitions
            .iter()
            .all(|property| property.fact().element().type_id().is_some())
    );
    let mut reversed = claims.clone();
    reversed.reverse();
    reversed.extend(claims.clone());
    assert_eq!(run(&reversed), result);
    let mut restored = claims;
    restored.pop();
    restored.push(observed.retracted());
    assert_eq!(selected(&run(&restored), &declared), Some(identity(1)));
}
#[test]
fn compatible_survivors_and_human_pins_preserve_their_own_support() {
    let declared = assigned(identity(1), SourceClass::DebugInformation);
    let survivor = assigned(identity(2), SourceClass::ImportedSource);
    let observation = assigned(identity(2), SourceClass::DynamicObservation);
    let mut claims = definitions();
    claims.extend([declared.clone(), survivor, observation.clone()]);
    assert_eq!(selected(&run(&claims), &declared), Some(identity(2)));
    let pin = assigned(identity(1), SourceClass::HumanDecision);
    claims.push(pin.clone());
    let result = run(&claims);
    assert_eq!(selected(&result, &pin), Some(identity(1)));
    let EffectiveValue::DataType {
        assertion: ScalarValue::Resolved { support },
    } = result.fact(&pin.content().fact()).unwrap().value()
    else {
        panic!("pin")
    };
    let mut agreeing = vec![declared.id(), pin.id()];
    agreeing.sort_unstable();
    assert_eq!(support.claims(), agreeing);
    assert!(result.conflicts().iter().any(|conflict| matches!(
        conflict.constraint(),
        Some(ConstraintViolation::DataTypeEvidence { .. })
    )));
}
#[test]
fn unresolved_or_retracted_definitions_cannot_prove_a_width_mismatch() {
    let declared = assigned(identity(1), SourceClass::DebugInformation);
    let observed = assigned(identity(2), SourceClass::DynamicObservation);
    let mut claims = definitions();
    claims.extend([declared.clone(), observed]);
    let duplicate_width = definition(
        identity(1),
        DataTypeAssertion::Size {
            bits: BitCount::new(64),
        },
    );
    claims.push(duplicate_width);
    let result = run(&claims);
    assert_eq!(selected(&result, &declared), Some(identity(1)));
    assert!(!result.conflicts().iter().any(|conflict| matches!(
        conflict.constraint(),
        Some(ConstraintViolation::DataTypeEvidence { .. })
    )));
    claims.pop();
    let removed = claims.remove(1);
    claims.push(removed.retracted());
    assert_eq!(selected(&run(&claims), &declared), Some(identity(1)));
}
#[test]
fn field_parameter_and_return_types_use_the_same_definition_owner() {
    let field = FieldIndex::new(7);
    let values = |id| {
        [
            FactValue::DataType {
                assertion: DataTypeAssertion::FieldType {
                    index: field,
                    type_id: id,
                },
            },
            FactValue::DataType {
                assertion: DataTypeAssertion::Prototype {
                    assertion: PrototypeAssertion::ParameterType {
                        index: ParameterIndex::new(7),
                        type_id: id,
                    },
                },
            },
            FactValue::Prototype {
                assertion: PrototypeAssertion::ParameterType {
                    index: ParameterIndex::new(7),
                    type_id: id,
                },
            },
            FactValue::Prototype {
                assertion: PrototypeAssertion::ReturnType {
                    index: ReturnIndex::new(7),
                    type_id: id,
                },
            },
        ]
    };
    for (declaration, proof) in values(identity(1)).into_iter().zip(values(identity(2))) {
        let declared = Spec::new(1, declaration, SourceClass::DebugInformation).build();
        let proof = Spec::new(1, proof, SourceClass::BinaryDerivedProof).build();
        let mut claims = definitions();
        claims.extend([declared.clone(), proof]);
        let result = run(&claims);
        assert_eq!(selected(&result, &declared), None);
        let conflict = result
            .conflicts()
            .iter()
            .find(|conflict| conflict.constraint().is_some())
            .unwrap();
        assert_eq!(conflict.claims().len(), 6);
    }
}
#[test]
fn mismatched_observations_and_dynamic_prototypes_never_refute_assignments() {
    let declared = assigned(identity(1), SourceClass::DebugInformation);
    let mut claims = definitions();
    claims.push(declared.clone());
    let observation = Spec::new(
        0x1000,
        FactValue::DataType {
            assertion: DataTypeAssertion::Type {
                type_id: identity(2),
            },
        },
        SourceClass::DynamicObservation,
    )
    .anchor(
        ImageAnchor::builder()
            .input(other_input())
            .stage(ImageStage::RuntimeImage)
            .build(),
    )
    .build();
    claims.push(observation);
    assert_eq!(selected(&run(&claims), &declared), Some(identity(1)));
    let value = |type_id| FactValue::Prototype {
        assertion: PrototypeAssertion::Type { type_id },
    };
    let prototype = Spec::new(1, value(identity(1)), SourceClass::DebugInformation).build();
    claims.extend([
        prototype.clone(),
        Spec::new(1, value(identity(2)), SourceClass::DynamicObservation).build(),
    ]);
    assert_eq!(selected(&run(&claims), &prototype), Some(identity(1)));
}
#[test]
fn transparent_alias_proofs_retain_each_consulted_definition() {
    let alias = identity(3);
    let mut claims = definitions();
    claims.push(definition(
        alias,
        DataTypeAssertion::Shape {
            shape: TypeShape::Alias {
                target: identity(1),
            },
        },
    ));
    let declared = assigned(alias, SourceClass::DebugInformation);
    claims.extend([
        declared.clone(),
        assigned(identity(2), SourceClass::DynamicObservation),
    ]);
    let result = run(&claims);
    assert_eq!(selected(&result, &declared), None);
    let constraint = result
        .conflicts()
        .iter()
        .find_map(Conflict::constraint)
        .unwrap();
    let ConstraintViolation::DataTypeEvidence {
        definitions,
        comparisons,
        ..
    } = constraint
    else {
        panic!("data comparison")
    };
    assert_eq!(definitions.len(), 5);
    assert_eq!(comparisons[0].definitions().len(), 3);
}
