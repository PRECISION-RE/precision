use super::constants::{BYTE_LETTER, DOUBLE_WORD_LETTER, WORD_LETTER};
use super::encoding::Encoding;

/// The operand a size letter stands for.
#[derive(Clone, Copy)]
pub(super) enum SizedOperand {
    /// A byte, whatever the prefixes: the letter is `b`.
    Byte,
    /// The mode's 32-bit operand size uses `d`; the 16-bit override uses `w`.
    OperandSize,
}

impl SizedOperand {
    /// The one size letter the manual gives this operand under the prefixes of `encoding`.
    pub(super) fn letter(self, encoding: &Encoding<'_>) -> &'static str {
        match self {
            Self::Byte => BYTE_LETTER,
            Self::OperandSize if encoding.operand_size_override() => WORD_LETTER,
            Self::OperandSize => DOUBLE_WORD_LETTER,
        }
    }
}
