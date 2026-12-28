//! Operands as the library shows them.

use precision_binary_model::VirtualAddress;
use precision_decoder::{Decoder, OperandKind};
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;

fn kinds(bytes: &[u8]) -> Vec<OperandKind> {
    YaxpeaxDecoder
        .decode(bytes, VirtualAddress::new(0x40_1000))
        .unwrap()
        .operands()
        .iter()
        .map(precision_decoder::Operand::kind)
        .collect()
}

#[test]
fn a_register_move_has_two_register_operands() {
    assert_eq!(
        kinds(&[0x8B, 0xEC]),
        [OperandKind::Register, OperandKind::Register]
    );
}

#[test]
fn a_load_from_the_stack_frame_has_a_register_and_a_memory_operand() {
    assert_eq!(
        kinds(&[0x8B, 0x45, 0x08]),
        [OperandKind::Register, OperandKind::Memory]
    );
}

#[test]
fn a_push_of_a_constant_has_an_immediate_operand() {
    assert_eq!(
        kinds(&[0x68, 0x78, 0x56, 0x34, 0x12]),
        [OperandKind::Immediate]
    );
}

#[test]
fn an_instruction_without_operand_has_none() {
    assert_eq!(kinds(&[0xC3]), []);
}
