use bon::Builder;

use super::InstructionLength;
use super::TypedInstruction;
use super::control_flow::ControlFlow;
use super::mnemonic::Mnemonic;
use super::operand::Operand;

/// An instruction a decoder read: its length, its mnemonic and its operands in the order a listing shows them.
///
/// Built with [`DecodedInstruction::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct DecodedInstruction {
    typed: TypedInstruction,
    mnemonic: Mnemonic,
    operands: Vec<Operand>,
    #[builder(default)]
    address_operands: Vec<super::address_operand::AddressOperand>,
}

impl DecodedInstruction {
    /// Shared semantic record, independent of the formatted listing.
    #[must_use]
    pub const fn typed(&self) -> &TypedInstruction {
        &self.typed
    }

    /// Consume the listing and retain its semantic record.
    #[must_use]
    pub fn into_typed(self) -> TypedInstruction {
        self.typed
    }

    /// Typed indexed-dispatch evidence, absent for unsupported instruction forms.
    #[must_use]
    pub const fn switch_instruction(&self) -> Option<super::SwitchInstruction> {
        self.typed.switch_instruction()
    }

    /// Width of a near indirect memory destination, absent when not supplied.
    #[must_use]
    pub const fn indirect_pointer_width(&self) -> Option<super::PointerWidth> {
        self.typed.indirect_pointer_width()
    }

    /// Encoded address candidates, without inferred indirect destinations.
    #[must_use]
    pub fn address_operands(&self) -> &[super::address_operand::AddressOperand] {
        &self.address_operands
    }

    /// Typed control flow, absent when the decoder supplies presentation only.
    #[must_use]
    pub const fn control_flow(&self) -> Option<ControlFlow> {
        self.typed.control_flow()
    }

    /// Length of the instruction in bytes.
    #[must_use]
    pub const fn length(&self) -> InstructionLength {
        self.typed.length()
    }

    /// Mnemonic of the instruction.
    #[must_use]
    pub const fn mnemonic(&self) -> &Mnemonic {
        &self.mnemonic
    }

    /// The operands, in the order of the listing.
    #[must_use]
    pub fn operands(&self) -> &[Operand] {
        &self.operands
    }
}
