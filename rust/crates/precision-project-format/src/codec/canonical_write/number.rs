use std::fmt::Display;

use precision_decimal_integer::{MAX_SAFE_JSON_INTEGER, MIN_SAFE_JSON_INTEGER, with_decimal_text};

use super::canonical_sink::CanonicalSink;
use super::error::Refusal;
use super::standing::Standing;
use super::writer::{GenericIntegers, Writer};
use crate::codec::RecordError;

impl<S: CanonicalSink> Writer<'_, S> {
    /// Writes an integer of at most 64 bits, refusing a value outside the safe JSON number range.
    pub(super) fn integer(&mut self, negative: bool, magnitude: u64) -> Result<(), Refusal> {
        let limit = if negative {
            MIN_SAFE_JSON_INTEGER.unsigned_abs()
        } else {
            MAX_SAFE_JSON_INTEGER.unsigned_abs()
        };
        if u128::from(magnitude) > limit {
            return Err(Refusal::from(RecordError::UnsafeInteger {
                negative,
                magnitude: u128::from(magnitude).into(),
            }));
        }
        if negative {
            self.bytes(b"-");
        }
        with_decimal_text(magnitude, |digits| self.bytes(digits.as_bytes()));
        Ok(())
    }

    /// Writes a 128-bit integer as its decimal string.
    pub(super) fn decimal_string(&mut self, value: impl Display) {
        self.text(&value.to_string());
    }

    /// Writes a number in its canonical spelling.
    pub(super) fn float(&mut self, value: f64, standing: Standing) -> Result<(), Refusal> {
        if !value.is_finite() && standing == Standing::Within {
            self.bytes(b"null");
            return Ok(());
        }
        let text = serde_json_canonicalizer::to_string(&value).map_err(RecordError::Encode)?;
        self.bytes(text.as_bytes());
        Ok(())
    }

    /// Writes the number a `serde_json` number carries as text, in its canonical spelling.
    pub(super) fn number_text(&mut self, text: &str) -> Result<(), Refusal> {
        let value: f64 = text.parse().map_err(|_| {
            RecordError::Encode(serde_json::Error::io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the text of a number is not a number",
            )))
        })?;
        if self.generic_integers == GenericIntegers::Refused {
            refuse_unsafe_spelling(text)?;
        }
        self.float(value, Standing::Alone)
    }
}

/// Refuses the text of an integer beyond the safe range, which a canonical number would round.
fn refuse_unsafe_spelling(text: &str) -> Result<(), Refusal> {
    if text.contains(['.', 'e', 'E']) {
        return Ok(());
    }
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text),
    };
    let limit = if negative {
        MIN_SAFE_JSON_INTEGER.unsigned_abs()
    } else {
        MAX_SAFE_JSON_INTEGER.unsigned_abs()
    };
    match digits.parse::<u128>() {
        Ok(magnitude) if magnitude <= limit => Ok(()),
        Ok(magnitude) => Err(RecordError::UnsafeInteger {
            negative,
            magnitude: magnitude.into(),
        }
        .into()),
        Err(_) => Err(
            RecordError::Encode(serde_json::Error::io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "an integer is beyond the safe JSON number range",
            )))
            .into(),
        ),
    }
}
