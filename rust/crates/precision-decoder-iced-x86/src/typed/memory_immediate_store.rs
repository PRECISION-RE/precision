use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use precision_decoder::MemoryImmediateStore;

use crate::constants::X86_POINTER_BYTES;

pub(super) fn memory_immediate_store_of(instruction: &Instruction) -> Option<MemoryImmediateStore> {
    if instruction.mnemonic() != Mnemonic::Mov
        || instruction.op0_kind() != OpKind::Memory
        || instruction.op1_kind() != OpKind::Immediate32
        || instruction.memory_size().size() != X86_POINTER_BYTES as usize
        || instruction.memory_index() != Register::None
        || instruction.segment_prefix() != Register::None
        || instruction.has_lock_prefix()
    {
        return None;
    }
    Some(
        MemoryImmediateStore::builder()
            .base(super::register32(instruction.memory_base())?)
            .displacement(instruction.memory_displacement32().cast_signed())
            .value(instruction.immediate32())
            .build(),
    )
}
