use super::sized_operand::SizedOperand;

/// An instruction whose mnemonic one decoder spells with a size letter and the other without.
pub(super) struct SizedForm {
    /// The one-byte opcode.
    pub(super) opcode: u8,
    /// The generic mnemonic.
    pub(super) base: &'static str,
    /// The operand the size letter of the other spelling stands for.
    pub(super) operand: SizedOperand,
}
