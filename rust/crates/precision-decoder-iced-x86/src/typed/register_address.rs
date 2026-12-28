use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use precision_decoder::RegisterAddress;

pub(super) fn register_address_of(instruction: &Instruction) -> Option<RegisterAddress> {
    if instruction.mnemonic() != Mnemonic::Lea
        || instruction.op0_kind() != OpKind::Register
        || instruction.op1_kind() != OpKind::Memory
        || instruction.memory_index() != Register::None
        || instruction.has_lock_prefix()
    {
        return None;
    }
    Some(
        RegisterAddress::builder()
            .destination(super::register32(instruction.op0_register())?)
            .base(super::register32(instruction.memory_base())?)
            .displacement(instruction.memory_displacement32().cast_signed())
            .build(),
    )
}
