/// What an operand of an instruction is, which decides how a surface presents it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OperandKind {
    /// A register.
    Register,
    /// A constant written in the instruction.
    Immediate,
    /// A location of memory.
    Memory,
    /// The address a branch, a call or a jump goes to.
    BranchTarget,
}
