use iced_x86::{Instruction, Mnemonic, OpKind};

pub(super) fn pushed_immediate_of(instruction: &Instruction) -> Option<u32> {
    if instruction.mnemonic() != Mnemonic::Push || instruction.has_lock_prefix() {
        return None;
    }
    match instruction.op0_kind() {
        OpKind::Immediate32 => Some(instruction.immediate32()),
        OpKind::Immediate8to32 => Some(u32::from_ne_bytes(
            instruction.immediate8to32().to_ne_bytes(),
        )),
        _ => None,
    }
}
