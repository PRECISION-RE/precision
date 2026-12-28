use precision_binary_model::VirtualAddress;
use precision_decoder::OperandKind;
use precision_pass_host::PassBudget;

use super::DocumentError;
use super::constants::{
    BYTE_HEX_DIGITS, HEX_PREFIX, INVALID_BYTE_MNEMONIC, MNEMONIC_SEPARATOR, OPERAND_SEPARATOR,
};
use super::line_builder::LineBuilder;
use crate::sweep::SweepEntry;
use crate::tokens::{SemanticToken, TokenError, TokenType, encode_relative};

/// One sweep entry as a line of its own: its bytes, its text and the semantic tokens of the text.
///
/// The text is the mnemonic, a space and the operands separated by a comma and a space, without the address.
/// A byte that starts no instruction reads `db 0xNN`.
/// A line of a disassembly document is the address, two spaces and this text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionLine {
    address: VirtualAddress,
    bytes: Vec<u8>,
    text: String,
    tokens: Vec<SemanticToken>,
}

impl InstructionLine {
    /// The line of `entry`, whose encoded bytes start `bytes`, charged to `budget`.
    ///
    /// # Errors
    ///
    /// Resource exhaustion, a spent deadline or an unrepresentable column.
    pub fn new(
        entry: &SweepEntry,
        bytes: &[u8],
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, DocumentError> {
        let length = usize::from(entry.length()).min(bytes.len());
        budget.charge_payload(length)?;
        let bytes = bytes.iter().take(length).copied().collect();
        let mut tokens = Vec::new();
        let mut line = LineBuilder::builder()
            .line(0)
            .tokens(&mut tokens)
            .budget(budget)
            .build();
        append_entry(&mut line, entry)?;
        let text = line.finish();
        Ok(Self {
            address: entry.address(),
            bytes,
            text,
            tokens,
        })
    }

    /// Address of the first byte.
    #[must_use]
    pub const fn address(&self) -> VirtualAddress {
        self.address
    }

    /// The encoded bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The text, without the address.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The tokens of the text at their columns, on line zero.
    #[must_use]
    pub fn tokens(&self) -> &[SemanticToken] {
        &self.tokens
    }

    /// The tokens in the relative encoding of LSP 3.18, the text being the only line.
    ///
    /// # Errors
    ///
    /// [`TokenError`] for tokens out of order, which a line never holds.
    pub fn relative_tokens(&self) -> Result<Vec<u32>, TokenError> {
        encode_relative(&self.tokens)
    }
}

/// Appends the mnemonic and the operands of `entry`, or the value of its invalid byte, to `line`.
pub(super) fn append_entry(
    line: &mut LineBuilder<'_, '_>,
    entry: &SweepEntry,
) -> Result<(), DocumentError> {
    match entry {
        SweepEntry::Instruction { instruction, .. } => {
            line.token(TokenType::Mnemonic, instruction.mnemonic().as_str())?;
            for (index, operand) in instruction.operands().iter().enumerate() {
                line.plain(if index == 0 {
                    MNEMONIC_SEPARATOR
                } else {
                    OPERAND_SEPARATOR
                })?;
                line.token(operand_token_type(operand.kind()), operand.text())?;
            }
        }
        SweepEntry::Invalid { byte, .. } => {
            line.admit(
                INVALID_BYTE_MNEMONIC.len()
                    + MNEMONIC_SEPARATOR.len()
                    + HEX_PREFIX.len()
                    + BYTE_HEX_DIGITS,
            )?;
            let text = format!(
                "{INVALID_BYTE_MNEMONIC}{MNEMONIC_SEPARATOR}{HEX_PREFIX}{byte:0BYTE_HEX_DIGITS$x}"
            );
            line.token(TokenType::Invalid, &text)?;
        }
    }
    Ok(())
}

const fn operand_token_type(kind: OperandKind) -> TokenType {
    match kind {
        OperandKind::Register => TokenType::Register,
        OperandKind::Immediate => TokenType::Immediate,
        OperandKind::Memory => TokenType::Memory,
        OperandKind::BranchTarget => TokenType::BranchTarget,
    }
}
