//! Explicit reader of an integer written by a previous representation as a JSON number.
//!
//! Only the migration readers of values written before the decimal string form use this adapter.

use std::fmt::Display;
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::decimal_string::parse_canonical;

/// Reads a canonical decimal string or a JSON number token of a canonical integer.
///
/// A number token is read from its exact text, so a value beyond 2^53 keeps its digits.
///
/// # Errors
///
/// The deserializer's error, or the refusal of a value that is not the canonical decimal form of the type.
pub fn deserialize<'de, T: FromStr + Display, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    let token = Value::deserialize(deserializer)?;
    let text = match token {
        Value::String(text) => text,
        other => other.to_string(),
    };
    parse_canonical(&text).map_err(D::Error::custom)
}

#[cfg(test)]
mod tests {
    use super::deserialize;

    #[derive(Debug, PartialEq, serde::Deserialize)]
    struct Field {
        #[serde(deserialize_with = "deserialize")]
        value: u64,
    }

    #[test]
    fn a_json_number_token_is_read_exactly_beyond_the_safe_range() {
        for value in [9_007_199_254_740_992_u64, u64::MAX] {
            let text = format!(r#"{{"value":{value}}}"#);
            assert_eq!(
                serde_json::from_str::<Field>(&text).unwrap(),
                Field { value }
            );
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
    fn a_number_token_that_is_not_an_exact_canonical_integer_is_refused() {
        for text in [
            r#"{"value":1.0}"#,
            r#"{"value":1e3}"#,
            r#"{"value":-1}"#,
            r#"{"value":18446744073709551616}"#,
            r#"{"value":"007"}"#,
        ] {
            assert!(serde_json::from_str::<Field>(text).is_err(), "{text}");
        }
    }
}
