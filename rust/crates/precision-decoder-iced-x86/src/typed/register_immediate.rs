use iced_x86::{Instruction, Mnemonic, OpKind};
use precision_decoder::RegisterImmediate;

pub(super) fn register_immediate_of(instruction: &Instruction) -> Option<RegisterImmediate> {
    if instruction.mnemonic() != Mnemonic::Mov
        || instruction.op0_kind() != OpKind::Register
        || instruction.op1_kind() != OpKind::Immediate32
        || instruction.has_lock_prefix()
    {
        return None;
    }
    Some(
        RegisterImmediate::builder()
            .register(super::register32(instruction.op0_register())?)
            .value(instruction.immediate32())
            .build(),
    )
}
