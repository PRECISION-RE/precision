use iced_x86::{Code, Instruction, OpKind, Register};
use precision_binary_model::VirtualAddress;
use precision_decoder::{FunctionPrologue, ProloguePattern};
use std::num::NonZeroU8;

/// Complete 32-bit frame setup recognized through architectural instruction operands.
pub(crate) fn probe(bytes: &[u8], address: VirtualAddress) -> Option<FunctionPrologue> {
    let first = super::decode(bytes, address).ok()?;
    if first.code() == Code::Enterd_imm16_imm8 && first.immediate8_2nd() == 0 {
        return evidence(ProloguePattern::EnterFrame, first.len(), address);
    }
    let (push, offset, pattern) = if registers(&first, Register::EDI, Register::EDI) {
        let offset = first.len();
        let next = advance(address, offset)?;
        (
            super::decode(bytes.get(offset..)?, next).ok()?,
            offset,
            ProloguePattern::HotpatchFramePointer,
        )
    } else {
        (first, 0, ProloguePattern::FramePointer)
    };
    if push.code() != Code::Push_r32 || push.op0_register() != Register::EBP {
        return None;
    }
    let offset = offset.checked_add(push.len())?;
    let copy = super::decode(bytes.get(offset..)?, advance(address, offset)?).ok()?;
    if !registers(&copy, Register::EBP, Register::ESP) {
        return None;
    }
    evidence(pattern, offset.checked_add(copy.len())?, address)
}

fn registers(instruction: &Instruction, destination: Register, source: Register) -> bool {
    matches!(instruction.code(), Code::Mov_r32_rm32 | Code::Mov_rm32_r32)
        && instruction.op0_kind() == OpKind::Register
        && instruction.op1_kind() == OpKind::Register
        && instruction.op0_register() == destination
        && instruction.op1_register() == source
}

fn advance(address: VirtualAddress, length: usize) -> Option<VirtualAddress> {
    address
        .get()
        .checked_add(u64::try_from(length).ok()?)
        .map(VirtualAddress::new)
}

fn evidence(
    pattern: ProloguePattern,
    length: usize,
    address: VirtualAddress,
) -> Option<FunctionPrologue> {
    advance(address, length)?;
    Some(
        FunctionPrologue::builder()
            .pattern(pattern)
            .length(NonZeroU8::new(u8::try_from(length).ok()?)?)
            .build(),
    )
}
