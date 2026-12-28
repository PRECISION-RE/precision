use crate::constants::X86_POINTER_BYTES;
use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use precision_decoder::{AbsoluteRegisterStore, X86SegmentRegister};

pub(super) fn absolute_register_store_of(
    instruction: &Instruction,
) -> Option<AbsoluteRegisterStore> {
    if instruction.mnemonic() != Mnemonic::Mov
        || instruction.op0_kind() != OpKind::Memory
        || instruction.op1_kind() != OpKind::Register
        || instruction.memory_size().size() != X86_POINTER_BYTES as usize
        || instruction.memory_base() != Register::None
        || instruction.memory_index() != Register::None
        || instruction.has_lock_prefix()
    {
        return None;
    }
    let segment = match instruction.memory_segment() {
        Register::CS => X86SegmentRegister::Cs,
        Register::DS => X86SegmentRegister::Ds,
        Register::SS => X86SegmentRegister::Ss,
        Register::ES => X86SegmentRegister::Es,
        Register::FS => X86SegmentRegister::Fs,
        Register::GS => X86SegmentRegister::Gs,
        _ => return None,
    };
    Some(
        AbsoluteRegisterStore::builder()
            .segment(segment)
            .offset(instruction.memory_displacement32())
            .value_register(super::register32(instruction.op1_register())?)
            .build(),
    )
}
