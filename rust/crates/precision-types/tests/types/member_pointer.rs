use precision_binary_model::BitCount;
use precision_types::{
    PrimitiveEncoding, TypeComparison, TypeDefinition, TypeMismatch, TypeRelation,
};
use precision_types::{TypeId, TypeShape};
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn member_pointers_retain_the_containing_type_and_data_or_function_target() {
    let containing_type = TypeId::from_digest([1; 32]);
    let other_containing_type = TypeId::from_digest([2; 32]);
    let data_type = TypeId::from_digest([3; 32]);
    let function_type = TypeId::from_digest([4; 32]);
    for target in [data_type, function_type] {
        let expected = json!({
            "kind": "member_pointer",
            "containing_type": containing_type,
            "target": target,
        });
        let shape: TypeShape = serde_json::from_value(expected.clone())
            .expect("a member pointer retains both independent type identities");
        assert_eq!(serde_json::to_value(shape).unwrap(), expected);
        assert_eq!(shape.referenced_type(), Some(target));
        assert_ne!(shape, TypeShape::Pointer { target });
        let other: TypeShape = serde_json::from_value(json!({
            "kind": "member_pointer",
            "containing_type": other_containing_type,
            "target": target,
        }))
        .unwrap();
        assert_ne!(shape, other);
    }
}

#[test]
fn member_pointer_shapes_refuse_missing_malformed_or_unknown_fields() {
    let containing_type = TypeId::from_digest([1; 32]);
    let target = TypeId::from_digest([2; 32]);
    for invalid in [
        json!({"kind": "member_pointer", "target": target}),
        json!({"kind": "member_pointer", "containing_type": containing_type}),
        json!({"kind": "member_pointer", "containing_type": "bad", "target": target}),
        json!({"kind": "member_pointer", "containing_type": containing_type, "target": "bad"}),
        json!({"kind": "member_pointer", "containing_type": containing_type, "target": target, "extra": true}),
    ] {
        assert!(serde_json::from_value::<TypeShape>(invalid).is_err());
    }
}

#[test]
fn member_pointer_comparison_preserves_nominal_and_storage_uncertainty() {
    let containing_type = TypeId::from_digest([1; 32]);
    let other_containing_type = TypeId::from_digest([2; 32]);
    let target = TypeId::from_digest([3; 32]);
    let left = TypeId::from_digest([4; 32]);
    let right = TypeId::from_digest([5; 32]);
    for (right_class, right_size, expected) in [
        (
            containing_type,
            Some(BitCount::new(64)),
            TypeRelation::Compatible,
        ),
        (
            other_containing_type,
            Some(BitCount::new(64)),
            TypeRelation::Unknown,
        ),
        (containing_type, None, TypeRelation::Unknown),
    ] {
        let graph = BTreeMap::from([
            (
                left,
                TypeDefinition::builder()
                    .shape(TypeShape::MemberPointer {
                        containing_type,
                        target,
                    })
                    .size(BitCount::new(64))
                    .build(),
            ),
            (
                right,
                TypeDefinition::builder()
                    .shape(TypeShape::MemberPointer {
                        containing_type: right_class,
                        target,
                    })
                    .maybe_size(right_size)
                    .build(),
            ),
        ]);
        for (first, second) in [(left, right), (right, left)] {
            assert_eq!(
                TypeComparison::compare(first, second, &graph).relation(),
                &expected
            );
        }
    }
}

#[test]
fn member_pointer_target_contradictions_keep_the_consulted_definition_trace() {
    let containing_type = TypeId::from_digest([1; 32]);
    let first_target = TypeId::from_digest([2; 32]);
    let second_target = TypeId::from_digest([3; 32]);
    let left = TypeId::from_digest([4; 32]);
    let right = TypeId::from_digest([5; 32]);
    let graph = BTreeMap::from([
        (
            left,
            TypeDefinition::builder()
                .shape(TypeShape::MemberPointer {
                    containing_type,
                    target: first_target,
                })
                .size(BitCount::new(64))
                .build(),
        ),
        (
            right,
            TypeDefinition::builder()
                .shape(TypeShape::MemberPointer {
                    containing_type,
                    target: second_target,
                })
                .size(BitCount::new(64))
                .build(),
        ),
        (
            first_target,
            TypeDefinition::builder()
                .shape(TypeShape::Primitive {
                    encoding: PrimitiveEncoding::SignedInteger,
                })
                .size(BitCount::new(32))
                .build(),
        ),
        (
            second_target,
            TypeDefinition::builder()
                .shape(TypeShape::Primitive {
                    encoding: PrimitiveEncoding::UnsignedInteger,
                })
                .size(BitCount::new(32))
                .build(),
        ),
    ]);
    let comparison = TypeComparison::compare(left, right, &graph);
    assert!(
        matches!(comparison.relation(), TypeRelation::Incompatible { mismatch }
        if matches!(mismatch, TypeMismatch::Shape { left, right, .. }
            if *left == first_target && *right == second_target))
    );
    assert_eq!(
        comparison.definitions(),
        [first_target, second_target, left, right]
    );
}
