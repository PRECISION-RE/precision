use precision_decimal_integer::{MAX_SAFE_JSON_INTEGER, MIN_SAFE_JSON_INTEGER, with_decimal_text};
use serde::Serialize;

use super::constants::MINUS;
use super::emitter::Emitter;
use crate::codec::EmissionError;

impl Emitter<'_, '_> {
    /// Writes an integer of at most 64 bits, refusing a value outside the safe JSON number range.
    pub(super) fn integer(&mut self, negative: bool, magnitude: u64) -> Result<(), EmissionError> {
        let limit = if negative {
            MIN_SAFE_JSON_INTEGER.unsigned_abs()
        } else {
            MAX_SAFE_JSON_INTEGER.unsigned_abs()
        };
        if u128::from(magnitude) > limit {
            return Err(EmissionError::UnsafeInteger {
                negative,
                magnitude,
            });
        }
        if negative {
            self.write(MINUS)?;
        }
        with_decimal_text(magnitude, |digits| self.write(digits.as_bytes()))
    }

    /// Writes the canonical number spelling of the exact binary64 widening.
    pub(super) fn float32(&mut self, value: f32) -> Result<(), EmissionError> {
        self.float64(f64::from(value))
    }

    /// Writes a finite binary64 value in its canonical number spelling.
    pub(super) fn float64(&mut self, value: f64) -> Result<(), EmissionError> {
        if !value.is_finite() {
            return Err(EmissionError::NonFiniteNumber);
        }
        canonical_number(self, &value)
    }
}

fn canonical_number<T: Serialize>(
    emitter: &mut Emitter<'_, '_>,
    value: &T,
) -> Result<(), EmissionError> {
    match serde_json_canonicalizer::to_string(value) {
        Ok(text) => emitter.write(text.as_bytes()),
        Err(_) => Err(EmissionError::NumberEncoding),
    }
}
