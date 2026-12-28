use std::fmt;

use serde::{Deserialize, Serialize};

use super::constants::MAX_INSTRUCTION_LENGTH;
use super::instruction_length_error::InstructionLengthError;

/// Length of an instruction in bytes, from one to the longest an x86 instruction can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct InstructionLength(u8);

impl TryFrom<u8> for InstructionLength {
    type Error = InstructionLengthError;

    fn try_from(bytes: u8) -> Result<Self, Self::Error> {
        Self::new(bytes).ok_or(InstructionLengthError { bytes })
    }
}

impl From<InstructionLength> for u8 {
    fn from(length: InstructionLength) -> Self {
        length.0
    }
}

impl InstructionLength {
    /// The length `bytes`, `None` for zero or more than fifteen.
    #[must_use]
    pub const fn new(bytes: u8) -> Option<Self> {
        if bytes == 0 || bytes > MAX_INSTRUCTION_LENGTH {
            None
        } else {
            Some(Self(bytes))
        }
    }

    /// The length in bytes.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The longest length.
    #[must_use]
    pub const fn longest() -> Self {
        Self(MAX_INSTRUCTION_LENGTH)
    }
}

impl fmt::Display for InstructionLength {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::InstructionLength;

    #[test]
    fn a_deserialized_length_is_checked_like_a_constructed_one() {
        assert!(serde_json::from_str::<InstructionLength>("0").is_err());
        assert!(serde_json::from_str::<InstructionLength>("16").is_err());
        let length: InstructionLength = serde_json::from_str("15").unwrap();
        assert_eq!(length, InstructionLength::longest());
    }

    #[test]
    fn zero_and_sixteen_are_not_lengths() {
        assert_eq!(InstructionLength::new(0), None);
        assert_eq!(InstructionLength::new(16), None);
    }

    #[test]
    fn one_to_fifteen_are_lengths() {
        for bytes in 1..=15 {
            assert_eq!(
                InstructionLength::new(bytes).map(InstructionLength::get),
                Some(bytes)
            );
        }
        assert_eq!(InstructionLength::longest().get(), 15);
    }
}
