use super::{MemoryPlace, RegisterPart};

/// Where an instruction finds a value, which it extends with zeros to a full register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValuePlace {
    /// The low bytes of a register, or all of them.
    Register(RegisterPart),
    /// Bytes in memory.
    Memory(MemoryPlace),
}
