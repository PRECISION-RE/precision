//! Conflict evidence survives projection when observations refute every automatic declaration.
use crate::support::{mapping_claim, survives};
use precision_api::AnnotationMapping;
use precision_binary_model::{BitCount, ElementCount, FileOffset, InputIdentity, StageAddress};
use precision_claims::*;
use precision_contract::precision::{annotation::v1 as wire, types::v1 as types};
use precision_types::TypeId;

fn fixed_prototype_claims(subject: Element, type_id: TypeId, count: u64) -> Vec<Claim> {
    [
        PrototypeAssertion::ParameterCount {
            count: ElementCount::new(count),
        },
        PrototypeAssertion::ParameterList {
            kind: precision_types::ParameterListKind::Fixed,
        },
        PrototypeAssertion::ParameterType {
            index: precision_abi::ParameterIndex::new(u32::MAX),
            type_id,
        },
    ]
    .into_iter()
    .map(|assertion| {
        mapping_claim(
            subject,
            if subject.type_id().is_some() {
                FactValue::DataType {
                    assertion: DataTypeAssertion::Prototype { assertion },
                }
            } else {
                FactValue::Prototype { assertion }
            },
            SourceClass::HumanDecision,
        )
    })
    .collect()
}

#[test]
fn fixed_prototype_constraints_preserve_typed_issues_and_all_component_claims() {
    let input = InputIdentity::of_content(b"prototype-layout");
    let type_id = TypeId::from_digest([1; 32]);
    for subject in [
        Element::Type { type_id },
        Element::new(input, StageAddress::FileImage(FileOffset::new(7))),
        Element::new(
            input,
            StageAddress::RuntimeImage(precision_binary_model::VirtualAddress::new(7)),
        ),
    ] {
        for count in [0, u64::from(u32::MAX)] {
            let claims = fixed_prototype_claims(subject, type_id, count);
            let result = resolve(&claims, &Policy::default(), &[input]);
            let conflict = result
                .conflicts()
                .iter()
                .find(|conflict| {
                    matches!(
                        conflict.constraint(),
                        Some(ConstraintViolation::PrototypeLayout { .. })
                    )
                })
                .unwrap();
            let response = AnnotationMapping::conflicts(&[ConflictRecord::open(conflict.clone())]);
            survives(&response);
            let message = &response.conflicts[0];
            assert_eq!(message.claims.len(), 3);
            assert_eq!(
                message.kind.as_known(),
                Some(if subject.type_id().is_some() {
                    wire::FactKind::FACT_KIND_DATA_TYPE
                } else {
                    wire::FactKind::FACT_KIND_PROTOTYPE
                })
            );
            for claim in &claims {
                assert!(message.claims.contains(&claim.id().to_string()));
            }
            let Some(wire::constraint_violation::Evidence::PrototypeLayout(layout)) =
                message.constraint.as_option().unwrap().evidence.as_ref()
            else {
                panic!("prototype layout");
            };
            assert_eq!(layout.issues.len(), 1);
            assert_eq!(layout.properties.len(), 3);
            let Some(wire::prototype_layout_issue::Issue::ParameterOutsideCount(issue)) =
                layout.issues[0].issue.as_ref()
            else {
                panic!("parameter count");
            };
            assert_eq!((issue.index, issue.count), (u32::MAX, count));
            let mut components = layout
                .properties
                .iter()
                .map(|property| {
                    property
                        .component
                        .as_option()
                        .unwrap()
                        .component
                        .clone()
                        .unwrap()
                })
                .collect::<Vec<_>>();
            assert!(components.contains(&wire::fact_component::Component::Parameter(u32::MAX)));
            components.retain(|component| {
                !matches!(component, wire::fact_component::Component::Parameter(_))
            });
            assert_eq!(components.len(), 2);
            for property in &layout.properties {
                let support = property.support.as_option().unwrap();
                assert_eq!(support.claims.len(), 1);
                assert!(message.claims.contains(&support.claims[0]));
            }
            let json = serde_json::to_value(&response).unwrap();
            if count != 0 {
                assert_eq!(
                    json["conflicts"][0]["constraint"]["prototypeLayout"]["issues"][0]["parameterOutsideCount"]
                        ["count"],
                    count.to_string()
                );
            } else {
                assert!(json["conflicts"][0]["constraint"]["prototypeLayout"]["issues"][0]["parameterOutsideCount"].get("count").is_none());
            }
        }
    }
}

fn integer_proof_claims(
    subject: Element,
    declared_type: TypeId,
    primitive_type: TypeId,
    field: Option<precision_types::FieldIndex>,
    bytes: &[u8],
) -> Vec<Claim> {
    use precision_types::{IntegerValue, PrimitiveEncoding, TypeShape};
    let mut claims = vec![
        mapping_claim(
            Element::Type {
                type_id: declared_type,
            },
            FactValue::DataType {
                assertion: DataTypeAssertion::Shape {
                    shape: TypeShape::Alias {
                        target: primitive_type,
                    },
                },
            },
            SourceClass::HumanDecision,
        ),
        mapping_claim(
            Element::Type {
                type_id: primitive_type,
            },
            FactValue::DataType {
                assertion: DataTypeAssertion::Shape {
                    shape: TypeShape::Primitive {
                        encoding: PrimitiveEncoding::UnsignedInteger,
                    },
                },
            },
            SourceClass::HumanDecision,
        ),
        mapping_claim(
            Element::Type {
                type_id: primitive_type,
            },
            FactValue::DataType {
                assertion: DataTypeAssertion::Size {
                    bits: BitCount::new(32),
                },
            },
            SourceClass::HumanDecision,
        ),
    ];
    let declaration = match field {
        Some(index) => DataTypeAssertion::FieldType {
            index,
            type_id: declared_type,
        },
        None => DataTypeAssertion::Type {
            type_id: declared_type,
        },
    };
    let value = IntegerValue::from_signed_bytes_be(bytes);
    let observation = match field {
        Some(index) => DataTypeAssertion::FieldObservedInteger { index, value },
        None => DataTypeAssertion::ObservedInteger { value },
    };
    claims.push(mapping_claim(
        subject,
        FactValue::DataType {
            assertion: declaration,
        },
        SourceClass::HumanDecision,
    ));
    claims.push(mapping_claim(
        subject,
        FactValue::DataType {
            assertion: observation,
        },
        SourceClass::DynamicObservation,
    ));
    claims
}

#[test]
fn integer_range_constraints_keep_large_values_fields_and_definition_support() {
    use precision_types::FieldIndex;
    let input = InputIdentity::of_content(b"integer-proof");
    let declared_type = TypeId::from_digest([1; 32]);
    let primitive_type = TypeId::from_digest([2; 32]);
    let mut bytes = vec![1];
    bytes.extend([0; 512]);
    for address in [
        StageAddress::FileImage(FileOffset::new(7)),
        StageAddress::RuntimeImage(precision_binary_model::VirtualAddress::new(7)),
    ] {
        for field in [None, Some(FieldIndex::new(u32::MAX))] {
            let subject = Element::new(input, address);
            let claims =
                integer_proof_claims(subject, declared_type, primitive_type, field, &bytes);
            let result = resolve(&claims, &Policy::default(), &[input]);
            let conflict = result
                .conflicts()
                .iter()
                .find(|conflict| conflict.constraint().is_some())
                .unwrap();
            let response = AnnotationMapping::conflicts(&[ConflictRecord::open(conflict.clone())]);
            survives(&response);
            let message = &response.conflicts[0];
            assert_eq!(message.claims.len(), 5);
            for claim in &claims {
                assert!(message.claims.contains(&claim.id().to_string()));
            }
            assert_eq!(message.element.as_option().unwrap().address, address.get());
            let Some(wire::constraint_violation::Evidence::DataTypeEvidence(evidence)) =
                message.constraint.as_option().unwrap().evidence.as_ref()
            else {
                panic!("integer proof");
            };
            assert_eq!(evidence.definitions.len(), 3);
            assert_eq!(evidence.integers.len(), 1);
            let checked = &evidence.integers[0];
            assert_eq!(
                checked
                    .value
                    .as_option()
                    .unwrap()
                    .signed_bytes_be
                    .as_slice(),
                bytes
            );
            assert_eq!(
                checked.declared_type.as_option().unwrap().type_id,
                declared_type.to_string()
            );
            assert_eq!(checked.definitions.len(), 2);
            let Some(types::integer_range_violation::Range::Unsigned(range)) =
                checked.violation.as_option().unwrap().range.as_ref()
            else {
                panic!("unsigned range");
            };
            assert_eq!(range.bits, 32);
            assert_eq!(
                range.r#type.as_option().unwrap().type_id,
                primitive_type.to_string()
            );
            let observed = evidence.evidence[0]
                .assertion
                .as_option()
                .unwrap()
                .assertion
                .as_ref()
                .unwrap();
            match (field, observed) {
                (None, types::data_type_assertion::Assertion::ObservedInteger(value)) => {
                    assert_eq!(value.signed_bytes_be.as_slice(), bytes);
                }
                (
                    Some(index),
                    types::data_type_assertion::Assertion::FieldObservedInteger(value),
                ) => {
                    assert_eq!(value.index, index.get());
                    assert_eq!(
                        value.value.as_option().unwrap().signed_bytes_be.as_slice(),
                        bytes
                    );
                }
                _ => panic!("observation scope"),
            }
        }
    }
}

#[test]
fn refuted_type_declarations_retain_subject_and_typed_claim_support_through_both_codecs() {
    let type_id = TypeId::from_digest([1; 32]);
    let subject = Element::Type { type_id };
    let declaration = mapping_claim(
        subject,
        FactValue::DataType {
            assertion: DataTypeAssertion::Size {
                bits: BitCount::new(8),
            },
        },
        SourceClass::DebugInformation,
    );
    let observed = mapping_claim(
        subject,
        FactValue::DataType {
            assertion: DataTypeAssertion::MinimumSize {
                bits: BitCount::new(u64::MAX),
            },
        },
        SourceClass::DynamicObservation,
    );
    let result = resolve(
        &[declaration.clone(), observed.clone()],
        &Policy::default(),
        &[],
    );
    let constraint = result
        .conflicts()
        .iter()
        .find(|c| c.constraint().is_some())
        .unwrap();
    let response = AnnotationMapping::conflicts(&[ConflictRecord::open(constraint.clone())]);
    let message = &response.conflicts[0];
    survives(message);
    assert_eq!(
        message.kind.as_known(),
        Some(wire::FactKind::FACT_KIND_DATA_TYPE)
    );
    assert_eq!(
        message.type_subject.as_option().unwrap().type_id,
        type_id.to_string()
    );
    assert!(message.element.as_option().is_none());
    let Some(wire::constraint_violation::Evidence::DataTypeEvidence(evidence)) =
        message.constraint.as_option().unwrap().evidence.as_ref()
    else {
        panic!("data evidence")
    };
    assert_eq!(
        evidence.declarations[0].claims,
        [declaration.id().to_string()]
    );
    assert_eq!(evidence.evidence[0].claims, [observed.id().to_string()]);
    assert_eq!(
        evidence.declarations[0]
            .assertion
            .as_option()
            .unwrap()
            .assertion,
        Some(types::data_type_assertion::Assertion::Size(8))
    );
    assert_eq!(
        evidence.evidence[0]
            .assertion
            .as_option()
            .unwrap()
            .assertion,
        Some(types::data_type_assertion::Assertion::MinimumSize(u64::MAX))
    );
}

#[test]
fn prototype_constraints_keep_address_stage_counts_and_human_support() {
    let input = InputIdentity::of_content(b"image");
    let subject = Element::new(input, StageAddress::FileImage(FileOffset::new(7)));
    let assertion = |count| FactValue::Prototype {
        assertion: PrototypeAssertion::ParameterCount {
            count: ElementCount::new(count),
        },
    };
    let human = mapping_claim(subject, assertion(0), SourceClass::HumanDecision);
    let proof = mapping_claim(
        subject,
        assertion(u64::MAX),
        SourceClass::BinaryDerivedProof,
    );
    let result = resolve(
        &[human.clone(), proof.clone()],
        &Policy::default(),
        &[input],
    );
    let constraint = result
        .conflicts()
        .iter()
        .find(|c| c.constraint().is_some())
        .unwrap();
    let response = AnnotationMapping::conflicts(&[ConflictRecord::open(constraint.clone())]);
    let message = &response.conflicts[0];
    survives(message);
    assert_eq!(
        message.kind.as_known(),
        Some(wire::FactKind::FACT_KIND_PROTOTYPE)
    );
    assert_eq!(message.element.as_option().unwrap().address, 7);
    assert!(message.type_subject.as_option().is_none());
    let Some(wire::constraint_violation::Evidence::PrototypeEvidence(evidence)) =
        message.constraint.as_option().unwrap().evidence.as_ref()
    else {
        panic!("prototype evidence")
    };
    assert_eq!(evidence.declarations[0].claims, [human.id().to_string()]);
    assert_eq!(evidence.evidence[0].claims, [proof.id().to_string()]);
    assert_eq!(
        evidence.declarations[0]
            .assertion
            .as_option()
            .unwrap()
            .assertion,
        Some(types::prototype_assertion::Assertion::ParameterCount(0))
    );
    assert_eq!(
        evidence.evidence[0]
            .assertion
            .as_option()
            .unwrap()
            .assertion,
        Some(types::prototype_assertion::Assertion::ParameterCount(
            u64::MAX
        ))
    );
}

#[test]
fn layout_constraints_preserve_typed_failures_components_and_all_claims_in_both_codecs() {
    use precision_binary_model::VirtualAddress;
    use precision_types::{FieldIndex, RecordKind, TypeShape};
    let input = InputIdentity::of_content(b"layout-image");
    let subjects = [
        Element::Type {
            type_id: TypeId::from_digest([7; 32]),
        },
        Element::new(input, StageAddress::FileImage(FileOffset::new(7))),
        Element::new(input, StageAddress::RuntimeImage(VirtualAddress::new(7))),
    ];
    for subject in subjects {
        let mut assertions = vec![
            DataTypeAssertion::Shape {
                shape: TypeShape::Record {
                    category: RecordKind::Class,
                },
            },
            DataTypeAssertion::Size {
                bits: BitCount::new(8),
            },
        ];
        for (index, offset, size) in [(0, 0, 16), (1, 8, 8), (u32::MAX, u64::MAX, 1)] {
            let index = FieldIndex::new(index);
            assertions.push(DataTypeAssertion::FieldOffset {
                index,
                bits: BitCount::new(offset),
            });
            assertions.push(DataTypeAssertion::FieldSize {
                index,
                bits: BitCount::new(size),
            });
        }
        let claims: Vec<_> = assertions
            .into_iter()
            .map(|assertion| {
                mapping_claim(
                    subject,
                    FactValue::DataType { assertion },
                    SourceClass::HumanDecision,
                )
            })
            .collect();
        let result = resolve(&claims, &Policy::default(), &[input]);
        assert_eq!(result.conflicts().len(), 1);
        let response =
            AnnotationMapping::conflicts(&[ConflictRecord::open(result.conflicts()[0].clone())]);
        survives(&response);
        let message = &response.conflicts[0];
        let Some(wire::constraint_violation::Evidence::DataLayout(layout)) =
            message.constraint.as_option().unwrap().evidence.as_ref()
        else {
            panic!("typed layout constraint")
        };
        assert_eq!(layout.issues.len(), 4);
        assert_eq!(layout.properties.len(), 8);
        let property_claims: std::collections::BTreeSet<_> = layout
            .properties
            .iter()
            .flat_map(|property| &property.support.as_option().unwrap().claims)
            .cloned()
            .collect();
        assert_eq!(
            property_claims,
            claims.iter().map(|claim| claim.id().to_string()).collect()
        );
        assert!(
            layout
                .properties
                .iter()
                .all(|property| property.component.as_option().is_some())
        );
        assert!(layout.properties.iter().all(|property| {
            property
                .support
                .as_option()
                .unwrap()
                .assertion
                .as_option()
                .is_some()
        }));
        assert_layout_issues(&layout.issues);
        assert!(message.interrupts);
    }
}

fn assert_layout_issues(issues: &[wire::DataLayoutIssue]) {
    let Some(wire::data_layout_issue::Issue::FieldExtentOverflow(overflow)) =
        issues[0].issue.as_ref()
    else {
        panic!("overflow cause")
    };
    assert_eq!(
        (overflow.field, overflow.offset, overflow.size),
        (u32::MAX, u64::MAX, 1)
    );
    for (index, issue) in issues[1..3].iter().enumerate() {
        let Some(wire::data_layout_issue::Issue::FieldOutsideType(outside)) = issue.issue.as_ref()
        else {
            panic!("outside cause")
        };
        assert_eq!(u64::from(outside.field), index as u64);
        assert_eq!((outside.end, outside.size), (16, 8));
    }
    let Some(wire::data_layout_issue::Issue::OverlappingFields(overlap)) = issues[3].issue.as_ref()
    else {
        panic!("overlap cause")
    };
    assert_eq!(overlap.fields, [0, 1]);
}

#[test]
fn referenced_type_constraints_keep_comparisons_and_independent_definition_support() {
    use precision_types::{PrimitiveEncoding, TypeShape};
    let input = InputIdentity::of_content(b"semantic-type-proof");
    let subject = Element::new(input, StageAddress::FileImage(FileOffset::new(7)));
    let declared_id = TypeId::from_digest([1; 32]);
    let proven_id = TypeId::from_digest([2; 32]);
    for prototype in [false, true] {
        for (bits, encoding) in [
            (u64::MAX, PrimitiveEncoding::SignedInteger),
            (1, PrimitiveEncoding::Float),
        ] {
            let mut claims = Vec::new();
            for (type_id, width, encoding) in [
                (declared_id, 1, PrimitiveEncoding::SignedInteger),
                (proven_id, bits, encoding),
            ] {
                for assertion in [
                    DataTypeAssertion::Shape {
                        shape: TypeShape::Primitive { encoding },
                    },
                    DataTypeAssertion::Size {
                        bits: BitCount::new(width),
                    },
                ] {
                    claims.push(mapping_claim(
                        Element::Type { type_id },
                        FactValue::DataType { assertion },
                        SourceClass::HumanDecision,
                    ));
                }
            }
            let value = |type_id| {
                if prototype {
                    FactValue::Prototype {
                        assertion: PrototypeAssertion::Type { type_id },
                    }
                } else {
                    FactValue::DataType {
                        assertion: DataTypeAssertion::Type { type_id },
                    }
                }
            };
            claims.push(mapping_claim(
                subject,
                value(declared_id),
                SourceClass::HumanDecision,
            ));
            claims.push(mapping_claim(
                subject,
                value(proven_id),
                SourceClass::BinaryDerivedProof,
            ));
            let result = resolve(&claims, &Policy::default(), &[input]);
            let conflict = result
                .conflicts()
                .iter()
                .find(|conflict| conflict.constraint().is_some())
                .unwrap();
            let response = AnnotationMapping::conflicts(&[ConflictRecord::open(conflict.clone())]);
            survives(&response);
            let message = &response.conflicts[0];
            assert_eq!(message.claims.len(), 6);
            for claim in &claims {
                assert!(message.claims.contains(&claim.id().to_string()));
            }
            let (comparisons, definitions) = match message
                .constraint
                .as_option()
                .unwrap()
                .evidence
                .as_ref()
                .unwrap()
            {
                wire::constraint_violation::Evidence::DataTypeEvidence(evidence) => {
                    (&evidence.comparisons, &evidence.definitions)
                }
                wire::constraint_violation::Evidence::PrototypeEvidence(evidence) => {
                    (&evidence.comparisons, &evidence.definitions)
                }
                _ => panic!("typed referenced evidence"),
            };
            assert_eq!(comparisons.len(), 1);
            assert_eq!(comparisons[0].definitions.len(), 2);
            assert_definition_support(definitions, &claims[..4]);
            let Some(types::type_comparison::Relation::Incompatible(mismatch)) =
                &comparisons[0].relation
            else {
                panic!("incompatible relation")
            };
            match mismatch.mismatch.as_ref().unwrap() {
                types::type_mismatch::Mismatch::Width(width) => {
                    assert_eq!((width.left_bits, width.right_bits), (u64::MAX, 1));
                }
                types::type_mismatch::Mismatch::Shape(shape) => {
                    assert!(shape.left_shape.as_option().is_some());
                    assert!(shape.right_shape.as_option().is_some());
                }
            }
            assert!(message.interrupts);
        }
    }
}
fn assert_definition_support(definitions: &[wire::TypeDefinitionProperty], claims: &[Claim]) {
    assert_eq!(definitions.len(), 4);
    let mut observed = std::collections::BTreeSet::new();
    for definition in definitions {
        let property = definition.property.as_option().unwrap();
        let support = property.support.as_option().unwrap();
        assert!(property.component.as_option().is_some());
        assert!(support.assertion.as_option().is_some());
        for claim in &support.claims {
            let original = claims
                .iter()
                .find(|original| original.id().to_string() == *claim)
                .unwrap();
            assert_eq!(
                definition.subject.as_option().unwrap().type_id,
                original.content().element().type_id().unwrap().to_string()
            );
            observed.insert(claim.clone());
        }
    }
    assert_eq!(
        observed,
        claims.iter().map(|claim| claim.id().to_string()).collect()
    );
}
