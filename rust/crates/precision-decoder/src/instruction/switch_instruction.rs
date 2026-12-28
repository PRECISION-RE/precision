use precision_binary_model::VirtualAddress;

use super::{MemoryPlace, RegisterPart, UnsignedCondition, X86Register32};

/// Typed evidence for unsigned bounds checks, index derivations and absolute PE32 indexed jumps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchInstruction {
    /// Full-width register comparison with an immediate operand.
    Compare {
        /// Compared register.
        register: X86Register32,
        /// Unsigned interpretation of the extended immediate.
        bound: u32,
    },
    /// Full-width comparison of two registers.
    CompareRegisters {
        /// Register compared with the other one.
        left: X86Register32,
        /// Register supplying the value compared against.
        right: X86Register32,
    },
    /// Comparison of the first or of the first two bytes of a register with an immediate operand.
    ///
    /// It bounds these bytes only, so it tells nothing of the whole register.
    ComparePart {
        /// Compared bytes.
        part: RegisterPart,
        /// Unsigned interpretation of the immediate in the width of the bytes.
        bound: u32,
    },
    /// Comparison of bytes in memory with an immediate operand.
    CompareMemory {
        /// Compared bytes.
        place: MemoryPlace,
        /// Unsigned interpretation of the immediate in the width of the bytes.
        bound: u32,
    },
    /// Conditional branch on the signed order of two values.
    SignedGuard,
    /// Conditional branch consuming arithmetic flags.
    Guard {
        /// Unsigned branch condition.
        condition: UnsignedCondition,
        /// Encoded branch destination.
        target: VirtualAddress,
    },
    /// Near 32-bit jump through an absolute array of 32-bit addresses.
    Dispatch {
        /// Index register, multiplied by the pointer width.
        index: X86Register32,
        /// Address of table entry zero.
        table: VirtualAddress,
    },
    /// Bitwise and of a full-width register with an immediate of the form `2^k - 1`.
    Mask {
        /// Masked register.
        register: X86Register32,
        /// Unsigned immediate, whose value plus one is a power of two.
        mask: u32,
    },
    /// Two's-complement negation of a full-width register.
    Negate {
        /// Negated register.
        register: X86Register32,
    },
    /// Zero-extending byte load from an absolute table, indexed by a full-width register.
    ByteIndexLoad {
        /// Full-width register that receives the zero-extended byte.
        destination: X86Register32,
        /// Index register, scaled by one.
        index: X86Register32,
        /// Address of byte entry zero.
        table: VirtualAddress,
    },
}
