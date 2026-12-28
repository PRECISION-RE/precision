use precision_binary_model::VirtualAddress;

/// Bytes of the longest x86 instruction, so how far before an address an instruction holding it can start.
pub(in crate::query::code) const LONGEST_INSTRUCTION_BYTES: u64 = 15;

/// The instructions a walk reads.
pub(in crate::query::code) trait Instructions {
    /// What one position reads as.
    type Instruction;

    /// The instruction at `address` with its length, `None` where the file holds no byte.
    fn instruction(&self, address: VirtualAddress) -> Option<(u64, Self::Instruction)>;
}
