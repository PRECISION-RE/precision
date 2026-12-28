use super::ElementMapping;
use precision_claims::{DataTypeAssertion, PrototypeAssertion, ValueSupport};
use precision_contract::precision::types::v1 as wire;
use precision_types::{
    ArrayExtent, FieldPresence, ParameterListKind, PrimitiveEncoding, Qualifier, RecordKind,
    ReferenceKind, TypeShape,
};

/// Typed semantic declaration and evidence projection.
pub(super) struct TypeMapping;
impl TypeMapping {
    fn integer(value: &precision_types::IntegerValue) -> wire::IntegerValue {
        wire::IntegerValue {
            signed_bytes_be: value.signed_bytes_be(),
            ..wire::IntegerValue::default()
        }
    }
    pub(super) fn integer_check(
        checked: &precision_types::IntegerTypeCheck,
    ) -> wire::IntegerTypeCheck {
        wire::IntegerTypeCheck {
            value: Self::integer(checked.value()).into(),
            declared_type: ElementMapping::type_identity(checked.declared_type()).into(),
            violation: checked.violation().map(Self::integer_violation).into(),
            definitions: checked
                .definitions()
                .iter()
                .map(|identity| ElementMapping::type_identity(*identity))
                .collect(),
            ..wire::IntegerTypeCheck::default()
        }
    }
    fn integer_violation(
        violation: &precision_types::IntegerRangeViolation,
    ) -> wire::IntegerRangeViolation {
        use precision_types::IntegerRangeViolation;
        use wire::integer_range_violation::Range;
        let range = match violation {
            IntegerRangeViolation::Signed { type_id, bits } => Range::Signed(
                wire::IntegerWidthRange {
                    r#type: ElementMapping::type_identity(*type_id).into(),
                    bits: bits.get(),
                    ..wire::IntegerWidthRange::default()
                }
                .into(),
            ),
            IntegerRangeViolation::Unsigned { type_id, bits } => Range::Unsigned(
                wire::IntegerWidthRange {
                    r#type: ElementMapping::type_identity(*type_id).into(),
                    bits: bits.get(),
                    ..wire::IntegerWidthRange::default()
                }
                .into(),
            ),
            IntegerRangeViolation::Boolean { type_id } => Range::Boolean(
                wire::IntegerBooleanRange {
                    r#type: ElementMapping::type_identity(*type_id).into(),
                    ..wire::IntegerBooleanRange::default()
                }
                .into(),
            ),
        };
        wire::IntegerRangeViolation {
            range: Some(range),
            ..wire::IntegerRangeViolation::default()
        }
    }
    pub(super) fn data_support(support: &ValueSupport<DataTypeAssertion>) -> wire::DataTypeSupport {
        wire::DataTypeSupport {
            assertion: Self::data(support.value()).into(),
            claims: support.claims().iter().map(ToString::to_string).collect(),
            ..wire::DataTypeSupport::default()
        }
    }
    pub(super) fn prototype_support(
        support: &ValueSupport<PrototypeAssertion>,
    ) -> wire::PrototypeSupport {
        wire::PrototypeSupport {
            assertion: Self::prototype(support.value()).into(),
            claims: support.claims().iter().map(ToString::to_string).collect(),
            ..wire::PrototypeSupport::default()
        }
    }
    pub(super) fn comparison(comparison: &precision_types::TypeComparison) -> wire::TypeComparison {
        use precision_types::TypeRelation;
        use wire::type_comparison::Relation;
        let relation = match comparison.relation() {
            TypeRelation::Compatible => {
                Relation::Compatible(wire::CompatibleTypeComparison::default().into())
            }
            TypeRelation::Unknown => {
                Relation::Unknown(wire::UnknownTypeComparison::default().into())
            }
            TypeRelation::Incompatible { mismatch } => {
                Relation::Incompatible(Self::mismatch(mismatch).into())
            }
        };
        wire::TypeComparison {
            relation: Some(relation),
            definitions: comparison
                .definitions()
                .iter()
                .map(|identity| ElementMapping::type_identity(*identity))
                .collect(),
            ..wire::TypeComparison::default()
        }
    }
    fn mismatch(mismatch: &precision_types::TypeMismatch) -> wire::TypeMismatch {
        use precision_types::TypeMismatch;
        use wire::type_mismatch::Mismatch;
        let mismatch = match mismatch {
            TypeMismatch::Width {
                left,
                right,
                left_bits,
                right_bits,
            } => Mismatch::Width(
                wire::TypeWidthMismatch {
                    left: ElementMapping::type_identity(*left).into(),
                    right: ElementMapping::type_identity(*right).into(),
                    left_bits: left_bits.get(),
                    right_bits: right_bits.get(),
                    ..wire::TypeWidthMismatch::default()
                }
                .into(),
            ),
            TypeMismatch::Shape {
                left,
                right,
                left_shape,
                right_shape,
            } => Mismatch::Shape(
                wire::TypeShapeMismatch {
                    left: ElementMapping::type_identity(*left).into(),
                    right: ElementMapping::type_identity(*right).into(),
                    left_shape: Self::shape(*left_shape).into(),
                    right_shape: Self::shape(*right_shape).into(),
                    ..wire::TypeShapeMismatch::default()
                }
                .into(),
            ),
        };
        wire::TypeMismatch {
            mismatch: Some(mismatch),
            ..wire::TypeMismatch::default()
        }
    }
    pub(super) fn prototype(assertion: &PrototypeAssertion) -> wire::PrototypeAssertion {
        use wire::prototype_assertion::Assertion;
        let assertion = match assertion {
            PrototypeAssertion::Type { type_id } => {
                Assertion::Type(ElementMapping::type_identity(*type_id).into())
            }
            PrototypeAssertion::ParameterType { index, type_id } => Assertion::ParameterType(
                wire::IndexedType {
                    index: index.get(),
                    r#type: ElementMapping::type_identity(*type_id).into(),
                    ..wire::IndexedType::default()
                }
                .into(),
            ),
            PrototypeAssertion::ReturnType { index, type_id } => Assertion::ReturnType(
                wire::IndexedType {
                    index: index.get(),
                    r#type: ElementMapping::type_identity(*type_id).into(),
                    ..wire::IndexedType::default()
                }
                .into(),
            ),
            PrototypeAssertion::ParameterCount { count } => Assertion::ParameterCount(count.get()),
            PrototypeAssertion::ParameterList { kind } => Assertion::ParameterList(
                match kind {
                    ParameterListKind::Fixed => wire::ParameterListKind::PARAMETER_LIST_KIND_FIXED,
                    ParameterListKind::Variadic => {
                        wire::ParameterListKind::PARAMETER_LIST_KIND_VARIADIC
                    }
                }
                .into(),
            ),
        };
        wire::PrototypeAssertion {
            assertion: Some(assertion),
            ..wire::PrototypeAssertion::default()
        }
    }
    pub(super) fn data(assertion: &DataTypeAssertion) -> wire::DataTypeAssertion {
        use wire::data_type_assertion::Assertion;
        let assertion = match assertion {
            DataTypeAssertion::Type { type_id } => {
                Assertion::Type(ElementMapping::type_identity(*type_id).into())
            }
            DataTypeAssertion::Shape { shape } => Assertion::Shape(Self::shape(*shape).into()),
            DataTypeAssertion::Size { bits } => Assertion::Size(bits.get()),
            DataTypeAssertion::MinimumSize { bits } => Assertion::MinimumSize(bits.get()),
            DataTypeAssertion::FieldPresence { index, presence } => Assertion::FieldPresence(
                wire::FieldPresenceValue {
                    index: index.get(),
                    presence: match presence {
                        FieldPresence::Present => wire::FieldPresence::FIELD_PRESENCE_PRESENT,
                        FieldPresence::Absent => wire::FieldPresence::FIELD_PRESENCE_ABSENT,
                    }
                    .into(),
                    ..wire::FieldPresenceValue::default()
                }
                .into(),
            ),
            DataTypeAssertion::FieldName { index, name } => Assertion::FieldName(
                wire::FieldNameValue {
                    index: index.get(),
                    name: name.as_str().to_owned(),
                    ..wire::FieldNameValue::default()
                }
                .into(),
            ),
            DataTypeAssertion::FieldType { index, type_id } => Assertion::FieldType(
                wire::FieldTypeValue {
                    index: index.get(),
                    r#type: ElementMapping::type_identity(*type_id).into(),
                    ..wire::FieldTypeValue::default()
                }
                .into(),
            ),
            DataTypeAssertion::FieldOffset { index, bits } => Assertion::FieldOffset(
                wire::FieldBits {
                    index: index.get(),
                    bits: bits.get(),
                    ..wire::FieldBits::default()
                }
                .into(),
            ),
            DataTypeAssertion::FieldSize { index, bits } => Assertion::FieldSize(
                wire::FieldBits {
                    index: index.get(),
                    bits: bits.get(),
                    ..wire::FieldBits::default()
                }
                .into(),
            ),
            DataTypeAssertion::FieldMinimumSize { index, bits } => Assertion::FieldMinimumSize(
                wire::FieldBits {
                    index: index.get(),
                    bits: bits.get(),
                    ..wire::FieldBits::default()
                }
                .into(),
            ),
            DataTypeAssertion::Prototype { assertion } => {
                Assertion::Prototype(Self::prototype(assertion).into())
            }
            DataTypeAssertion::ObservedInteger { value } => {
                Assertion::ObservedInteger(Self::integer(value).into())
            }
            DataTypeAssertion::FieldObservedInteger { index, value } => {
                Assertion::FieldObservedInteger(
                    wire::FieldIntegerObservation {
                        index: index.get(),
                        value: Self::integer(value).into(),
                        ..wire::FieldIntegerObservation::default()
                    }
                    .into(),
                )
            }
        };
        wire::DataTypeAssertion {
            assertion: Some(assertion),
            ..wire::DataTypeAssertion::default()
        }
    }
    fn shape(shape: TypeShape) -> wire::TypeShape {
        use wire::type_shape::Shape;
        let shape = match shape {
            TypeShape::Primitive { encoding } => Shape::Primitive(Self::primitive(encoding).into()),
            TypeShape::Pointer { target } => {
                Shape::Pointer(ElementMapping::type_identity(target).into())
            }
            TypeShape::MemberPointer {
                containing_type,
                target,
            } => Shape::MemberPointer(
                wire::MemberPointerShape {
                    containing_type: ElementMapping::type_identity(containing_type).into(),
                    target: ElementMapping::type_identity(target).into(),
                    ..wire::MemberPointerShape::default()
                }
                .into(),
            ),
            TypeShape::Reference { target, category } => Shape::Reference(
                wire::ReferenceShape {
                    target: ElementMapping::type_identity(target).into(),
                    category: match category {
                        ReferenceKind::Lvalue => wire::ReferenceKind::REFERENCE_KIND_LVALUE,
                        ReferenceKind::Rvalue => wire::ReferenceKind::REFERENCE_KIND_RVALUE,
                    }
                    .into(),
                    ..wire::ReferenceShape::default()
                }
                .into(),
            ),
            TypeShape::Array { element, extent } => Shape::Array(
                wire::ArrayShape {
                    element: ElementMapping::type_identity(element).into(),
                    extent: Some(match extent {
                        ArrayExtent::Unknown {} => {
                            wire::array_shape::Extent::from(wire::UnknownExtent::default())
                        }
                        ArrayExtent::Known { count } => {
                            wire::array_shape::Extent::Count(count.get())
                        }
                    }),
                    ..wire::ArrayShape::default()
                }
                .into(),
            ),
            TypeShape::Record { category } => Shape::Record(
                match category {
                    RecordKind::Structure => wire::RecordKind::RECORD_KIND_STRUCTURE,
                    RecordKind::Class => wire::RecordKind::RECORD_KIND_CLASS,
                    RecordKind::Union => wire::RecordKind::RECORD_KIND_UNION,
                }
                .into(),
            ),
            TypeShape::Enumeration { underlying } => Shape::Enumeration(
                wire::EnumerationShape {
                    underlying: underlying.map(ElementMapping::type_identity).into(),
                    ..wire::EnumerationShape::default()
                }
                .into(),
            ),
            TypeShape::Alias { target } => {
                Shape::Alias(ElementMapping::type_identity(target).into())
            }
            TypeShape::Qualified { target, qualifier } => Shape::Qualified(
                wire::QualifiedShape {
                    target: ElementMapping::type_identity(target).into(),
                    qualifier: match qualifier {
                        Qualifier::Const => wire::Qualifier::QUALIFIER_CONST,
                        Qualifier::Volatile => wire::Qualifier::QUALIFIER_VOLATILE,
                        Qualifier::Restrict => wire::Qualifier::QUALIFIER_RESTRICT,
                    }
                    .into(),
                    ..wire::QualifiedShape::default()
                }
                .into(),
            ),
            TypeShape::Function {} => Shape::Function(wire::FunctionShape::default().into()),
        };
        wire::TypeShape {
            shape: Some(shape),
            ..wire::TypeShape::default()
        }
    }

    fn primitive(encoding: PrimitiveEncoding) -> wire::PrimitiveEncoding {
        match encoding {
            PrimitiveEncoding::Void => wire::PrimitiveEncoding::PRIMITIVE_ENCODING_VOID,
            PrimitiveEncoding::Boolean => wire::PrimitiveEncoding::PRIMITIVE_ENCODING_BOOLEAN,
            PrimitiveEncoding::SignedInteger => {
                wire::PrimitiveEncoding::PRIMITIVE_ENCODING_SIGNED_INTEGER
            }
            PrimitiveEncoding::UnsignedInteger => {
                wire::PrimitiveEncoding::PRIMITIVE_ENCODING_UNSIGNED_INTEGER
            }
            PrimitiveEncoding::Float => wire::PrimitiveEncoding::PRIMITIVE_ENCODING_FLOAT,
            PrimitiveEncoding::ComplexFloat => {
                wire::PrimitiveEncoding::PRIMITIVE_ENCODING_COMPLEX_FLOAT
            }
            PrimitiveEncoding::Character => wire::PrimitiveEncoding::PRIMITIVE_ENCODING_CHARACTER,
            PrimitiveEncoding::SignedCharacter => {
                wire::PrimitiveEncoding::PRIMITIVE_ENCODING_SIGNED_CHARACTER
            }
            PrimitiveEncoding::UnsignedCharacter => {
                wire::PrimitiveEncoding::PRIMITIVE_ENCODING_UNSIGNED_CHARACTER
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buffa::Message;
    use precision_binary_model::{BitCount, ElementCount};
    use precision_types::{FieldIndex, FieldName, TypeId};
    use serde_json::json;
    #[test]
    fn comparison_relations_and_typed_witnesses_survive_both_codecs() {
        use precision_types::{TypeComparison, TypeDefinition};
        use std::collections::BTreeMap;
        let left = TypeId::from_digest([1; 32]);
        let right = TypeId::from_digest([2; 32]);
        let node = |bits, encoding| {
            TypeDefinition::builder()
                .size(BitCount::new(bits))
                .shape(TypeShape::Primitive { encoding })
                .build()
        };
        let graphs = [
            BTreeMap::new(),
            BTreeMap::from([
                (left, node(1, PrimitiveEncoding::SignedInteger)),
                (right, node(u64::MAX, PrimitiveEncoding::SignedInteger)),
            ]),
            BTreeMap::from([
                (left, node(32, PrimitiveEncoding::SignedInteger)),
                (right, node(32, PrimitiveEncoding::Float)),
            ]),
        ];
        for (index, graph) in graphs.iter().enumerate() {
            let comparison = TypeComparison::compare(left, right, graph);
            let message = TypeMapping::comparison(&comparison);
            let json = serde_json::to_value(&message).unwrap();
            match index {
                0 => assert_eq!(json["unknown"], json!({})),
                1 => {
                    assert_eq!(json["incompatible"]["width"]["leftBits"], "1");
                    assert_eq!(
                        json["incompatible"]["width"]["rightBits"],
                        u64::MAX.to_string()
                    );
                }
                _ => {
                    assert_eq!(
                        json["incompatible"]["shape"]["leftShape"]["primitive"],
                        "PRIMITIVE_ENCODING_SIGNED_INTEGER"
                    );
                    assert_eq!(
                        json["incompatible"]["shape"]["rightShape"]["primitive"],
                        "PRIMITIVE_ENCODING_FLOAT"
                    );
                }
            }
            assert_eq!(
                wire::TypeComparison::decode_from_slice(&message.encode_to_vec()).unwrap(),
                message
            );
            assert_eq!(
                serde_json::from_value::<wire::TypeComparison>(json).unwrap(),
                message
            );
        }
        let same = TypeMapping::comparison(&TypeComparison::compare(left, left, &BTreeMap::new()));
        assert_eq!(serde_json::to_value(same).unwrap()["compatible"], json!({}));
    }
    #[test]
    fn integer_checks_keep_exact_values_typed_ranges_and_uncertainty_in_both_codecs() {
        use precision_types::{IntegerTypeCheck, IntegerValue, TypeDefinition};
        use std::collections::BTreeMap;
        let type_id = TypeId::from_digest([1; 32]);
        for (encoding, bits, value, range) in [
            (PrimitiveEncoding::SignedInteger, 8, vec![0, 128], "signed"),
            (
                PrimitiveEncoding::UnsignedInteger,
                u64::MAX,
                vec![255],
                "unsigned",
            ),
            (PrimitiveEncoding::Boolean, 8, vec![2], "boolean"),
        ] {
            let graph = BTreeMap::from([(
                type_id,
                TypeDefinition::builder()
                    .shape(TypeShape::Primitive { encoding })
                    .size(BitCount::new(bits))
                    .build(),
            )]);
            let checked = IntegerTypeCheck::check(
                &IntegerValue::from_signed_bytes_be(&value),
                type_id,
                &graph,
            );
            let message = TypeMapping::integer_check(&checked);
            assert_eq!(
                message
                    .value
                    .as_option()
                    .unwrap()
                    .signed_bytes_be
                    .as_slice(),
                value
            );
            let json = serde_json::to_value(&message).unwrap();
            assert_eq!(json["declaredType"]["typeId"], type_id.to_string());
            assert_eq!(
                json["violation"][range]["type"]["typeId"],
                type_id.to_string()
            );
            if range != "boolean" {
                assert_eq!(json["violation"][range]["bits"], bits.to_string());
            }
            assert_eq!(
                wire::IntegerTypeCheck::decode_from_slice(&message.encode_to_vec()).unwrap(),
                message
            );
            assert_eq!(
                serde_json::from_value::<wire::IntegerTypeCheck>(json).unwrap(),
                message
            );
        }
        let checked = IntegerTypeCheck::check(
            &IntegerValue::from_signed_bytes_be(&[0]),
            type_id,
            &BTreeMap::new(),
        );
        let message = TypeMapping::integer_check(&checked);
        assert!(message.violation.as_option().is_none());
        assert_eq!(
            serde_json::to_value(&message).unwrap()["value"]["signedBytesBe"],
            "AA=="
        );
        assert_eq!(
            wire::IntegerTypeCheck::decode_from_slice(&message.encode_to_vec()).unwrap(),
            message
        );
    }
    #[test]
    fn data_properties_keep_typed_payloads_and_full_widths_in_both_codecs() {
        let index = FieldIndex::new(u32::MAX);
        let type_id = TypeId::from_digest([1; 32]);
        let reference = json!({"typeId": type_id.to_string()});
        let bits = BitCount::new(u64::MAX);
        let count = bits.get().to_string();
        let cases = [
            (
                DataTypeAssertion::ObservedInteger {
                    value: precision_types::IntegerValue::from_signed_bytes_be(&[0, 128]),
                },
                json!({"observedInteger":{"signedBytesBe":"AIA="}}),
            ),
            (
                DataTypeAssertion::FieldObservedInteger {
                    index,
                    value: precision_types::IntegerValue::from_signed_bytes_be(&[255, 127]),
                },
                json!({"fieldObservedInteger":{"index":u32::MAX,"value":{"signedBytesBe":"/38="}}}),
            ),
            (
                DataTypeAssertion::Type { type_id },
                json!({"type": reference}),
            ),
            (DataTypeAssertion::Size { bits }, json!({"size": count})),
            (
                DataTypeAssertion::MinimumSize { bits },
                json!({"minimumSize": count}),
            ),
            (
                DataTypeAssertion::FieldPresence {
                    index,
                    presence: FieldPresence::Present,
                },
                json!({"fieldPresence": {"index": u32::MAX, "presence": "FIELD_PRESENCE_PRESENT"}}),
            ),
            (
                DataTypeAssertion::FieldPresence {
                    index,
                    presence: FieldPresence::Absent,
                },
                json!({"fieldPresence": {"index": u32::MAX, "presence": "FIELD_PRESENCE_ABSENT"}}),
            ),
            (
                DataTypeAssertion::FieldName {
                    index,
                    name: FieldName::new("next").unwrap(),
                },
                json!({"fieldName": {"index": u32::MAX, "name": "next"}}),
            ),
            (
                DataTypeAssertion::FieldType { index, type_id },
                json!({"fieldType": {"index": u32::MAX, "type": reference}}),
            ),
            (
                DataTypeAssertion::FieldOffset { index, bits },
                json!({"fieldOffset": {"index": u32::MAX, "bits": count}}),
            ),
            (
                DataTypeAssertion::FieldSize { index, bits },
                json!({"fieldSize": {"index": u32::MAX, "bits": count}}),
            ),
            (
                DataTypeAssertion::FieldMinimumSize { index, bits },
                json!({"fieldMinimumSize": {"index": u32::MAX, "bits": count}}),
            ),
            (
                DataTypeAssertion::Prototype {
                    assertion: PrototypeAssertion::ParameterCount {
                        count: ElementCount::new(0),
                    },
                },
                json!({"prototype": {"parameterCount": "0"}}),
            ),
            (
                DataTypeAssertion::Shape {
                    shape: TypeShape::Function {},
                },
                json!({"shape": {"function": {}}}),
            ),
        ];
        for (assertion, expected) in cases {
            let wire = TypeMapping::data(&assertion);
            assert_eq!(serde_json::to_value(&wire).unwrap(), expected);
            assert_eq!(
                serde_json::from_value::<wire::DataTypeAssertion>(expected).unwrap(),
                wire
            );
            assert_eq!(
                wire::DataTypeAssertion::decode_from_slice(&wire.encode_to_vec()).unwrap(),
                wire
            );
        }
    }
    #[test]
    fn prototype_properties_keep_parameter_return_and_zero_count_presence() {
        let type_id = TypeId::from_digest([1; 32]);
        let reference = json!({"typeId": type_id.to_string()});
        let cases = [
            (
                PrototypeAssertion::Type { type_id },
                json!({"type": reference}),
            ),
            (
                PrototypeAssertion::ParameterType {
                    index: precision_abi::ParameterIndex::new(u32::MAX),
                    type_id,
                },
                json!({"parameterType": {"index": u32::MAX, "type": reference}}),
            ),
            (
                PrototypeAssertion::ReturnType {
                    index: precision_abi::ReturnIndex::new(u32::MAX),
                    type_id,
                },
                json!({"returnType": {"index": u32::MAX, "type": reference}}),
            ),
            (
                PrototypeAssertion::ParameterCount {
                    count: ElementCount::new(0),
                },
                json!({"parameterCount": "0"}),
            ),
            (
                PrototypeAssertion::ParameterCount {
                    count: ElementCount::new(u64::MAX),
                },
                json!({"parameterCount": u64::MAX.to_string()}),
            ),
            (
                PrototypeAssertion::ParameterList {
                    kind: ParameterListKind::Fixed,
                },
                json!({"parameterList": "PARAMETER_LIST_KIND_FIXED"}),
            ),
            (
                PrototypeAssertion::ParameterList {
                    kind: ParameterListKind::Variadic,
                },
                json!({"parameterList": "PARAMETER_LIST_KIND_VARIADIC"}),
            ),
        ];
        for (assertion, expected) in cases {
            let wire = TypeMapping::prototype(&assertion);
            assert_eq!(serde_json::to_value(&wire).unwrap(), expected);
            assert_eq!(
                serde_json::from_value::<wire::PrototypeAssertion>(expected).unwrap(),
                wire
            );
            assert_eq!(
                wire::PrototypeAssertion::decode_from_slice(&wire.encode_to_vec()).unwrap(),
                wire
            );
        }
    }
    #[test]
    fn semantic_shapes_preserve_references_unknown_extents_and_explicit_zero() {
        let target = TypeId::from_digest([1; 32]);
        let reference = json!({"typeId": target.to_string()});
        let cases = vec![
            (TypeShape::Pointer { target }, json!({"pointer": reference})),
            (
                TypeShape::Array {
                    element: target,
                    extent: ArrayExtent::Unknown {},
                },
                json!({"array": {"element": reference, "unknown": {}}}),
            ),
            (
                TypeShape::Array {
                    element: target,
                    extent: ArrayExtent::Known {
                        count: ElementCount::new(0),
                    },
                },
                json!({"array": {"element": reference, "count": "0"}}),
            ),
            (
                TypeShape::Array {
                    element: target,
                    extent: ArrayExtent::Known {
                        count: ElementCount::new(u64::MAX),
                    },
                },
                json!({"array": {"element": reference, "count": u64::MAX.to_string()}}),
            ),
            (
                TypeShape::Enumeration { underlying: None },
                json!({"enumeration": {}}),
            ),
            (
                TypeShape::Enumeration {
                    underlying: Some(target),
                },
                json!({"enumeration": {"underlying": reference}}),
            ),
            (TypeShape::Alias { target }, json!({"alias": reference})),
            (TypeShape::Function {}, json!({"function": {}})),
        ];
        assert_shapes(cases);
    }

    #[test]
    fn member_pointer_wire_shapes_keep_both_independent_references() {
        let containing_type = TypeId::from_digest([1; 32]);
        let target = TypeId::from_digest([2; 32]);
        assert_shapes([(
            TypeShape::MemberPointer {
                containing_type,
                target,
            },
            json!({"memberPointer": {
                "containingType": {"typeId": containing_type.to_string()},
                "target": {"typeId": target.to_string()},
            }}),
        )]);
    }
    #[test]
    fn primitive_shapes_keep_every_value_encoding() {
        let mut cases = Vec::new();
        cases.push((
            TypeShape::Primitive {
                encoding: PrimitiveEncoding::Void,
            },
            json!({"primitive": "PRIMITIVE_ENCODING_VOID"}),
        ));
        cases.push((
            TypeShape::Primitive {
                encoding: PrimitiveEncoding::Boolean,
            },
            json!({"primitive": "PRIMITIVE_ENCODING_BOOLEAN"}),
        ));
        cases.push((
            TypeShape::Primitive {
                encoding: PrimitiveEncoding::SignedInteger,
            },
            json!({"primitive": "PRIMITIVE_ENCODING_SIGNED_INTEGER"}),
        ));
        cases.push((
            TypeShape::Primitive {
                encoding: PrimitiveEncoding::UnsignedInteger,
            },
            json!({"primitive": "PRIMITIVE_ENCODING_UNSIGNED_INTEGER"}),
        ));
        cases.push((
            TypeShape::Primitive {
                encoding: PrimitiveEncoding::Float,
            },
            json!({"primitive": "PRIMITIVE_ENCODING_FLOAT"}),
        ));
        cases.push((
            TypeShape::Primitive {
                encoding: PrimitiveEncoding::ComplexFloat,
            },
            json!({"primitive": "PRIMITIVE_ENCODING_COMPLEX_FLOAT"}),
        ));
        cases.push((
            TypeShape::Primitive {
                encoding: PrimitiveEncoding::Character,
            },
            json!({"primitive": "PRIMITIVE_ENCODING_CHARACTER"}),
        ));
        cases.push((
            TypeShape::Primitive {
                encoding: PrimitiveEncoding::SignedCharacter,
            },
            json!({"primitive": "PRIMITIVE_ENCODING_SIGNED_CHARACTER"}),
        ));
        cases.push((
            TypeShape::Primitive {
                encoding: PrimitiveEncoding::UnsignedCharacter,
            },
            json!({"primitive": "PRIMITIVE_ENCODING_UNSIGNED_CHARACTER"}),
        ));
        assert_shapes(cases);
    }
    #[test]
    fn records_references_and_qualifiers_keep_their_categories() {
        let target = TypeId::from_digest([1; 32]);
        let reference = json!({"typeId": target.to_string()});
        let mut cases = Vec::new();
        cases.push((
            TypeShape::Record {
                category: RecordKind::Structure,
            },
            json!({"record": "RECORD_KIND_STRUCTURE"}),
        ));
        cases.push((
            TypeShape::Record {
                category: RecordKind::Class,
            },
            json!({"record": "RECORD_KIND_CLASS"}),
        ));
        cases.push((
            TypeShape::Record {
                category: RecordKind::Union,
            },
            json!({"record": "RECORD_KIND_UNION"}),
        ));
        cases.push((
            TypeShape::Reference {
                target,
                category: ReferenceKind::Lvalue,
            },
            json!({"reference": {"target": reference, "category": "REFERENCE_KIND_LVALUE"}}),
        ));
        cases.push((
            TypeShape::Reference {
                target,
                category: ReferenceKind::Rvalue,
            },
            json!({"reference": {"target": reference, "category": "REFERENCE_KIND_RVALUE"}}),
        ));
        cases.push((
            TypeShape::Qualified {
                target,
                qualifier: Qualifier::Const,
            },
            json!({"qualified": {"target": reference, "qualifier": "QUALIFIER_CONST"}}),
        ));
        cases.push((
            TypeShape::Qualified {
                target,
                qualifier: Qualifier::Volatile,
            },
            json!({"qualified": {"target": reference, "qualifier": "QUALIFIER_VOLATILE"}}),
        ));
        cases.push((
            TypeShape::Qualified {
                target,
                qualifier: Qualifier::Restrict,
            },
            json!({"qualified": {"target": reference, "qualifier": "QUALIFIER_RESTRICT"}}),
        ));
        assert_shapes(cases);
    }
    fn assert_shapes(cases: impl IntoIterator<Item = (TypeShape, serde_json::Value)>) {
        for (shape, expected) in cases {
            let wire = TypeMapping::shape(shape);
            assert_eq!(serde_json::to_value(&wire).unwrap(), expected);
            assert_eq!(
                serde_json::from_value::<wire::TypeShape>(expected).unwrap(),
                wire
            );
            assert_eq!(
                wire::TypeShape::decode_from_slice(&wire.encode_to_vec()).unwrap(),
                wire
            );
        }
    }
}
