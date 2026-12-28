use precision_binary_model::VirtualAddress;

use super::{InstructionStanding, QueryView};

impl QueryView {
    /// Whether an instruction of a decoded block starts at `address`.
    ///
    /// The report keeps blocks and not instruction starts, so each holding block is decoded from its start with
    /// the decoder the report was made with.
    pub(super) fn instruction_standing(&self, address: VirtualAddress) -> InstructionStanding {
        let mut standing = InstructionStanding::NotDecoded;
        for start in self.report().index().block_starts(address) {
            let mut at = start;
            while at < address {
                let decoded = self
                    .image()
                    .executable_bytes_at(self.bytes(), at)
                    .and_then(|bytes| self.decoder().decode_typed(bytes, at).ok());
                let Some(instruction) = decoded else {
                    break;
                };
                let length = u64::from(u8::from(instruction.length()));
                at = VirtualAddress::new(at.get().saturating_add(length.max(1)));
            }
            if at == address {
                return InstructionStanding::Instruction;
            }
            standing = InstructionStanding::InsideInstruction;
        }
        standing
    }
}
