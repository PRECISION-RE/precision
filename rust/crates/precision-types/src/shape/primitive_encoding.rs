use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Primitive semantic encoding; storage width is an independent assertion.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(rename_all = "snake_case")]
#[wire(view = PrimitiveEncodingView)]
#[wire_source(error = PrimitiveEncodingSourceError, constructed, buffered_error = PrimitiveEncodingBufferedSourceError)]
pub enum PrimitiveEncoding {
    /// No value.
    Void,
    /// Boolean truth value.
    Boolean,
    /// Signed two's-complement integer.
    SignedInteger,
    /// Unsigned integer.
    UnsignedInteger,
    /// Floating-point value without an asserted format.
    Float,
    /// Complex pair of floating-point components.
    ComplexFloat,
    /// Character with source-defined signedness.
    Character,
    /// Signed character.
    SignedCharacter,
    /// Unsigned character.
    UnsignedCharacter,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primitive_encodings_keep_distinct_meanings() {
        let values = [
            PrimitiveEncoding::Void,
            PrimitiveEncoding::Boolean,
            PrimitiveEncoding::SignedInteger,
            PrimitiveEncoding::UnsignedInteger,
            PrimitiveEncoding::Float,
            PrimitiveEncoding::ComplexFloat,
            PrimitiveEncoding::Character,
            PrimitiveEncoding::SignedCharacter,
            PrimitiveEncoding::UnsignedCharacter,
        ];
        assert_eq!(
            values
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            values.len()
        );
        for value in values {
            assert_eq!(
                serde_json::from_str::<PrimitiveEncoding>(&serde_json::to_string(&value).unwrap())
                    .unwrap(),
                value
            );
        }
    }
}
