use serde::Serialize;
use serde::ser::{SerializeMap, SerializeSeq};
use serde_json::{Value, value::RawValue};

use super::RecordError;

/// Deterministic identity JSON with exact integers and canonical floats, strings and member order.
///
/// 64-bit integers beyond the safe JSON number range are refused ([`super::encode_record`]).
/// 128-bit integers are decimal text.
/// Integer member keys follow persisted binary64 normalization.
/// Finite binary32 values promote to binary64; nonfinite values are refused recursively.
/// Member names follow persisted canonical key conversion; equal names retain the first member.
/// The attested value must have stable human-readable Serde serialization.
///
/// # Errors
///
/// Typed capture, numeric qualification or canonical encoding failures preserve their sources.
pub fn encode_identity<T: Serialize + ?Sized>(identity: &T) -> Result<Vec<u8>, RecordError> {
    let mut captured = serde_content::Serializer::new()
        .human_readable()
        .serialize(identity)
        .map_err(RecordError::Capture)?;
    super::identity_content::normalize_content(&mut captured)?;
    super::safe_integer::refuse_unsafe_integers(&mut captured)?;
    super::first_members::retain_first_members(&mut captured)?;
    super::canonical_write::check_identity(&captured)?;
    let value = serde_json::to_value(&captured).map_err(RecordError::Encode)?;
    serde_json::to_vec(&IdentityValue(&value)).map_err(RecordError::Encode)
}

struct IdentityValue<'a>(&'a Value);

impl Serialize for IdentityValue<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Value::Object(members) => {
                let mut ordered: Vec<_> = members.iter().collect();
                ordered
                    .sort_by(|(left, _), (right, _)| left.encode_utf16().cmp(right.encode_utf16()));
                let mut map = serializer.serialize_map(Some(ordered.len()))?;
                for (key, value) in ordered {
                    map.serialize_entry(key, &IdentityValue(value))?;
                }
                map.end()
            }
            Value::Array(values) => {
                let mut sequence = serializer.serialize_seq(Some(values.len()))?;
                for value in values {
                    sequence.serialize_element(&IdentityValue(value))?;
                }
                sequence.end()
            }
            Value::Number(number) => {
                let text = number.to_string();
                let encoded = if text.contains(['.', 'e', 'E']) {
                    serde_json_canonicalizer::to_string(number)
                        .map_err(serde::ser::Error::custom)?
                } else {
                    text
                };
                RawValue::from_string(encoded)
                    .map_err(serde::ser::Error::custom)?
                    .serialize(serializer)
            }
            Value::Null | Value::Bool(_) | Value::String(_) => self.0.serialize(serializer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_decimal_integer::{MAX_SAFE_JSON_INTEGER, MIN_SAFE_JSON_INTEGER};
    use std::error::Error;

    #[derive(Clone, Copy, Serialize)]
    struct Newtype<T>(T);

    #[derive(Serialize)]
    struct TupleFields<T>(T);

    #[derive(Serialize)]
    struct NamedField<T> {
        value: T,
    }

    #[derive(Serialize)]
    enum Variant<T> {
        Newtype(T),
        Tuple(T, Option<T>),
        Struct { value: T },
    }

    struct SplitMap<T>(T);

    #[derive(Clone, Copy)]
    struct NumericKey<T>(T);

    #[derive(Clone, Copy, Serialize)]
    #[serde(untagged)]
    enum MemberKey {
        Number(f64),
        Unsigned(u128),
        Signed(i128),
        Text(&'static str),
    }

    struct Members(Vec<(MemberKey, &'static str)>);

    impl Serialize for Members {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(self.0.len()))?;
            for (key, value) in &self.0 {
                map.serialize_key(key)?;
                map.serialize_value(value)?;
            }
            map.end()
        }
    }

    impl<T: Serialize> Serialize for NumericKey<T> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_entry(&self.0, "value")?;
            map.end()
        }
    }

    impl<T: Serialize> Serialize for SplitMap<T> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_key("nested")?;
            map.serialize_value(&Some(Newtype(&self.0)))?;
            map.end()
        }
    }

    #[test]
    fn canonical_floating_member_names_survive_every_wrapped_map_form() {
        for number in [
            0.0_f64,
            -0.0,
            1.0,
            1e20,
            1e21,
            1e-6,
            1e-7,
            9_007_199_254_740_992.0,
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            f64::MIN,
            f64::MAX,
        ] {
            let canonical = super::super::encode_record(&NumericKey(number)).unwrap();
            assert_eq!(encode_identity(&NumericKey(number)).unwrap(), canonical);
            let members: std::collections::BTreeMap<String, String> =
                serde_json::from_slice(&canonical).unwrap();
            let name = members.keys().next().unwrap();
            for (numeric, literal) in forms(NumericKey(number))
                .into_iter()
                .zip(forms(NumericKey(name.as_str())))
            {
                assert_eq!(numeric.unwrap(), literal.unwrap());
            }
        }
        for number in [
            0.0_f32,
            -0.0,
            1.0,
            0.1,
            f32::from_bits(1),
            f32::MIN_POSITIVE,
            f32::MIN,
            f32::MAX,
        ] {
            assert_eq!(
                encode_identity(&NumericKey(number)).unwrap(),
                super::super::encode_record(&NumericKey(number)).unwrap()
            );
        }
        for (numeric, literal) in forms(NumericKey(1.0_f64))
            .into_iter()
            .zip(forms(NumericKey("1.0")))
        {
            assert_ne!(numeric.unwrap(), literal.unwrap());
        }
        for (number, literal) in [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1e20, "1e+20"),
            (9_007_199_254_740_992.0, "9007199254740992.0"),
        ] {
            assert_ne!(
                encode_identity(&NumericKey(number)).unwrap(),
                encode_identity(&NumericKey(literal)).unwrap()
            );
        }
        assert_eq!(
            encode_identity(&NumericKey(-0.0_f64)).unwrap(),
            encode_identity(&NumericKey(0.0_f64)).unwrap()
        );
        assert_eq!(
            encode_identity(&NumericKey(Newtype(Some(1.0_f64)))).unwrap(),
            br#"{"1":"value"}"#
        );
    }

    #[test]
    fn integer_member_names_within_the_safe_range_match_the_record() {
        for value in [
            0_u128,
            1,
            u128::from(u64::try_from(MAX_SAFE_JSON_INTEGER).unwrap()),
        ] {
            assert_eq!(
                encode_identity(&NumericKey(value)).unwrap(),
                super::super::encode_record(&NumericKey(value)).unwrap()
            );
        }
        for value in [MIN_SAFE_JSON_INTEGER, -1, 0, 1, MAX_SAFE_JSON_INTEGER] {
            assert_eq!(
                encode_identity(&NumericKey(Newtype(Some(value)))).unwrap(),
                super::super::encode_record(&NumericKey(Newtype(Some(value)))).unwrap()
            );
        }
    }

    #[test]
    fn integer_member_names_beyond_the_safe_range_keep_their_decimal_text() {
        assert_eq!(
            encode_identity(&NumericKey(u128::from(u64::MAX))).unwrap(),
            br#"{"18446744073709551615":"value"}"#
        );
        assert_eq!(
            encode_identity(&NumericKey(Newtype(Some(i128::MIN)))).unwrap(),
            br#"{"-170141183460469231731687303715884105728":"value"}"#
        );
    }

    #[test]
    fn canonical_member_names_preserve_distinct_entries_and_first_equal_entry() {
        let distinct = Members(vec![
            (MemberKey::Number(1.0), "numeric"),
            (MemberKey::Text("1.0"), "string"),
        ]);
        assert_eq!(
            encode_identity(&distinct).unwrap(),
            br#"{"1":"numeric","1.0":"string"}"#
        );
        for members in [
            Members(vec![
                (MemberKey::Number(1.0), "first"),
                (MemberKey::Text("1"), "last"),
            ]),
            Members(vec![
                (MemberKey::Text("1"), "first"),
                (MemberKey::Number(1.0), "last"),
            ]),
            Members(vec![
                (MemberKey::Text("0"), "first"),
                (MemberKey::Number(-0.0), "last"),
            ]),
            Members(vec![
                (MemberKey::Number(-0.0), "first"),
                (MemberKey::Text("0"), "last"),
            ]),
            Members(vec![
                (MemberKey::Unsigned(9_007_199_254_740_991), "first"),
                (MemberKey::Text("9007199254740991"), "last"),
            ]),
            Members(vec![
                (MemberKey::Text("9007199254740991"), "first"),
                (MemberKey::Unsigned(9_007_199_254_740_991), "last"),
            ]),
            Members(vec![
                (MemberKey::Signed(-9_007_199_254_740_991), "first"),
                (MemberKey::Text("-9007199254740991"), "last"),
            ]),
        ] {
            let encoded = encode_identity(&members).unwrap();
            let retained: std::collections::BTreeMap<String, String> =
                serde_json::from_slice(&encoded).unwrap();
            assert_eq!(retained.len(), 1);
            assert_eq!(encoded, super::super::encode_record(&members).unwrap());
        }
        assert_ne!(
            encode_identity(&distinct).unwrap(),
            encode_identity(&Members(vec![(MemberKey::Text("1.0"), "string")])).unwrap()
        );
        assert_eq!(
            encode_identity(&Members(vec![(
                MemberKey::Unsigned(9_007_199_254_740_992),
                "first"
            )]))
            .unwrap(),
            br#"{"9007199254740992":"first"}"#
        );
    }

    #[test]
    fn named_duplicates_preserve_first_member_without_hiding_invalid_content() {
        struct Repeated<T>(T);
        impl<T: Serialize> Serialize for Repeated<T> {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeStruct;

                let mut fields = serializer.serialize_struct("Repeated", 2)?;
                fields.serialize_field("value", &true)?;
                fields.serialize_field("value", &self.0)?;
                fields.end()
            }
        }
        let repeated = Repeated(false);
        assert_eq!(encode_identity(&repeated).unwrap(), br#"{"value":true}"#);
        assert_eq!(
            encode_identity(&repeated).unwrap(),
            super::super::encode_record(&repeated).unwrap()
        );
        assert!(matches!(
            encode_identity(&Repeated(f64::NAN)),
            Err(RecordError::IdentityNumber(
                super::super::IdentityNumberError::NotANumber
            ))
        ));
        let raw = RawValue::from_string("1".to_owned()).unwrap();
        for error in [
            encode_identity(&raw).unwrap_err(),
            encode_identity(&Repeated(&raw)).unwrap_err(),
            encode_identity(&Some(Newtype([&raw]))).unwrap_err(),
        ] {
            assert!(matches!(error, RecordError::Encode(_)));
            assert!(error.source().unwrap().is::<serde_json::Error>());
        }
    }

    fn forms<T: Serialize + Copy>(value: T) -> Vec<Result<Vec<u8>, RecordError>> {
        vec![
            encode_identity(&value),
            encode_identity(&[value]),
            encode_identity(&(value, Some(value))),
            encode_identity(&TupleFields(value)),
            encode_identity(&NamedField { value }),
            encode_identity(&Newtype(value)),
            encode_identity(&Some(value)),
            encode_identity(&Variant::Newtype(value)),
            encode_identity(&Variant::Tuple(value, Some(value))),
            encode_identity(&Variant::Struct { value }),
            encode_identity(&std::collections::BTreeMap::from([("value", value)])),
            encode_identity(&SplitMap(value)),
        ]
    }

    #[test]
    fn typed_binary32_values_match_their_exact_binary64_promotions_in_every_form() {
        let value = 0.1_f32;
        for (identity, persisted) in [
            (
                encode_identity(&TupleFields(value)),
                super::super::encode_record(&TupleFields(value)),
            ),
            (
                encode_identity(&NamedField { value }),
                super::super::encode_record(&NamedField { value }),
            ),
            (
                encode_identity(&Variant::Newtype(value)),
                super::super::encode_record(&Variant::Newtype(value)),
            ),
            (
                encode_identity(&Variant::Tuple(value, Some(value))),
                super::super::encode_record(&Variant::Tuple(value, Some(value))),
            ),
            (
                encode_identity(&Variant::Struct { value }),
                super::super::encode_record(&Variant::Struct { value }),
            ),
            (
                encode_identity(&SplitMap(value)),
                super::super::encode_record(&SplitMap(value)),
            ),
        ] {
            assert_eq!(identity.unwrap(), persisted.unwrap());
        }
        for value in [
            0.1_f32,
            -0.1,
            0.0,
            -0.0,
            f32::from_bits(1),
            f32::MIN_POSITIVE,
            f32::MIN,
            f32::MAX,
        ] {
            for (binary32, binary64) in forms(value).into_iter().zip(forms(f64::from(value))) {
                assert_eq!(binary32.unwrap(), binary64.unwrap(), "{value:?}");
            }
            assert_eq!(
                encode_identity(&value).unwrap(),
                super::super::encode_record(&value).unwrap()
            );
            assert_eq!(
                encode_identity(&[value]).unwrap(),
                super::super::encode_record(&[value]).unwrap()
            );
        }
        for (binary32, binary64) in forms(0.1_f32).into_iter().zip(forms(0.1_f64)) {
            assert_ne!(binary32.unwrap(), binary64.unwrap());
        }
        for value in [
            0.1_f64,
            -0.0,
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            f64::MIN,
            f64::MAX,
        ] {
            assert_eq!(
                encode_identity(&[value]).unwrap(),
                super::super::encode_record(&[value]).unwrap()
            );
        }
    }

    #[test]
    fn every_nested_nonfinite_number_preserves_its_typed_refusal() {
        for (value, binary32, cause) in [
            (
                f64::NAN,
                f32::NAN,
                super::super::IdentityNumberError::NotANumber,
            ),
            (
                f64::INFINITY,
                f32::INFINITY,
                super::super::IdentityNumberError::PositiveInfinity,
            ),
            (
                f64::NEG_INFINITY,
                f32::NEG_INFINITY,
                super::super::IdentityNumberError::NegativeInfinity,
            ),
        ] {
            for encoded in forms(value).into_iter().chain(forms(binary32)) {
                let error = encoded.unwrap_err();
                assert!(matches!(error, RecordError::IdentityNumber(found) if found == cause));
                assert_eq!(
                    error
                        .source()
                        .unwrap()
                        .downcast_ref::<super::super::IdentityNumberError>(),
                    Some(&cause)
                );
            }
            for encoded in [
                encode_identity(&NumericKey(value)),
                encode_identity(&NumericKey(binary32)),
            ] {
                assert!(
                    matches!(encoded, Err(RecordError::IdentityNumber(found)) if found == cause)
                );
            }
        }
        assert_eq!(encode_identity(&None::<f64>).unwrap(), b"null");
        assert_eq!(super::super::encode_record(&[f64::NAN]).unwrap(), b"[null]");
    }

    #[test]
    fn capture_failures_preserve_the_library_source_and_human_readable_contract() {
        struct Failure;
        impl Serialize for Failure {
            fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("refused test configuration"))
            }
        }
        struct HumanReadable;
        impl Serialize for HumanReadable {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                if serializer.is_human_readable() {
                    Some(Newtype(0.1_f32)).serialize(serializer)
                } else {
                    serializer.serialize_unit()
                }
            }
        }
        let error = encode_identity(&Failure).unwrap_err();
        assert!(matches!(error, RecordError::Capture(_)));
        assert!(error.source().unwrap().is::<serde_content::Error>());
        assert_eq!(
            encode_identity(&HumanReadable).unwrap(),
            b"0.10000000149011612"
        );
    }

    proptest::proptest! {
        #[test]
        fn every_safe_integer_is_its_decimal_token(value in 0..=u64::try_from(MAX_SAFE_JSON_INTEGER).unwrap()) {
            let bytes = encode_identity(&value).unwrap();
            let decimal = value.to_string();
            proptest::prop_assert_eq!(bytes.as_slice(), decimal.as_bytes());
            proptest::prop_assert_eq!(serde_json::from_slice::<u64>(&bytes).unwrap(), value);
        }

        #[test]
        fn every_u64_beyond_the_safe_range_is_refused(value in 9_007_199_254_740_992_u64..=u64::MAX) {
            let refused = matches!(
                encode_identity(&value),
                Err(RecordError::UnsafeInteger { negative: false, .. })
            );
            proptest::prop_assert!(refused);
        }
    }

    #[test]
    fn safe_integer_tokens_keep_their_boundaries_and_string_distinction() {
        for value in [0_u64, 1, 9_007_199_254_740_991] {
            assert_eq!(
                encode_identity(&value).unwrap(),
                value.to_string().as_bytes()
            );
            assert_ne!(
                encode_identity(&value).unwrap(),
                encode_identity(&value.to_string()).unwrap()
            );
        }
        for value in [-9_007_199_254_740_991_i64, -1, 0, 1, 9_007_199_254_740_991] {
            assert_eq!(
                encode_identity(&value).unwrap(),
                value.to_string().as_bytes()
            );
        }
    }

    #[test]
    fn sixty_four_bit_integers_beyond_the_safe_range_are_refused_and_128_bit_are_text() {
        for value in [9_007_199_254_740_992_u64, 9_007_199_254_740_993, u64::MAX] {
            assert!(matches!(
                encode_identity(&value),
                Err(RecordError::UnsafeInteger {
                    negative: false,
                    ..
                })
            ));
            assert!(matches!(
                super::super::encode_record(&value),
                Err(RecordError::UnsafeInteger {
                    negative: false,
                    ..
                })
            ));
        }
        assert!(matches!(
            encode_identity(&i64::MIN),
            Err(RecordError::UnsafeInteger { negative: true, .. })
        ));
        assert_eq!(
            encode_identity(&u128::MAX).unwrap(),
            br#""340282366920938463463374607431768211455""#
        );
        assert_eq!(
            encode_identity(&i128::MIN).unwrap(),
            br#""-170141183460469231731687303715884105728""#
        );
    }

    #[test]
    fn nested_member_order_and_floats_match_persisted_canonical_rules() {
        let value = serde_json::json!({"z": [1.0, -0.0, 1e30], "\u{e000}": 1, "\u{10000}": 2});
        assert_eq!(
            encode_identity(&value).unwrap(),
            super::super::encode_record(&value).unwrap()
        );
        let reversed = [("z", 2_u64), ("a", 1)]
            .into_iter()
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(encode_identity(&reversed).unwrap(), br#"{"a":1,"z":2}"#);
        let nested = serde_json::json!({"z": [{"b": u64::MAX, "a": ["x", "y"]}]});
        let ordered = serde_json::json!({"z": [{"a": ["x", "y"], "b": u64::MAX}]});
        assert_eq!(
            encode_identity(&nested).unwrap(),
            encode_identity(&ordered).unwrap()
        );
        let swapped = serde_json::json!({"z": [{"a": ["y", "x"], "b": u64::MAX}]});
        assert_ne!(
            encode_identity(&nested).unwrap(),
            encode_identity(&swapped).unwrap()
        );
        assert!(encode_identity(&f64::NAN).is_err());
        assert!(encode_identity(&f64::INFINITY).is_err());
    }

    #[test]
    fn persisted_numeric_records_refuse_the_first_integer_beyond_the_safe_range() {
        let lower = 9_007_199_254_740_992_u64;
        assert!(matches!(
            super::super::encode_record(&lower),
            Err(RecordError::UnsafeInteger {
                negative: false,
                magnitude,
            }) if magnitude.get() == u128::from(lower)
        ));
        assert!(matches!(
            encode_identity(&lower),
            Err(RecordError::UnsafeInteger { .. })
        ));
    }
}
