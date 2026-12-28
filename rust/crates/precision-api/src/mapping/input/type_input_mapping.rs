use crate::mapping::element_mapping::ElementMapping;
use crate::mapping::input_validation::InputValidation;
use connectrpc::ConnectError;
use precision_abi::{ParameterIndex, ReturnIndex};
use precision_binary_model::{BitCount, ElementCount};
use precision_claims::{DataTypeAssertion, PrototypeAssertion};
use precision_contract::precision::types::v1 as wire;
use precision_types::{
    ArrayExtent, FieldIndex, FieldName, FieldPresence, IntegerValue, ParameterListKind,
    PrimitiveEncoding, Qualifier, RecordKind, ReferenceKind, TypeShape,
};

/// Referenced semantic definitions decoded without recursive expansion.
pub(super) struct TypeInputMapping;
impl TypeInputMapping {
    pub(super) fn prototype(
        assertion: &wire::PrototypeAssertion,
    ) -> Result<PrototypeAssertion, ConnectError> {
        use wire::prototype_assertion::Assertion;
        Ok(
            match assertion
                .assertion
                .as_ref()
                .ok_or_else(|| InputValidation::missing("prototype.assertion"))?
            {
                Assertion::Type(reference) => PrototypeAssertion::Type {
                    type_id: ElementMapping::parse_type(reference)?,
                },
                Assertion::ParameterType(parameter) => PrototypeAssertion::ParameterType {
                    index: ParameterIndex::new(parameter.index),
                    type_id: ElementMapping::parse_type(&parameter.r#type)?,
                },
                Assertion::ReturnType(output) => PrototypeAssertion::ReturnType {
                    index: ReturnIndex::new(output.index),
                    type_id: ElementMapping::parse_type(&output.r#type)?,
                },
                Assertion::ParameterCount(count) => PrototypeAssertion::ParameterCount {
                    count: ElementCount::new(*count),
                },
                Assertion::ParameterList(kind) => PrototypeAssertion::ParameterList {
                    kind: match kind.as_known() {
                        Some(wire::ParameterListKind::PARAMETER_LIST_KIND_FIXED) => {
                            ParameterListKind::Fixed
                        }
                        Some(wire::ParameterListKind::PARAMETER_LIST_KIND_VARIADIC) => {
                            ParameterListKind::Variadic
                        }
                        Some(wire::ParameterListKind::PARAMETER_LIST_KIND_UNSPECIFIED) | None => {
                            return Err(InputValidation::enumeration("prototype.parameter_list"));
                        }
                    },
                },
            },
        )
    }
    pub(super) fn data(
        assertion: &wire::DataTypeAssertion,
    ) -> Result<DataTypeAssertion, ConnectError> {
        use wire::data_type_assertion::Assertion;
        Ok(
            match assertion
                .assertion
                .as_ref()
                .ok_or_else(|| InputValidation::missing("data.assertion"))?
            {
                Assertion::Type(reference) => DataTypeAssertion::Type {
                    type_id: ElementMapping::parse_type(reference)?,
                },
                Assertion::Shape(shape) => DataTypeAssertion::Shape {
                    shape: Self::shape(shape)?,
                },
                Assertion::Size(bits) => DataTypeAssertion::Size {
                    bits: BitCount::new(*bits),
                },
                Assertion::MinimumSize(bits) => DataTypeAssertion::MinimumSize {
                    bits: BitCount::new(*bits),
                },
                Assertion::FieldPresence(field) => DataTypeAssertion::FieldPresence {
                    index: FieldIndex::new(field.index),
                    presence: match field.presence.as_known() {
                        Some(wire::FieldPresence::FIELD_PRESENCE_PRESENT) => FieldPresence::Present,
                        Some(wire::FieldPresence::FIELD_PRESENCE_ABSENT) => FieldPresence::Absent,
                        Some(wire::FieldPresence::FIELD_PRESENCE_UNSPECIFIED) | None => {
                            return Err(InputValidation::enumeration("field.presence"));
                        }
                    },
                },
                Assertion::FieldName(field) => DataTypeAssertion::FieldName {
                    index: FieldIndex::new(field.index),
                    name: FieldName::new(&field.name).map_err(InputValidation::of)?,
                },
                Assertion::FieldType(field) => DataTypeAssertion::FieldType {
                    index: FieldIndex::new(field.index),
                    type_id: ElementMapping::parse_type(&field.r#type)?,
                },
                Assertion::FieldOffset(field) => DataTypeAssertion::FieldOffset {
                    index: FieldIndex::new(field.index),
                    bits: BitCount::new(field.bits),
                },
                Assertion::FieldSize(field) => DataTypeAssertion::FieldSize {
                    index: FieldIndex::new(field.index),
                    bits: BitCount::new(field.bits),
                },
                Assertion::FieldMinimumSize(field) => DataTypeAssertion::FieldMinimumSize {
                    index: FieldIndex::new(field.index),
                    bits: BitCount::new(field.bits),
                },
                Assertion::Prototype(prototype) => DataTypeAssertion::Prototype {
                    assertion: Self::prototype(prototype)?,
                },
                Assertion::ObservedInteger(value) => DataTypeAssertion::ObservedInteger {
                    value: Self::integer(value)?,
                },
                Assertion::FieldObservedInteger(field) => DataTypeAssertion::FieldObservedInteger {
                    index: FieldIndex::new(field.index),
                    value: Self::integer(&field.value)?,
                },
            },
        )
    }
    fn integer(value: &wire::IntegerValue) -> Result<IntegerValue, ConnectError> {
        IntegerValue::from_canonical_bytes_be(&value.signed_bytes_be).map_err(InputValidation::of)
    }
    fn shape(shape: &wire::TypeShape) -> Result<TypeShape, ConnectError> {
        use wire::type_shape::Shape;
        Ok(
            match shape
                .shape
                .as_ref()
                .ok_or_else(|| InputValidation::missing("type.shape"))?
            {
                Shape::Primitive(encoding) => TypeShape::Primitive {
                    encoding: Self::primitive(*encoding)?,
                },
                Shape::Pointer(reference) => TypeShape::Pointer {
                    target: ElementMapping::parse_type(reference)?,
                },
                Shape::MemberPointer(reference) => TypeShape::MemberPointer {
                    containing_type: ElementMapping::parse_type(&reference.containing_type)?,
                    target: ElementMapping::parse_type(&reference.target)?,
                },
                Shape::Alias(reference) => TypeShape::Alias {
                    target: ElementMapping::parse_type(reference)?,
                },
                Shape::Reference(reference) => TypeShape::Reference {
                    target: ElementMapping::parse_type(&reference.target)?,
                    category: match reference.category.as_known() {
                        Some(wire::ReferenceKind::REFERENCE_KIND_LVALUE) => ReferenceKind::Lvalue,
                        Some(wire::ReferenceKind::REFERENCE_KIND_RVALUE) => ReferenceKind::Rvalue,
                        Some(wire::ReferenceKind::REFERENCE_KIND_UNSPECIFIED) | None => {
                            return Err(InputValidation::enumeration("reference.category"));
                        }
                    },
                },
                Shape::Array(array) => TypeShape::Array {
                    element: ElementMapping::parse_type(&array.element)?,
                    extent: match array
                        .extent
                        .as_ref()
                        .ok_or_else(|| InputValidation::missing("array.extent"))?
                    {
                        wire::array_shape::Extent::Unknown(_) => ArrayExtent::Unknown {},
                        wire::array_shape::Extent::Count(count) => ArrayExtent::Known {
                            count: ElementCount::new(*count),
                        },
                    },
                },
                Shape::Record(category) => TypeShape::Record {
                    category: match category.as_known() {
                        Some(wire::RecordKind::RECORD_KIND_STRUCTURE) => RecordKind::Structure,
                        Some(wire::RecordKind::RECORD_KIND_CLASS) => RecordKind::Class,
                        Some(wire::RecordKind::RECORD_KIND_UNION) => RecordKind::Union,
                        Some(wire::RecordKind::RECORD_KIND_UNSPECIFIED) | None => {
                            return Err(InputValidation::enumeration("record.category"));
                        }
                    },
                },
                Shape::Enumeration(enumeration) => TypeShape::Enumeration {
                    underlying: enumeration
                        .underlying
                        .as_option()
                        .map(ElementMapping::parse_type)
                        .transpose()?,
                },
                Shape::Qualified(qualified) => TypeShape::Qualified {
                    target: ElementMapping::parse_type(&qualified.target)?,
                    qualifier: match qualified.qualifier.as_known() {
                        Some(wire::Qualifier::QUALIFIER_CONST) => Qualifier::Const,
                        Some(wire::Qualifier::QUALIFIER_VOLATILE) => Qualifier::Volatile,
                        Some(wire::Qualifier::QUALIFIER_RESTRICT) => Qualifier::Restrict,
                        Some(wire::Qualifier::QUALIFIER_UNSPECIFIED) | None => {
                            return Err(InputValidation::enumeration("qualified.qualifier"));
                        }
                    },
                },
                Shape::Function(_) => TypeShape::Function {},
            },
        )
    }
    fn primitive(
        encoding: buffa::EnumValue<wire::PrimitiveEncoding>,
    ) -> Result<PrimitiveEncoding, ConnectError> {
        use wire::PrimitiveEncoding as W;
        match encoding.as_known() {
            Some(W::PRIMITIVE_ENCODING_VOID) => Ok(PrimitiveEncoding::Void),
            Some(W::PRIMITIVE_ENCODING_BOOLEAN) => Ok(PrimitiveEncoding::Boolean),
            Some(W::PRIMITIVE_ENCODING_SIGNED_INTEGER) => Ok(PrimitiveEncoding::SignedInteger),
            Some(W::PRIMITIVE_ENCODING_UNSIGNED_INTEGER) => Ok(PrimitiveEncoding::UnsignedInteger),
            Some(W::PRIMITIVE_ENCODING_FLOAT) => Ok(PrimitiveEncoding::Float),
            Some(W::PRIMITIVE_ENCODING_COMPLEX_FLOAT) => Ok(PrimitiveEncoding::ComplexFloat),
            Some(W::PRIMITIVE_ENCODING_CHARACTER) => Ok(PrimitiveEncoding::Character),
            Some(W::PRIMITIVE_ENCODING_SIGNED_CHARACTER) => Ok(PrimitiveEncoding::SignedCharacter),
            Some(W::PRIMITIVE_ENCODING_UNSIGNED_CHARACTER) => {
                Ok(PrimitiveEncoding::UnsignedCharacter)
            }
            Some(W::PRIMITIVE_ENCODING_UNSPECIFIED) | None => {
                Err(InputValidation::enumeration("primitive.encoding"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::type_mapping::TypeMapping;
    use buffa::Message;
    use precision_types::TypeId;
    use serde_json::json;

    #[test]
    fn member_pointer_inputs_preserve_both_references_through_both_codecs() {
        let containing_type = TypeId::from_digest([1; 32]);
        let target = TypeId::from_digest([2; 32]);
        let expected = DataTypeAssertion::Shape {
            shape: TypeShape::MemberPointer {
                containing_type,
                target,
            },
        };
        let projected = TypeMapping::data(&expected);
        for wire in [
            wire::DataTypeAssertion::decode_from_slice(&projected.encode_to_vec()).unwrap(),
            serde_json::from_value(serde_json::to_value(&projected).unwrap()).unwrap(),
        ] {
            assert_eq!(TypeInputMapping::data(&wire).unwrap(), expected);
        }
    }

    #[test]
    fn member_pointer_inputs_refuse_missing_or_malformed_required_references() {
        let target = json!({"typeId": TypeId::from_digest([1; 32]).to_string()});
        for pointer in [
            json!({"target": target}),
            json!({"containingType": target}),
            json!({"containingType": {"typeId": "bad"}, "target": target}),
            json!({"containingType": target, "target": {"typeId": "bad"}}),
        ] {
            let wire: wire::DataTypeAssertion = serde_json::from_value(json!({
                "shape": {"memberPointer": pointer},
            }))
            .unwrap();
            assert_eq!(
                TypeInputMapping::data(&wire).unwrap_err().code,
                connectrpc::ErrorCode::InvalidArgument
            );
        }
    }
}
