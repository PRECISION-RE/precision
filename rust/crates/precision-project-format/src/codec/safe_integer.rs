use std::borrow::Cow;

use precision_decimal_integer::{MAX_SAFE_JSON_INTEGER, MIN_SAFE_JSON_INTEGER};
use serde_content::{Number, Value};

use super::{RecordError, content_walk::visit_values};

#[cfg(test)]
mod wire_integer_kind;

/// Writes 128-bit integers as decimal strings.
///
/// Refuses a 64-bit integer beyond the safe range: a 64-bit field takes the decimal string adapter.
pub(super) fn refuse_unsafe_integers(value: &mut Value<'_>) -> Result<(), RecordError> {
    visit_values(value, &mut refuse_in_value)
}

fn refuse_in_value(value: &mut Value<'_>) -> Result<(), RecordError> {
    let Value::Number(number) = value else {
        return Ok(());
    };
    let (negative, magnitude) = match *number {
        Number::I64(integer) => (integer < 0, u128::from(integer.unsigned_abs())),
        Number::U64(integer) => (false, u128::from(integer)),
        Number::I128(integer) => {
            *value = Value::String(Cow::Owned(integer.to_string()));
            return Ok(());
        }
        Number::U128(integer) => {
            *value = Value::String(Cow::Owned(integer.to_string()));
            return Ok(());
        }
        _ => return Ok(()),
    };
    let safe = if negative {
        magnitude <= MIN_SAFE_JSON_INTEGER.unsigned_abs()
    } else {
        magnitude <= MAX_SAFE_JSON_INTEGER.unsigned_abs()
    };
    if safe {
        Ok(())
    } else {
        Err(RecordError::UnsafeInteger {
            negative,
            magnitude: magnitude.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use precision_decimal_integer::decimal_string;
    use serde::{Deserialize, Serialize};

    use crate::codec::{RecordError, decode_record, encode_record};

    const LARGEST_SAFE: u64 = 9_007_199_254_740_991;
    const SMALLEST_UNSAFE: u64 = 9_007_199_254_740_992;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct RawNumber {
        value: u64,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct RawSigned {
        value: i64,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct DecimalNumber {
        #[serde(with = "decimal_string")]
        value: u64,
    }

    #[test]
    fn the_largest_safe_integer_is_written_as_a_json_number() {
        assert_eq!(
            encode_record(&RawNumber {
                value: LARGEST_SAFE
            })
            .unwrap(),
            br#"{"value":9007199254740991}"#
        );
    }

    #[test]
    fn an_integer_at_two_to_the_53_or_beyond_is_refused_as_a_json_number() {
        for value in [SMALLEST_UNSAFE, SMALLEST_UNSAFE + 1, u64::MAX] {
            assert!(matches!(
                encode_record(&RawNumber { value }),
                Err(RecordError::UnsafeInteger {
                    negative: false,
                    magnitude,
                }) if magnitude.get() == u128::from(value)
            ));
        }
    }

    #[test]
    fn a_negative_integer_is_refused_beyond_the_safe_range_on_either_side() {
        assert!(
            encode_record(&RawSigned {
                value: -9_007_199_254_740_991
            })
            .is_ok()
        );
        for value in [-9_007_199_254_740_992, i64::MIN] {
            assert!(matches!(
                encode_record(&RawSigned { value }),
                Err(RecordError::UnsafeInteger { negative: true, .. })
            ));
        }
    }

    #[test]
    fn a_decimal_string_integer_round_trips_beyond_the_safe_range() {
        for value in [SMALLEST_UNSAFE, SMALLEST_UNSAFE + 1, u64::MAX] {
            let record = DecimalNumber { value };
            let bytes = encode_record(&record).unwrap();
            assert_eq!(bytes, format!(r#"{{"value":"{value}"}}"#).as_bytes());
            assert_eq!(decode_record::<DecimalNumber>(&bytes).unwrap(), record);
        }
    }

    #[test]
    fn a_raw_number_beyond_the_safe_range_in_a_file_is_refused_on_read() {
        let bytes = format!(r#"{{"value":{SMALLEST_UNSAFE}}}"#);
        assert!(decode_record::<RawNumber>(bytes.as_bytes()).is_err());
    }

    #[derive(Debug, PartialEq, Serialize)]
    struct RawWide {
        unsigned: u128,
        signed: i128,
    }

    #[test]
    fn a_128_bit_integer_is_written_as_its_decimal_string_at_both_ends_of_its_range() {
        let record = RawWide {
            unsigned: u128::MAX,
            signed: i128::MIN,
        };
        assert_eq!(
            encode_record(&record).unwrap(),
            br#"{"signed":"-170141183460469231731687303715884105728","unsigned":"340282366920938463463374607431768211455"}"#
        );
    }
}
