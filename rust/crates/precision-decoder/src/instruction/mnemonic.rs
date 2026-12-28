use std::fmt;

use super::constants::MAX_MNEMONIC_BYTES;
use super::error::MnemonicError;

/// The mnemonic of an instruction in a spelling every decoder shares: lowercase ASCII letters, digits and
/// underscores.
///
/// Two decoders name the same operation differently at times, `jne` and `jnz` for instance. The mnemonic holds the
/// name the decoder gives; the comparison of two decoders is what knows which spellings stand for one operation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Mnemonic(String);

impl Mnemonic {
    /// The mnemonic spelled by `text`, folded to lowercase.
    ///
    /// # Errors
    ///
    /// [`MnemonicError`] for an empty text, a text over the limit and a text with a character other than a letter,
    /// a digit or an underscore.
    pub fn new(text: &str) -> Result<Self, MnemonicError> {
        if text.is_empty() {
            return Err(MnemonicError::Empty);
        }
        if text.len() > MAX_MNEMONIC_BYTES {
            return Err(MnemonicError::TooLong {
                length: text.len(),
                max: MAX_MNEMONIC_BYTES,
            });
        }
        if let Some(character) = text
            .chars()
            .find(|character| !character.is_ascii_alphanumeric() && *character != '_')
        {
            return Err(MnemonicError::ForbiddenCharacter { character });
        }
        Ok(Self(text.to_ascii_lowercase()))
    }

    /// The mnemonic as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Mnemonic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_MNEMONIC_BYTES, Mnemonic, MnemonicError};

    #[test]
    fn a_mnemonic_is_folded_to_lowercase() {
        assert_eq!(Mnemonic::new("MovZX").unwrap().as_str(), "movzx");
    }

    #[test]
    fn digits_and_underscores_belong_to_a_mnemonic() {
        assert_eq!(Mnemonic::new("int3").unwrap().as_str(), "int3");
        assert_eq!(Mnemonic::new("invalid_op").unwrap().as_str(), "invalid_op");
    }

    #[test]
    fn an_empty_text_is_refused() {
        assert_eq!(Mnemonic::new(""), Err(MnemonicError::Empty));
    }

    #[test]
    fn a_text_over_the_limit_is_refused_with_both_lengths() {
        let text = "a".repeat(MAX_MNEMONIC_BYTES + 1);
        assert_eq!(
            Mnemonic::new(&text),
            Err(MnemonicError::TooLong {
                length: MAX_MNEMONIC_BYTES + 1,
                max: MAX_MNEMONIC_BYTES
            })
        );
    }

    #[test]
    fn a_text_at_the_limit_is_accepted() {
        assert!(Mnemonic::new(&"a".repeat(MAX_MNEMONIC_BYTES)).is_ok());
    }

    #[test]
    fn a_space_or_a_non_ascii_letter_is_refused_naming_it() {
        assert_eq!(
            Mnemonic::new("rep movs"),
            Err(MnemonicError::ForbiddenCharacter { character: ' ' })
        );
        assert_eq!(
            Mnemonic::new("m\u{f6}v"),
            Err(MnemonicError::ForbiddenCharacter {
                character: '\u{f6}'
            })
        );
    }
}
