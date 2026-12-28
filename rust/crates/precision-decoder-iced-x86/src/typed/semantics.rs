use iced_x86::{Code, Instruction, Mnemonic, OpKind, Register};
use precision_decoder::{DecodeError, InstructionByteFields, InstructionLength, TypedInstruction};

pub(crate) fn typed_instruction_of(
    instruction: &Instruction,
    fields: InstructionByteFields,
) -> Result<TypedInstruction, DecodeError> {
    let length = u8::try_from(instruction.len())
        .ok()
        .and_then(InstructionLength::new)
        .ok_or(DecodeError::Invalid)?;
    let register_use = super::register_use::register_use_of(instruction);
    Ok(TypedInstruction::builder()
        .length(length)
        .byte_fields(fields)
        .maybe_control_flow(crate::flow::flow_of(instruction))
        .maybe_indirect_pointer_width(crate::flow::pointer_width_of(instruction))
        .maybe_switch_instruction(crate::switch::switch_instruction_of(instruction))
        .maybe_memory_immediate_store(super::memory_immediate_store::memory_immediate_store_of(
            instruction,
        ))
        .maybe_register_immediate(super::register_immediate::register_immediate_of(
            instruction,
        ))
        .maybe_decremented_register(decremented_register(instruction))
        .branches_if_not_zero(instruction.mnemonic() == Mnemonic::Jne)
        .maybe_pushed_immediate(super::pushed_immediate::pushed_immediate_of(instruction))
        .maybe_pushed_register(super::stack_register::pushed_register_of(instruction))
        .pushes_every_register(super::stack_register::pushes_every_register(instruction))
        .maybe_popped_register(super::stack_register::popped_register_of(instruction))
        .maybe_absolute_register_store(super::absolute_register_store::absolute_register_store_of(
            instruction,
        ))
        .maybe_register_address(super::register_address::register_address_of(instruction))
        .flags_written(super::flags_written::flags_written_of(instruction))
        .registers_read(register_use.read)
        .registers_written(register_use.written)
        .registers_written_in_full(register_use.written_in_full)
        .accumulator_read(register_use.accumulator_read)
        .accumulator_written(register_use.accumulator_written)
        .maybe_copied_immediate(super::copied_immediate::copied_immediate_of(instruction))
        .no_operation(super::no_operation::is_no_operation(instruction))
        .maybe_register_copy(super::register_copy::register_copy_of(instruction))
        .maybe_stack_change(super::stack_change::stack_change_of(instruction))
        .maybe_return_cleanup(return_cleanup(instruction))
        .maybe_stack_write(register_use.stack_write)
        .writes_memory(register_use.writes_memory)
        .maybe_value_load(super::value_place::value_load_of(instruction))
        .accesses_thread_block(accesses_thread_block(instruction))
        .build())
}

/// DEC and SUB by one both test the result for zero at the width of the destination.
fn decremented_register(instruction: &Instruction) -> Option<precision_decoder::X86Register32> {
    if instruction.op0_kind() != OpKind::Register || instruction.has_lock_prefix() {
        return None;
    }
    let register = super::register32(instruction.op0_register())?;
    match instruction.mnemonic() {
        Mnemonic::Dec => Some(register),
        Mnemonic::Sub if instruction.try_immediate(1).ok() == Some(1) => Some(register),
        _ => None,
    }
}

/// Only a near return that pops the full PE32 instruction pointer proves a caller's argument cleanup.
fn return_cleanup(instruction: &Instruction) -> Option<u16> {
    match instruction.code() {
        Code::Retnd => Some(0),
        Code::Retnd_imm16 => Some(instruction.immediate16()),
        _ => None,
    }
}

/// Whether an explicit memory operand goes through the segment of the thread block.
fn accesses_thread_block(instruction: &Instruction) -> bool {
    instruction.op_kinds().any(|kind| kind == OpKind::Memory)
        && instruction.memory_segment() == Register::FS
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions};

    use precision_decoder::X86Register32;

    use super::{accesses_thread_block, decremented_register, return_cleanup};

    #[test]
    fn only_a_whole_register_counted_down_by_one_sets_the_required_zero_flag() {
        for (bytes, expected) in [
            (&[0x49][..], Some(X86Register32::Ecx)),
            (&[0xff, 0xca], Some(X86Register32::Edx)),
            (&[0x83, 0xe8, 1], Some(X86Register32::Eax)),
            (&[0x81, 0xea, 1, 0, 0, 0], Some(X86Register32::Edx)),
            (&[0x83, 0xe8, 2], None),
            (&[0x29, 0xc8], None),
            (&[0x66, 0x49], None),
            (&[0xfe, 0xc9], None),
            (&[0xff, 0x09], None),
            (&[0x41], None),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            assert_eq!(decremented_register(&instruction), expected, "{bytes:02x?}");
        }
    }

    #[test]
    fn only_a_near_return_gives_the_size_of_the_arguments_it_releases() {
        for (bytes, expected) in [
            (&[0xc3][..], Some(0)),
            (&[0xc2, 8, 0], Some(8)),
            (&[0xc2, 0x20, 1], Some(0x120)),
            (&[0x66, 0xc3], None),
            (&[0x66, 0xc2, 4, 0], None),
            (&[0xca, 8, 0], None),
            (&[0x5b], None),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            assert_eq!(return_cleanup(&instruction), expected, "{bytes:02x?}");
        }
    }

    #[test]
    fn only_an_operand_behind_the_thread_segment_lies_in_the_thread_block() {
        for (bytes, expected) in [
            (&[0x64, 0xa1, 0, 0, 0, 0][..], true),
            (&[0x64, 0xff, 0x30], true),
            (&[0x64, 0x89, 0x20], true),
            (&[0xff, 0x30], false),
            (&[0x64, 0x55], false),
        ] {
            let instruction = Decoder::new(32, bytes, DecoderOptions::NONE).decode();
            assert_eq!(
                accesses_thread_block(&instruction),
                expected,
                "{bytes:02x?}"
            );
        }
    }
}
