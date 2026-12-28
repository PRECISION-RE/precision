use crate::codec::EmissionError;

use super::constants::{
    CONTROL_CHARACTER_LIMIT, ESCAPED_BACKSLASH, ESCAPED_BACKSPACE, ESCAPED_CARRIAGE_RETURN,
    ESCAPED_FORM_FEED, ESCAPED_LINE_FEED, ESCAPED_QUOTE, ESCAPED_TAB, HEX_DIGIT_BITS,
    HEX_DIGIT_MASK, HEX_DIGITS, HEX_ESCAPE_DIGITS, MAX_UTF8_BYTES, QUOTE, UNICODE_ESCAPE_PREFIX,
};
use super::emitter::Emitter;

impl Emitter<'_, '_> {
    /// Writes a JSON string whose body `body` produces between the quotes.
    pub(super) fn quoted(
        &mut self,
        body: impl FnOnce(&mut Self) -> Result<(), EmissionError>,
    ) -> Result<(), EmissionError> {
        self.write(QUOTE)?;
        body(self)?;
        self.write(QUOTE)
    }

    /// Writes one character of a JSON string body, escaped as RFC 8785 requires.
    pub(super) fn character(&mut self, character: char) -> Result<(), EmissionError> {
        self.checkpoint()?;
        write_canonical_json_character(character, |bytes| self.write(bytes))
    }
}

/// Writes one canonical JSON string character inside its surrounding quotes.
/// The caller owns the checkpoint and the fixed character scratch.
///
/// # Errors
/// The writer's first refusal.
pub fn write_canonical_json_character<E>(
    character: char,
    mut write: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<(), E> {
    let short = match character {
        '"' => Some(ESCAPED_QUOTE),
        '\\' => Some(ESCAPED_BACKSLASH),
        '\u{8}' => Some(ESCAPED_BACKSPACE),
        '\u{c}' => Some(ESCAPED_FORM_FEED),
        '\n' => Some(ESCAPED_LINE_FEED),
        '\r' => Some(ESCAPED_CARRIAGE_RETURN),
        '\t' => Some(ESCAPED_TAB),
        _ => None,
    };
    if let Some(spelling) = short {
        return write(spelling);
    }
    if u32::from(character) < CONTROL_CHARACTER_LIMIT {
        let mut digits = [0_u8; HEX_ESCAPE_DIGITS];
        let code = u32::from(character);
        for (index, digit) in digits.iter_mut().enumerate() {
            let shift = (HEX_ESCAPE_DIGITS - index - 1) * HEX_DIGIT_BITS;
            #[expect(
                clippy::indexing_slicing,
                reason = "the mask keeps the index within the digit table"
            )]
            {
                *digit = HEX_DIGITS[((code >> shift) & HEX_DIGIT_MASK) as usize];
            }
        }
        write(UNICODE_ESCAPE_PREFIX)?;
        return write(&digits);
    }
    let mut buffer = [0_u8; MAX_UTF8_BYTES];
    write(character.encode_utf8(&mut buffer).as_bytes())
}
