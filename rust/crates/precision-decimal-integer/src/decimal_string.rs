//! Serde adapter writing an integer as its canonical decimal string.
//!
//! Display-normalized text preserves signedness and byte-identical serialization.

use std::borrow::Cow;
use std::fmt::Display;
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serializer};

use crate::DecimalStringError;

/// Characters of an offending text kept in an error message.
const MAX_ECHOED_TEXT_CHARS: usize = 32;

fn echoed(text: &str) -> String {
    text.chars().take(MAX_ECHOED_TEXT_CHARS).collect()
}

/// Parses the canonical decimal form of `T`: the text written by its `Display` form.
pub(crate) fn parse_canonical<T: FromStr + Display>(text: &str) -> Result<T, DecimalStringError> {
    let value: T = text
        .parse()
        .map_err(|_| DecimalStringError::NotADecimalNumber { text: echoed(text) })?;
    if text != value.to_string() {
        return Err(DecimalStringError::NotCanonical { text: echoed(text) });
    }
    Ok(value)
}

/// Writes the integer as its decimal string.
///
/// # Errors
///
/// The serializer's own error.
pub fn serialize<T: Display, S: Serializer>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

/// Reads a canonical decimal string; a JSON number token is refused.
///
/// # Errors
///
/// The deserializer's error, or the refusal of text that is not the canonical decimal form of the type.
pub fn deserialize<'de, T: FromStr + Display, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    let text = Cow::<str>::deserialize(deserializer)?;
    parse_canonical(&text).map_err(D::Error::custom)
}

#[cfg(test)]
mod tests {
    use super::{DecimalStringError, MAX_ECHOED_TEXT_CHARS, parse_canonical};

    #[derive(Debug, PartialEq, serde::Deserialize)]
    struct Field {
        #[serde(deserialize_with = "super::deserialize")]
        value: u64,
    }

    #[test]
    fn a_json_number_token_is_refused_by_the_strict_reader() {
        for text in [r#"{"value":1}"#, r#"{"value":9007199254740992}"#] {
            assert!(serde_json::from_str::<Field>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_canonical_json_string_is_read() {
        assert_eq!(
            serde_json::from_str::<Field>(r#"{"value":"18446744073709551615"}"#).unwrap(),
            Field { value: u64::MAX }
        );
    }

    #[test]
    fn the_canonical_form_of_the_largest_value_parses() {
        assert_eq!(parse_canonical::<u64>("18446744073709551615"), Ok(u64::MAX));
    }

    #[test]
    fn zero_is_canonical() {
        assert_eq!(parse_canonical::<u64>("0"), Ok(0));
    }

    #[test]
    fn a_leading_zero_is_refused() {
        assert_eq!(
            parse_canonical::<u64>("007"),
            Err(DecimalStringError::NotCanonical {
                text: "007".to_owned()
            })
        );
    }

    #[test]
    fn a_plus_sign_is_refused() {
        assert_eq!(
            parse_canonical::<u64>("+7"),
            Err(DecimalStringError::NotCanonical {
                text: "+7".to_owned()
            })
        );
    }

    #[test]
    fn a_value_beyond_64_bits_is_refused() {
        assert_eq!(
            parse_canonical::<u64>("18446744073709551616"),
            Err(DecimalStringError::NotADecimalNumber {
                text: "18446744073709551616".to_owned()
            })
        );
    }

    #[test]
    fn a_hexadecimal_text_is_refused() {
        assert!(matches!(
            parse_canonical::<u64>("0x10"),
            Err(DecimalStringError::NotADecimalNumber { .. })
        ));
    }

    #[test]
    fn an_over_long_text_is_echoed_truncated() {
        let long_text = "9".repeat(1000);
        let Err(DecimalStringError::NotADecimalNumber { text }) =
            parse_canonical::<u64>(&long_text)
        else {
            panic!("an over-long number must be refused as not fitting 64 bits");
        };
        assert_eq!(text.chars().count(), MAX_ECHOED_TEXT_CHARS);
    }

    #[test]
    fn signed_decimals_preserve_boundaries_and_refuse_noncanonical_text() {
        for value in [i64::MIN, -1, 0, 1, i64::MAX] {
            assert_eq!(parse_canonical::<i64>(&value.to_string()), Ok(value));
        }
        for text in ["-0", "+1", "01", "-01", "9223372036854775808"] {
            assert!(parse_canonical::<i64>(text).is_err());
        }
    }
}
