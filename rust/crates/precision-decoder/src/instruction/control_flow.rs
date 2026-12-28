use precision_binary_model::VirtualAddress;

/// Architectural transfer of control, independent of disassembly spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlFlow {
    /// Execution continues at the following instruction.
    Next,
    /// A near call with an encoded destination.
    DirectCall(VirtualAddress),
    /// A call through a register or memory; an absolute pointer slot may be known.
    IndirectCall(Option<VirtualAddress>),
    /// An unconditional near branch.
    DirectJump(VirtualAddress),
    /// A branch through a register or memory; an absolute pointer slot may be known.
    IndirectJump(Option<VirtualAddress>),
    /// A conditional near branch, including counted loops.
    ConditionalBranch(VirtualAddress),
    /// A return through the stack or privileged return state.
    Return,
    /// A software interrupt or system transition with unknown continuation.
    Interrupt,
    /// An instruction that raises an architectural exception.
    Exception,
    /// A segmented transfer whose linear destination needs segment state.
    FarTransfer,
}

impl ControlFlow {
    /// Encoded near destination, absent for unresolved transfers.
    #[must_use]
    pub const fn direct_target(self) -> Option<VirtualAddress> {
        match self {
            Self::DirectCall(target)
            | Self::DirectJump(target)
            | Self::ConditionalBranch(target) => Some(target),
            Self::Next
            | Self::IndirectCall(_)
            | Self::IndirectJump(_)
            | Self::Return
            | Self::Interrupt
            | Self::Exception
            | Self::FarTransfer => None,
        }
    }

    /// Whether ordinary execution can reach the following instruction.
    #[must_use]
    pub const fn has_fallthrough(self) -> bool {
        matches!(
            self,
            Self::Next | Self::DirectCall(_) | Self::IndirectCall(_) | Self::ConditionalBranch(_)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlFlow, VirtualAddress};

    #[test]
    fn only_near_encoded_transfers_have_a_direct_target() {
        let address = VirtualAddress::new(0x0040_1000);
        assert_eq!(
            ControlFlow::DirectCall(address).direct_target(),
            Some(address)
        );
        assert_eq!(
            ControlFlow::IndirectCall(Some(address)).direct_target(),
            None
        );
        assert_eq!(ControlFlow::FarTransfer.direct_target(), None);
    }

    #[test]
    fn calls_and_conditional_branches_keep_fallthrough() {
        let address = VirtualAddress::new(0x0040_1000);
        assert!(ControlFlow::DirectCall(address).has_fallthrough());
        assert!(ControlFlow::ConditionalBranch(address).has_fallthrough());
        assert!(!ControlFlow::DirectJump(address).has_fallthrough());
        assert!(!ControlFlow::Return.has_fallthrough());
    }
}
