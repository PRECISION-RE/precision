//! Operands as tokens of a kind, with the text of the Intel syntax.

use precision_binary_model::VirtualAddress;
use precision_decoder::{Decoder, OperandKind};
use precision_decoder_iced_x86::IcedDecoder;

fn kinds_and_texts(bytes: &[u8], address: u64) -> Vec<(OperandKind, String)> {
    IcedDecoder
        .decode(bytes, VirtualAddress::new(address))
        .unwrap()
        .operands()
        .iter()
        .map(|operand| (operand.kind(), operand.text().to_owned()))
        .collect()
}

#[test]
fn a_register_move_has_two_register_operands() {
    assert_eq!(
        kinds_and_texts(&[0x8B, 0xEC], 0x40_1000),
        [
            (OperandKind::Register, "ebp".to_owned()),
            (OperandKind::Register, "esp".to_owned()),
        ]
    );
}

#[test]
fn a_load_from_the_stack_frame_has_a_memory_operand_naming_its_base_and_displacement() {
    let operands = kinds_and_texts(&[0x8B, 0x45, 0x08], 0x40_1000);

    assert_eq!(operands.len(), 2);
    assert_eq!(operands[0], (OperandKind::Register, "eax".to_owned()));
    assert_eq!(operands[1].0, OperandKind::Memory);
    assert!(operands[1].1.contains("ebp+8"), "{}", operands[1].1);
}

#[test]
fn a_push_of_a_constant_has_an_immediate_operand() {
    let operands = kinds_and_texts(&[0x68, 0x78, 0x56, 0x34, 0x12], 0x40_1000);

    assert_eq!(operands.len(), 1);
    assert_eq!(operands[0].0, OperandKind::Immediate);
    assert!(operands[0].1.contains("12345678"), "{}", operands[0].1);
}

#[test]
fn a_relative_call_has_the_absolute_target_of_its_address_as_a_branch_operand() {
    // The call at 0x401000 is 5 bytes long and adds 0xA: it lands on 0x40100f.
    let operands = kinds_and_texts(&[0xE8, 0x0A, 0x00, 0x00, 0x00], 0x40_1000);

    assert_eq!(operands.len(), 1);
    assert_eq!(operands[0].0, OperandKind::BranchTarget);
    assert!(operands[0].1.contains("40100F"), "{}", operands[0].1);
}

#[test]
fn the_target_of_a_branch_follows_the_address_the_instruction_is_given() {
    let near = kinds_and_texts(&[0xEB, 0x02], 0x40_1000);
    let far = kinds_and_texts(&[0xEB, 0x02], 0x50_2000);

    assert!(near[0].1.contains("401004"), "{}", near[0].1);
    assert!(far[0].1.contains("502004"), "{}", far[0].1);
}

#[test]
fn an_instruction_without_operand_has_none() {
    assert_eq!(kinds_and_texts(&[0xC3], 0x40_1000), []);
}
