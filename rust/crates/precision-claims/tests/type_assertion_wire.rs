//! Actual semantic type and prototype assertion traversal.

use precision_abi::{ParameterIndex, ReturnIndex};
use precision_binary_model::{BitCount, ElementCount, StageAddress};
use precision_claims::{BoundarySupport, ClaimId, DataTypeAssertion, PrototypeAssertion};
use precision_types::{
    ArrayExtent, FieldIndex, FieldName, FieldPresence, IntegerValue, ParameterListKind,
    PrimitiveEncoding, Qualifier, RecordKind, ReferenceKind, TypeId, TypeShape,
};

mod wire_support;
use wire_support::assert_root;

/// A signed definition of 8 bits and an unsigned one of 16, the pair every witness compares.
fn definitions() -> [(TypeId, precision_types::TypeDefinition); 2] {
    use precision_types::TypeDefinition;

    let first_shape = TypeShape::Primitive {
        encoding: PrimitiveEncoding::SignedInteger,
    };
    let second_shape = TypeShape::Primitive {
        encoding: PrimitiveEncoding::UnsignedInteger,
    };
    [
        (
            TypeId::from_digest([1; 32]),
            TypeDefinition::builder()
                .shape(first_shape)
                .size(BitCount::new(8))
                .build(),
        ),
        (
            TypeId::from_digest([2; 32]),
            TypeDefinition::builder()
                .shape(second_shape)
                .size(BitCount::new(16))
                .build(),
        ),
    ]
}

#[test]
fn type_comparisons_preserve_wire_fields() {
    use precision_types::{TypeComparison, TypeMismatch, TypeRelation};
    use std::collections::BTreeMap;

    let first = TypeId::from_digest([1; 32]);
    let second = TypeId::from_digest([2; 32]);
    let first_shape = TypeShape::Primitive {
        encoding: PrimitiveEncoding::SignedInteger,
    };
    let second_shape = TypeShape::Primitive {
        encoding: PrimitiveEncoding::UnsignedInteger,
    };
    let mismatches = [
        TypeMismatch::Width {
            left: first,
            right: second,
            left_bits: BitCount::new(8),
            right_bits: BitCount::new(16),
        },
        TypeMismatch::Shape {
            left: first,
            right: second,
            left_shape: first_shape,
            right_shape: second_shape,
        },
    ];
    for mismatch in mismatches {
        assert_root(
            &mismatch.wire_view(),
            &serde_json::to_value(&mismatch).unwrap(),
        );
        let relation = TypeRelation::Incompatible { mismatch };
        assert_root(
            &relation.wire_view(),
            &serde_json::to_value(&relation).unwrap(),
        );
    }
    for relation in [TypeRelation::Compatible, TypeRelation::Unknown] {
        assert_root(
            &relation.wire_view(),
            &serde_json::to_value(&relation).unwrap(),
        );
    }
    let definitions = definitions();
    let graph = BTreeMap::from(definitions);
    let comparison = TypeComparison::compare(first, second, &graph);
    let scoped_comparison = TypeComparison::compare_scoped(
        first,
        second,
        &definitions,
        &mut |_, _| Ok::<_, std::convert::Infallible>(()),
        &mut |count| Ok(count + 1),
        &mut || Ok(()),
    )
    .unwrap();
    assert_root(
        &comparison.wire_view(),
        &serde_json::to_value(&comparison).unwrap(),
    );
    assert_root(
        &scoped_comparison.wire_view(),
        &serde_json::to_value(&comparison).unwrap(),
    );
}

#[test]
fn integer_witnesses_preserve_wire_fields() {
    use precision_types::{IntegerRangeViolation, IntegerTypeCheck};
    use std::collections::BTreeMap;

    let first = TypeId::from_digest([1; 32]);
    for violation in [
        IntegerRangeViolation::Signed {
            type_id: first,
            bits: BitCount::new(8),
        },
        IntegerRangeViolation::Unsigned {
            type_id: first,
            bits: BitCount::new(8),
        },
        IntegerRangeViolation::Boolean { type_id: first },
    ] {
        assert_root(
            &violation.wire_view(),
            &serde_json::to_value(&violation).unwrap(),
        );
    }
    let definitions = definitions();
    let graph = BTreeMap::from(definitions);
    for value in [
        IntegerValue::from_signed_bytes_be(&[0]),
        IntegerValue::from_signed_bytes_be(&[1, 0]),
    ] {
        let check = IntegerTypeCheck::check(&value, first, &graph);
        let scoped = IntegerTypeCheck::check_scoped(
            &value,
            first,
            &definitions,
            &mut |_, _| Ok::<_, std::convert::Infallible>(()),
            &mut |count| Ok(count + 1),
            &mut || Ok(()),
        )
        .unwrap();
        assert_root(&check.wire_view(), &serde_json::to_value(&check).unwrap());
        assert_root(&scoped.wire_view(), &serde_json::to_value(&check).unwrap());
    }
    let first_bytes = [1; 32];
    let mut second_bytes = first_bytes;
    *second_bytes.last_mut().unwrap() = 2;
    let first_value = IntegerValue::from_signed_bytes_be(&first_bytes);
    let second_value = IntegerValue::from_signed_bytes_be(&second_bytes);
    let first_check = IntegerTypeCheck::check(&first_value, first, &graph);
    let second_check = IntegerTypeCheck::check(&second_value, first, &graph);
    let first_scoped = IntegerTypeCheck::check_scoped(
        &first_value,
        first,
        &definitions,
        &mut |_, _| Ok::<_, std::convert::Infallible>(()),
        &mut |count| Ok(count + 1),
        &mut || Ok(()),
    )
    .unwrap();
    let second_scoped = IntegerTypeCheck::check_scoped(
        &second_value,
        first,
        &definitions,
        &mut |_, _| Ok::<_, std::convert::Infallible>(()),
        &mut |count| Ok(count + 1),
        &mut || Ok(()),
    )
    .unwrap();
    let mut checks = 0;
    assert_eq!(
        first_scoped
            .compare_checked(&second_scoped, &mut || {
                checks += 1;
                Ok::<_, usize>(())
            })
            .unwrap(),
        first_check.cmp(&second_check)
    );
    for stop_at in 1..=checks {
        let mut reached = 0;
        let stopped = first_scoped.compare_checked(&second_scoped, &mut || {
            reached += 1;
            if reached == stop_at {
                Err(stop_at)
            } else {
                Ok(())
            }
        });
        assert_eq!(stopped, Err(stop_at));
    }
}

/// The comparison of an 8-bit and a 16-bit definition, and a value that only the first one has to hold.
fn width_witnesses(
    first: TypeId,
    second: TypeId,
) -> (
    precision_types::TypeComparison,
    precision_types::IntegerTypeCheck,
) {
    use precision_types::{IntegerTypeCheck, TypeComparison, TypeDefinition};
    use std::collections::BTreeMap;

    let graph = BTreeMap::from([
        (
            first,
            TypeDefinition::builder()
                .shape(TypeShape::Primitive {
                    encoding: PrimitiveEncoding::SignedInteger,
                })
                .size(BitCount::new(8))
                .build(),
        ),
        (
            second,
            TypeDefinition::builder()
                .shape(TypeShape::Primitive {
                    encoding: PrimitiveEncoding::SignedInteger,
                })
                .size(BitCount::new(16))
                .build(),
        ),
    ]);
    let comparison = TypeComparison::compare(first, second, &graph);
    let integer =
        IntegerTypeCheck::check(&IntegerValue::from_signed_bytes_be(&[1, 0]), first, &graph);
    (comparison, integer)
}

/// Evidence for the function that overlaps the address used by the prototype.
fn boundary_support(
    address: StageAddress,
    identity: ClaimId,
    body: precision_claims::FunctionBody,
) -> BoundarySupport {
    use precision_binary_model::InputIdentity;
    use precision_claims::{Element, FactKey, FactKind, ValueSupport};
    BoundarySupport::builder()
        .fact(
            FactKey::builder()
                .element(Element::new(InputIdentity::of_content(b"image"), address))
                .kind(FactKind::FunctionBoundaries)
                .build(),
        )
        .support(
            ValueSupport::builder()
                .value(body)
                .claims(vec![identity])
                .build(),
        )
        .build()
}

#[test]
fn constraint_evidence_wire_preserves_all_variants_and_optional_fields() {
    use precision_binary_model::{ByteCount, InputIdentity, StageRange, VirtualAddress};
    use precision_claims::{
        ConstraintViolation, ConventionAssertion, DataLayoutIssue, Element, FactComponent, FactKey,
        FactKind, PrototypeLayoutIssue, ResolvedProperty, ValueSupport,
    };
    let first = TypeId::from_digest([1; 32]);
    let second = TypeId::from_digest([2; 32]);
    let identity = ClaimId::from_digest([3; 32]);
    let data_support = ValueSupport::builder()
        .value(DataTypeAssertion::Size {
            bits: BitCount::new(8),
        })
        .claims(vec![identity])
        .build();
    let prototype_support = ValueSupport::builder()
        .value(PrototypeAssertion::ParameterCount {
            count: ElementCount::new(1),
        })
        .claims(vec![identity])
        .build();
    let convention_support = ValueSupport::builder()
        .value(ConventionAssertion::StackCleanup {
            bytes: ByteCount::new(4),
        })
        .claims(vec![identity])
        .build();
    let data_fact = FactKey::builder()
        .element(Element::Type { type_id: first })
        .kind(FactKind::DataType)
        .build()
        .with_component(FactComponent::TypeSize {});
    let address = StageAddress::RuntimeImage(VirtualAddress::new(8));
    let prototype_fact = FactKey::builder()
        .element(Element::new(InputIdentity::of_content(b"image"), address))
        .kind(FactKind::Prototype)
        .build();
    let data_property = ResolvedProperty::builder()
        .fact(data_fact)
        .support(data_support.clone())
        .build();
    let prototype_property = ResolvedProperty::builder()
        .fact(prototype_fact)
        .support(prototype_support.clone())
        .build();
    let range = StageRange::new(address, 4).unwrap();
    let body = precision_claims::FunctionBody::new(vec![range]).unwrap();
    let boundary = boundary_support(address, identity, body);
    let (comparison, integer) = width_witnesses(first, second);
    let violations = [
        ConstraintViolation::PrototypeLayout {
            issues: vec![PrototypeLayoutIssue::ParameterOutsideCount {
                index: ParameterIndex::new(2),
                count: ElementCount::new(1),
            }],
            properties: vec![prototype_property.clone()],
        },
        ConstraintViolation::DataLayout {
            issues: vec![DataLayoutIssue::OverlappingFields {
                fields: vec![FieldIndex::new(1), FieldIndex::new(2)],
            }],
            properties: vec![data_property.clone()],
        },
        ConstraintViolation::DataTypeEvidence {
            declarations: vec![data_support.clone()],
            evidence: vec![data_support],
            comparisons: vec![comparison.clone()],
            integers: vec![integer],
            definitions: vec![data_property.clone()],
        },
        ConstraintViolation::PrototypeEvidence {
            declarations: vec![prototype_support.clone()],
            evidence: vec![prototype_support],
            comparisons: vec![comparison],
            definitions: vec![data_property],
        },
        ConstraintViolation::CallingConventionProof {
            effective: vec![convention_support.clone()],
            proofs: vec![convention_support],
        },
        ConstraintViolation::FunctionOverlap {
            functions: vec![boundary],
        },
    ];
    for violation in violations {
        assert_root(
            &violation.wire_view(),
            &serde_json::to_value(&violation).unwrap(),
        );
    }
}

#[test]
fn empty_constraint_evidence_keeps_its_declared_wire_members() {
    use precision_claims::ConstraintViolation;

    for violation in [
        ConstraintViolation::DataTypeEvidence {
            declarations: vec![],
            evidence: vec![],
            comparisons: vec![],
            integers: vec![],
            definitions: vec![],
        },
        ConstraintViolation::PrototypeEvidence {
            declarations: vec![],
            evidence: vec![],
            comparisons: vec![],
            definitions: vec![],
        },
    ] {
        assert_root(
            &violation.wire_view(),
            &serde_json::to_value(&violation).unwrap(),
        );
    }
}

#[test]
fn every_actual_type_shape_and_category_keeps_its_declared_wire_members() {
    let identity = TypeId::from_digest([7; 32]);
    let mut shapes = vec![
        TypeShape::Primitive {
            encoding: PrimitiveEncoding::Void,
        },
        TypeShape::Pointer { target: identity },
        TypeShape::MemberPointer {
            containing_type: identity,
            target: identity,
        },
        TypeShape::Reference {
            target: identity,
            category: ReferenceKind::Lvalue,
        },
        TypeShape::Array {
            element: identity,
            extent: ArrayExtent::Unknown {},
        },
        TypeShape::Record {
            category: RecordKind::Structure,
        },
        TypeShape::Enumeration { underlying: None },
        TypeShape::Alias { target: identity },
        TypeShape::Qualified {
            target: identity,
            qualifier: Qualifier::Const,
        },
        TypeShape::Function {},
    ];
    for encoding in [
        PrimitiveEncoding::Boolean,
        PrimitiveEncoding::SignedInteger,
        PrimitiveEncoding::UnsignedInteger,
        PrimitiveEncoding::Float,
        PrimitiveEncoding::ComplexFloat,
        PrimitiveEncoding::Character,
        PrimitiveEncoding::SignedCharacter,
        PrimitiveEncoding::UnsignedCharacter,
    ] {
        shapes.push(TypeShape::Primitive { encoding });
    }
    for category in [RecordKind::Class, RecordKind::Union] {
        shapes.push(TypeShape::Record { category });
    }
    shapes.push(TypeShape::Reference {
        target: identity,
        category: ReferenceKind::Rvalue,
    });
    for qualifier in [Qualifier::Volatile, Qualifier::Restrict] {
        shapes.push(TypeShape::Qualified {
            target: identity,
            qualifier,
        });
    }
    for count in [0, 1, u64::MAX] {
        shapes.push(TypeShape::Array {
            element: identity,
            extent: ArrayExtent::Known {
                count: ElementCount::new(count),
            },
        });
    }
    shapes.push(TypeShape::Enumeration {
        underlying: Some(identity),
    });
    for shape in shapes {
        for _ in 0..2 {
            assert_root(&shape.wire_view(), &serde_json::to_value(shape).unwrap());
        }
        assert_eq!(
            serde_json::from_value::<TypeShape>(serde_json::to_value(shape).unwrap()).unwrap(),
            shape
        );
    }
}

#[test]
fn every_actual_prototype_assertion_keeps_complete_indices_and_list_kind() {
    let type_id = TypeId::from_digest([9; 32]);
    let mut assertions = vec![PrototypeAssertion::Type { type_id }];
    for index in [0, 1, u32::MAX] {
        assertions.extend([
            PrototypeAssertion::ParameterType {
                index: ParameterIndex::new(index),
                type_id,
            },
            PrototypeAssertion::ReturnType {
                index: ReturnIndex::new(index),
                type_id,
            },
        ]);
    }
    for count in [0, 1, u64::MAX] {
        assertions.push(PrototypeAssertion::ParameterCount {
            count: ElementCount::new(count),
        });
    }
    for kind in [ParameterListKind::Fixed, ParameterListKind::Variadic] {
        assertions.push(PrototypeAssertion::ParameterList { kind });
    }
    for assertion in assertions {
        for _ in 0..2 {
            assert_root(
                &assertion.wire_view(),
                &serde_json::to_value(assertion).unwrap(),
            );
        }
    }
}

#[test]
fn every_actual_data_type_assertion_keeps_semantic_fields_and_integer_sequences() {
    let type_id = TypeId::from_digest([1; 32]);
    let index = FieldIndex::new(u32::MAX);
    let mut assertions = vec![
        DataTypeAssertion::Type { type_id },
        DataTypeAssertion::ObservedInteger {
            value: IntegerValue::from_signed_bytes_be(&[0]),
        },
        DataTypeAssertion::FieldObservedInteger {
            index,
            value: IntegerValue::from_signed_bytes_be(&[255]),
        },
        DataTypeAssertion::Shape {
            shape: TypeShape::Function {},
        },
        DataTypeAssertion::Size {
            bits: BitCount::new(0),
        },
        DataTypeAssertion::MinimumSize {
            bits: BitCount::new(u64::MAX),
        },
        DataTypeAssertion::FieldPresence {
            index,
            presence: FieldPresence::Present,
        },
        DataTypeAssertion::FieldName {
            index,
            name: FieldName::new("champ-é-𐐀").unwrap(),
        },
        DataTypeAssertion::FieldType { index, type_id },
        DataTypeAssertion::FieldOffset {
            index,
            bits: BitCount::new(u64::MAX),
        },
        DataTypeAssertion::FieldSize {
            index,
            bits: BitCount::new(0),
        },
        DataTypeAssertion::FieldMinimumSize {
            index,
            bits: BitCount::new(u64::MAX),
        },
        DataTypeAssertion::Prototype {
            assertion: PrototypeAssertion::Type { type_id },
        },
    ];
    assertions.push(DataTypeAssertion::FieldPresence {
        index,
        presence: FieldPresence::Absent,
    });
    for bytes in [
        vec![0],
        vec![1],
        vec![127],
        vec![0, 128],
        vec![128],
        vec![255, 127],
        vec![1; 4096],
        vec![128; 4096],
        vec![255; 4096],
    ] {
        assertions.push(DataTypeAssertion::ObservedInteger {
            value: IntegerValue::from_signed_bytes_be(&bytes),
        });
    }
    for assertion in assertions {
        for _ in 0..2 {
            assert_root(
                &assertion.wire_view(),
                &serde_json::to_value(&assertion).unwrap(),
            );
        }
        assert_eq!(
            serde_json::from_value::<DataTypeAssertion>(serde_json::to_value(&assertion).unwrap())
                .unwrap(),
            assertion
        );
    }
}
