use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Rejection of a text value for a kind of bounded text.
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum TextValueError {
    /// The value is empty.
    #[error("the {label} must not be empty")]
    Empty {
        /// Name of the value the text was meant for.
        label: Cow<'static, str>,
    },
    /// The value is longer than its kind allows.
    #[error("the {label} is {actual_bytes} bytes long, the limit is {max_bytes} bytes")]
    TooLong {
        /// Name of the value the text was meant for.
        label: Cow<'static, str>,
        /// Longest length the kind allows, in bytes.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        max_bytes: usize,
        /// Length of the value, in bytes.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        actual_bytes: usize,
    },
    /// The value holds a control character its layout does not allow.
    #[error("the {label} must not hold a control character")]
    ControlCharacter {
        /// Name of the value the text was meant for.
        label: Cow<'static, str>,
    },
    /// The value starts or ends with whitespace.
    #[error("the {label} must not start or end with whitespace")]
    SurroundingWhitespace {
        /// Name of the value the text was meant for.
        label: Cow<'static, str>,
    },
}

#[cfg(test)]
mod tests {
    use super::TextValueError;

    #[test]
    fn every_text_refusal_owns_its_label_after_deserialization() {
        let label = "évidence";
        for failure in [
            TextValueError::Empty {
                label: label.into(),
            },
            TextValueError::TooLong {
                label: label.into(),
                max_bytes: 8,
                actual_bytes: 9,
            },
            TextValueError::ControlCharacter {
                label: label.into(),
            },
            TextValueError::SurroundingWhitespace {
                label: label.into(),
            },
        ] {
            let encoded = serde_json::to_vec(&failure).unwrap();
            let restored: TextValueError = serde_json::from_slice(&encoded).unwrap();
            drop(encoded);
            assert_eq!(restored, failure);
            assert_eq!(restored.to_string(), failure.to_string());
        }
    }

    #[test]
    fn text_refusal_fields_are_checked_by_the_codec() {
        for encoded in [
            serde_json::json!({"Empty": {"label": "kind", "extra": 1}}),
            serde_json::json!({"TooLong": {"label": "kind", "max_bytes": -1, "actual_bytes": 9}}),
            serde_json::json!({"TooLong": {"label": "kind", "actual_bytes": 9}}),
        ] {
            assert!(serde_json::from_value::<TextValueError>(encoded).is_err());
        }
    }
}
