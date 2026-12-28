//! The numeric kinds of the scoped carrier reach the conversion boundary unchanged (V-B-8): raw 64-bit integers up
//! to the safe boundary and refused past it, native 128-bit integers as decimal text, and binary32 and binary64
//! values in the spelling of each mode. Every value goes through the scoped entry and is compared with the owned
//! codecs on the same value.
#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::ops::ControlFlow;

use precision_project_format::{
    EmissionError, EmissionMode, encode_identity, encode_record, encode_scoped,
};
use precision_wire_model::{NodeVisitor, WireNode, WireValue};
use serde::{Serialize, Serializer};

/// One scalar of the scoped carrier, delivered as the node kind it names.
#[derive(Debug, Clone, Copy)]
enum Scalar {
    Unsigned(u64),
    Signed(i64),
    Unsigned128(u128),
    Signed128(i128),
    Float32(f32),
    Float64(f64),
}

impl Serialize for Scalar {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            Self::Unsigned(value) => serializer.serialize_u64(value),
            Self::Signed(value) => serializer.serialize_i64(value),
            Self::Unsigned128(value) => serializer.serialize_u128(value),
            Self::Signed128(value) => serializer.serialize_i128(value),
            Self::Float32(value) => serializer.serialize_f32(value),
            Self::Float64(value) => serializer.serialize_f64(value),
        }
    }
}

impl WireValue for Scalar {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(match *self {
            Self::Unsigned(value) => WireNode::Unsigned(value),
            Self::Signed(value) => WireNode::Signed(value),
            Self::Unsigned128(value) => WireNode::Unsigned128(value),
            Self::Signed128(value) => WireNode::Signed128(value),
            Self::Float32(value) => WireNode::Float32(value),
            Self::Float64(value) => WireNode::Float64(value),
        })
    }
}

const MAX_SAFE: u64 = 9_007_199_254_740_991;

/// The scoped entry and the owned codec agree on `scalar` in `mode`: the same bytes, or both refuse.
fn agrees_with_the_owned_codec(
    scalar: Scalar,
    mode: EmissionMode,
) -> Result<Vec<u8>, EmissionError> {
    let scoped = encode_scoped(&scalar, mode);
    let owned = match mode {
        EmissionMode::Record => encode_record(&scalar),
        EmissionMode::Identity => encode_identity(&scalar),
    };
    assert_eq!(
        scoped.is_ok(),
        owned.is_ok(),
        "{scalar:?} in {mode:?}: the scoped entry and the owned codec both accept or both refuse"
    );
    if let (Ok(scoped), Ok(owned)) = (&scoped, &owned) {
        assert_eq!(scoped, owned, "{scalar:?} in {mode:?}");
    }
    scoped
}

fn text(scalar: Scalar, mode: EmissionMode) -> String {
    String::from_utf8(agrees_with_the_owned_codec(scalar, mode).unwrap()).unwrap()
}

#[test]
fn a_raw_64_bit_integer_is_unchanged_up_to_the_safe_boundary() {
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        assert_eq!(text(Scalar::Unsigned(0), mode), "0");
        assert_eq!(text(Scalar::Unsigned(MAX_SAFE), mode), "9007199254740991");
        assert_eq!(text(Scalar::Signed(0), mode), "0");
        assert_eq!(
            text(Scalar::Signed(-i64::try_from(MAX_SAFE).unwrap()), mode),
            "-9007199254740991"
        );
    }
}

#[test]
fn a_raw_64_bit_integer_past_the_safe_boundary_is_refused_in_both_modes() {
    let past = MAX_SAFE + 1;
    let negative_past = -i64::try_from(past).unwrap();
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        for scalar in [
            Scalar::Unsigned(past),
            Scalar::Unsigned(u64::MAX),
            Scalar::Signed(negative_past),
            Scalar::Signed(i64::MIN),
        ] {
            assert!(
                matches!(
                    agrees_with_the_owned_codec(scalar, mode),
                    Err(EmissionError::UnsafeInteger { .. })
                ),
                "{scalar:?} in {mode:?} is an unsafe integer"
            );
        }
    }
}

#[test]
fn a_native_128_bit_integer_stays_decimal_text_in_both_modes() {
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        assert_eq!(
            text(Scalar::Unsigned128(u128::MAX), mode),
            "\"340282366920938463463374607431768211455\""
        );
        assert_eq!(
            text(Scalar::Signed128(i128::MIN), mode),
            "\"-170141183460469231731687303715884105728\""
        );
        // A 128-bit value below the safe boundary keeps its decimal text spelling: its width is its kind.
        assert_eq!(text(Scalar::Unsigned128(7), mode), "\"7\"");
    }
}

#[test]
fn a_binary32_value_is_written_as_the_spelling_of_its_exact_binary64_widening_in_both_modes() {
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        assert_eq!(text(Scalar::Float32(0.1), mode), "0.10000000149011612");
        assert_eq!(text(Scalar::Float32(-0.0), mode), "0");
        assert_eq!(text(Scalar::Float32(16_777_216.0), mode), "16777216");
        for value in [0.1_f32, f32::MAX, f32::from_bits(1), -123.456] {
            assert_eq!(
                text(Scalar::Float32(value), mode),
                text(Scalar::Float64(f64::from(value)), mode),
                "{value} widens exactly"
            );
        }
    }
}

#[test]
fn a_binary64_value_has_the_same_canonical_spelling_in_both_modes() {
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        assert_eq!(text(Scalar::Float64(-2.5e-7), mode), "-2.5e-7");
        assert_eq!(text(Scalar::Float64(1e21), mode), "1e+21");
        assert_eq!(text(Scalar::Float64(0.1), mode), "0.1");
        assert_eq!(
            text(Scalar::Float64(f64::MAX), mode),
            "1.7976931348623157e+308"
        );
        assert_eq!(text(Scalar::Float64(5e-324), mode), "5e-324");
    }
}

#[test]
fn a_non_finite_floating_value_is_refused_in_both_modes() {
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        for scalar in [
            Scalar::Float32(f32::NAN),
            Scalar::Float32(f32::INFINITY),
            Scalar::Float64(f64::NAN),
            Scalar::Float64(f64::NEG_INFINITY),
        ] {
            assert!(
                matches!(
                    agrees_with_the_owned_codec(scalar, mode),
                    Err(EmissionError::NonFiniteNumber)
                ),
                "{scalar:?} in {mode:?} is not finite"
            );
        }
    }
}
