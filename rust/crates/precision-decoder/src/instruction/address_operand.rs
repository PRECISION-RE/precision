use bon::Builder;
use precision_binary_model::VirtualAddress;

/// An encoded address candidate; its use as a program reference requires image evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct AddressOperand {
    address: VirtualAddress,
    kind: super::address_operand_kind::AddressOperandKind,
}

impl AddressOperand {
    /// Encoded value in the runtime address space.
    #[must_use]
    pub const fn address(self) -> VirtualAddress {
        self.address
    }

    /// Whether the value is a memory address or an immediate candidate.
    #[must_use]
    pub const fn kind(self) -> super::address_operand_kind::AddressOperandKind {
        self.kind
    }
}
