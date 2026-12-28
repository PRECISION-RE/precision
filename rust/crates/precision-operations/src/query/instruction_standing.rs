/// Whether the analysis decoded an instruction at an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstructionStanding {
    /// A decoded instruction starts at the address.
    Instruction,
    /// The address lies inside a decoded instruction.
    InsideInstruction,
    /// No decoded block holds the address.
    NotDecoded,
}
