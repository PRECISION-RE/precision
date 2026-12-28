use precision_binary_model::BitCount;
use precision_claims::{DataTypeAssertion, PrototypeAssertion};
use precision_types::{FieldIndex, FieldName, FieldPresence, IntegerValue, TypeId, TypeShape};

/// Payloads of all declared data-type assertion variants.
pub(crate) fn assertions() -> Result<Vec<DataTypeAssertion>, Box<dyn std::error::Error>> {
    let type_id = TypeId::from_digest([7; 32]);
    let index = FieldIndex::new(2);
    Ok(vec![
        DataTypeAssertion::Type { type_id },
        DataTypeAssertion::ObservedInteger {
            value: IntegerValue::from_canonical_bytes_be(&[0, 128])?,
        },
        DataTypeAssertion::FieldObservedInteger {
            index,
            value: IntegerValue::from_canonical_bytes_be(&[128])?,
        },
        DataTypeAssertion::Shape {
            shape: TypeShape::Pointer { target: type_id },
        },
        DataTypeAssertion::Size {
            bits: BitCount::new(32),
        },
        DataTypeAssertion::MinimumSize {
            bits: BitCount::new(16),
        },
        DataTypeAssertion::FieldPresence {
            index,
            presence: FieldPresence::Absent,
        },
        DataTypeAssertion::FieldName {
            index,
            name: FieldName::new("champ-é-𐐀")?,
        },
        DataTypeAssertion::FieldType { index, type_id },
        DataTypeAssertion::FieldOffset {
            index,
            bits: BitCount::new(8),
        },
        DataTypeAssertion::FieldSize {
            index,
            bits: BitCount::new(32),
        },
        DataTypeAssertion::FieldMinimumSize {
            index,
            bits: BitCount::new(16),
        },
        DataTypeAssertion::Prototype {
            assertion: PrototypeAssertion::Type { type_id },
        },
    ])
}
