use std::cell::RefCell;

use iced_x86::{Instruction, InstructionInfoFactory, Mnemonic, OpAccess, OpKind, Register};
use precision_decoder::{AccumulatorParts, StackWrite, X86Register32, X86RegisterSet};

thread_local! {
    /// The operand information of the thread: its storage serves every instruction in turn.
    static INFORMATION: RefCell<InstructionInfoFactory> = RefCell::new(InstructionInfoFactory::new());
}

/// General-purpose registers that an instruction uses, always or under a condition.
///
/// A part of a register counts for the whole register.
/// A call states the registers of the call instruction, never those of the called code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RegisterUse {
    pub(super) read: X86RegisterSet,
    pub(super) written: X86RegisterSet,
    pub(super) written_in_full: X86RegisterSet,
    pub(super) accumulator_read: AccumulatorParts,
    pub(super) accumulator_written: AccumulatorParts,
    /// Explicit memory operand written at a fixed distance from the stack pointer or the frame register.
    pub(super) stack_write: Option<StackWrite>,
    /// Whether any memory may be written, including a push or an implicit string destination.
    pub(super) writes_memory: bool,
}

pub(super) fn register_use_of(instruction: &Instruction) -> RegisterUse {
    INFORMATION.with_borrow_mut(|factory| {
        let information = factory.info(instruction);
        let mut writes = information
            .used_memory()
            .iter()
            .filter(|access| is_write(access.access()));
        let first_write = writes.next();
        let mut register_use = RegisterUse {
            read: X86RegisterSet::NONE,
            written: X86RegisterSet::NONE,
            written_in_full: X86RegisterSet::NONE,
            accumulator_read: AccumulatorParts::NONE,
            accumulator_written: AccumulatorParts::NONE,
            stack_write: None,
            writes_memory: first_write.is_some(),
        };
        if let Some(write) = first_write
            && writes.next().is_none()
            && instruction.op_count() > 0
            && instruction.op0_kind() == OpKind::Memory
            && is_write(information.op0_access())
        {
            register_use.stack_write = stack_write_of(instruction, write);
        }
        let replaced = replaced_register_of(instruction);
        for used in information.used_registers() {
            let Some(register) = super::register32(used.register().full_register32()) else {
                continue;
            };
            if replaced != Some(register)
                && matches!(
                    used.access(),
                    OpAccess::Read
                        | OpAccess::CondRead
                        | OpAccess::ReadWrite
                        | OpAccess::ReadCondWrite
                )
            {
                register_use.read = register_use.read.with(register);
                register_use.accumulator_read = register_use
                    .accumulator_read
                    .union(accumulator(used.register()));
            }
            if is_write(used.access()) {
                register_use.written = register_use.written.with(register);
                if matches!(used.access(), OpAccess::Write | OpAccess::ReadWrite) {
                    if used.register().is_gpr32() {
                        register_use.written_in_full = register_use.written_in_full.with(register);
                    }
                    register_use.accumulator_written = register_use
                        .accumulator_written
                        .union(accumulator(used.register()));
                }
            }
        }
        register_use
    })
}

const fn accumulator(register: Register) -> AccumulatorParts {
    match register {
        Register::EAX => AccumulatorParts::EAX,
        Register::AX => AccumulatorParts::AX,
        Register::AH => AccumulatorParts::AH,
        Register::AL => AccumulatorParts::AL,
        _ => AccumulatorParts::NONE,
    }
}

/// The whole register to which the instruction gives a value that its former value does not decide.
///
/// Compilers set a register to `-1`, to `0` or to the carry flag this way.
fn replaced_register_of(instruction: &Instruction) -> Option<X86Register32> {
    let is_replaced = match instruction.mnemonic() {
        Mnemonic::Or => whole_immediate_of(instruction) == Some(u32::MAX),
        Mnemonic::And => whole_immediate_of(instruction) == Some(0),
        Mnemonic::Sbb => {
            instruction.op1_kind() == OpKind::Register
                && instruction.op0_register() == instruction.op1_register()
        }
        _ => false,
    };
    (is_replaced && instruction.op0_kind() == OpKind::Register)
        .then(|| super::register32(instruction.op0_register()))
        .flatten()
}

fn whole_immediate_of(instruction: &Instruction) -> Option<u32> {
    match instruction.op1_kind() {
        OpKind::Immediate32 => Some(instruction.immediate32()),
        OpKind::Immediate8to32 => Some(instruction.immediate8to32().cast_unsigned()),
        _ => None,
    }
}

const fn is_write(access: OpAccess) -> bool {
    matches!(
        access,
        OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite | OpAccess::ReadCondWrite
    )
}

/// The first operand as a place on the stack, with the register a plain move stores there.
fn stack_write_of(instruction: &Instruction, write: &iced_x86::UsedMemory) -> Option<StackWrite> {
    // A redundant SS prefix leaves the stack destination unchanged.
    if write.segment() != Register::SS || instruction.memory_index() != Register::None {
        return None;
    }
    let base = super::register32(instruction.memory_base())
        .filter(|base| matches!(base, X86Register32::Esp | X86Register32::Ebp))?;
    let stored = (instruction.mnemonic() == Mnemonic::Mov
        && instruction.op1_kind() == OpKind::Register)
        .then(|| super::register32(instruction.op1_register()))
        .flatten();
    // iced describes the effective write relative to the original ESP, including the advance of POP.
    let displacement = u32::try_from(write.displacement()).ok()?.cast_signed();
    Some(
        StackWrite::builder()
            .base(base)
            .displacement(displacement)
            .bytes(u32::try_from(instruction.memory_size().size()).unwrap_or(u32::MAX))
            .maybe_stored(stored)
            .build(),
    )
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions};
    use precision_binary_model::X86Register32::{self, Eax, Ebp, Ebx, Ecx, Edi, Edx, Esi, Esp};

    use super::{AccumulatorParts, RegisterUse, X86RegisterSet, register_use_of};

    fn set(registers: &[X86Register32]) -> X86RegisterSet {
        registers
            .iter()
            .fold(X86RegisterSet::NONE, |set, register| set.with(*register))
    }

    #[test]
    fn explicit_implicit_partial_and_conditional_uses_all_count() {
        for (bytes, read, written) in [
            (&[0x83, 0xf8, 0x06][..], &[Eax][..], &[][..]),
            (&[0x8b, 0xf1], &[Ecx], &[Esi]),
            (&[0x8a, 0xc1], &[Ecx], &[Eax]),
            (&[0x55], &[Ebp, Esp], &[Esp]),
            (&[0xf3, 0xa5], &[Ecx, Esi, Edi], &[Ecx, Esi, Edi]),
            (&[0xf7, 0xf1], &[Eax, Ecx, Edx], &[Eax, Edx]),
            (&[0x33, 0xed], &[], &[Ebp]),
            // or eax, -1; and eax, 0; sbb eax, eax
            (&[0x83, 0xc8, 0xff], &[], &[Eax]),
            (&[0x25, 0, 0, 0, 0], &[], &[Eax]),
            (&[0x1b, 0xc0], &[], &[Eax]),
            // or eax, 1; and eax, 0xff; sbb eax, ecx; sbb al, al
            (&[0x83, 0xc8, 0x01], &[Eax], &[Eax]),
            (&[0x25, 0xff, 0, 0, 0], &[Eax], &[Eax]),
            (&[0x1b, 0xc1], &[Eax, Ecx], &[Eax]),
            (&[0x1a, 0xc0], &[Eax], &[Eax]),
            (&[0x8b, 0x45, 0x08], &[Ebp], &[Eax]),
            (&[0x77, 0x00], &[], &[]),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            assert_eq!(
                register_use_of(&instruction),
                RegisterUse {
                    read: set(read),
                    written: set(written),
                    written_in_full: if matches!(bytes, [0x8a, 0xc1] | [0x1a, 0xc0] | [0xf3, 0xa5])
                    {
                        X86RegisterSet::NONE
                    } else {
                        set(written)
                    },
                    accumulator_read: if bytes == [0x1a, 0xc0] {
                        AccumulatorParts::AL
                    } else if read.contains(&Eax) {
                        AccumulatorParts::EAX
                    } else {
                        AccumulatorParts::NONE
                    },
                    accumulator_written: if matches!(bytes, [0x8a, 0xc1] | [0x1a, 0xc0]) {
                        AccumulatorParts::AL
                    } else if written.contains(&Eax) {
                        AccumulatorParts::EAX
                    } else {
                        AccumulatorParts::NONE
                    },
                    stack_write: None,
                    writes_memory: matches!(bytes, [0xf3, 0xa5] | [0x55]),
                },
                "{bytes:02x?}"
            );
        }
        let conditional = Decoder::new(32, &[0x0f, 0x44, 0xc1], DecoderOptions::NONE).decode();
        let usage = register_use_of(&conditional);
        assert_eq!(usage.written, set(&[Eax]));
        assert_eq!(usage.written_in_full, X86RegisterSet::NONE);
    }

    #[test]
    fn explicit_and_implicit_memory_writes_are_visible() {
        for (bytes, expected) in [
            // mov [esi], eax; mov byte [0x402000], 1; stosd; xchg [esi], eax
            (&[0x89, 0x06][..], true),
            (&[0xc6, 0x05, 0, 0x20, 0x40, 0, 1], true),
            (&[0xab], true),
            (&[0x87, 0x06], true),
            // mov eax, [esi]; cmp [esi], eax; push eax; lea eax, [esi]
            (&[0x8b, 0x06], false),
            (&[0x39, 0x06], false),
            (&[0x50], true),
            (&[0x6a, 0x01], true),
            (&[0x60], true),
            (&[0x58], false),
            (&[0x8d, 0x06], false),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            assert_eq!(
                register_use_of(&instruction).writes_memory,
                expected,
                "{bytes:02x?}"
            );
        }
    }

    #[test]
    fn a_write_at_a_fixed_place_of_the_stack_names_the_place_and_the_stored_register() {
        for (bytes, expected) in [
            (
                &[0x89, 0x5c, 0x24, 0x10][..],
                Some((Esp, 0x10, 4, Some(Ebx))),
            ),
            (&[0x89, 0x04, 0x24], Some((Esp, 0, 4, Some(Eax)))),
            (&[0x88, 0x45, 0xff], Some((Ebp, -1, 1, None))),
            (&[0xc7, 0x04, 0x24, 0, 0, 0, 0], Some((Esp, 0, 4, None))),
            (&[0xd9, 0x1c, 0x24], Some((Esp, 0, 4, None))),
            (&[0xdd, 0x1c, 0x24], Some((Esp, 0, 8, None))),
            (&[0x01, 0x45, 0xfc], Some((Ebp, -4, 4, None))),
            (&[0x8f, 0x45, 8], Some((Ebp, 8, 4, None))),
            (&[0x36, 0x8f, 0x45, 8], Some((Ebp, 8, 4, None))),
            (&[0x36, 0x8f, 0x44, 0x24, 4], Some((Esp, 8, 4, None))),
            (&[0x36, 0x88, 0x44, 0x24, 7], Some((Esp, 7, 1, None))),
            (&[0x3e, 0x8f, 0x45, 8], None),
            (&[0x64, 0x88, 0x44, 0x24, 7], None),
            (&[0x65, 0x89, 0x04, 0x24], None),
            (&[0x36, 0x89, 0x04, 0x8c], None),
            (&[0x8f, 0x44, 0x24, 4], Some((Esp, 8, 4, None))),
            (&[0x66, 0x8f, 0x04, 0x24], Some((Esp, 2, 2, None))),
            (&[0x8f, 0x44, 0x24, 0xfc], Some((Esp, 0, 4, None))),
            (&[0x39, 0x04, 0x24], None),
            (&[0x8b, 0x04, 0x24], None),
            (&[0x89, 0x04, 0x8c], None),
            (&[0x89, 0x06], None),
            (&[0x50], None),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            let found = register_use_of(&instruction)
                .stack_write
                .map(|write| (write.base, write.displacement, write.bytes, write.stored));
            assert_eq!(found, expected, "{bytes:02x?}");
        }
    }
}
