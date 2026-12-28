//! The explanation rules: each applies to the exact shape its class names and to nothing that merely resembles it.
//!
//! The rules come from the Intel Software Developer's Manual (the condition-code tables of Appendix B, the string
//! and flag instructions, `INT3` and `INT1`, the far forms of `CALL` and `JMP`, the opcode maps of Appendix A).
//! The expected classes below are written from it, not from the output of either decoder.

use std::collections::HashSet;

use precision_decoder::{DecodeError, Decoder, InstructionLength, Mnemonic};
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_disassembly::{DecoderVerdict, Disagreement, ExplanationClass};

use crate::constants::STRING_AND_FLAG_FORMS;
use crate::support::base;

fn decoded(length: u8, mnemonic: &str) -> DecoderVerdict {
    DecoderVerdict::Decoded {
        length: InstructionLength::new(length).unwrap(),
        mnemonic: Mnemonic::new(mnemonic).unwrap(),
    }
}

fn failed() -> DecoderVerdict {
    DecoderVerdict::Failed(DecodeError::Invalid)
}

/// The explanation of two spellings of one instruction of `bytes.len()` bytes, in the order given.
fn spelling(bytes: &[u8], first: &str, second: &str) -> Option<ExplanationClass> {
    let length = u8::try_from(bytes.len()).unwrap();
    Disagreement::builder()
        .address(base())
        .bytes(bytes.to_vec())
        .primary(decoded(length, first))
        .secondary(decoded(length, second))
        .build()
        .explanation()
}

/// The explanation of an instruction one decoder read as `mnemonic` and the other not at all.
fn one_refused(bytes: &[u8], mnemonic: &str) -> Option<ExplanationClass> {
    let length = u8::try_from(bytes.len()).unwrap();
    Disagreement::builder()
        .address(base())
        .bytes(bytes.to_vec())
        .primary(decoded(length, mnemonic))
        .secondary(failed())
        .build()
        .explanation()
}

#[test]
fn every_synonym_of_a_condition_is_explained_in_each_family_and_each_order() {
    const GROUPS: [&[&str]; 16] = [
        &["o"],
        &["no"],
        &["b", "c", "nae"],
        &["nb", "ae", "nc"],
        &["z", "e"],
        &["nz", "ne"],
        &["be", "na"],
        &["nbe", "a"],
        &["s"],
        &["ns"],
        &["p", "pe"],
        &["np", "po"],
        &["l", "nge"],
        &["nl", "ge"],
        &["le", "ng"],
        &["nle", "g"],
    ];
    for stem in ["j", "set", "cmov"] {
        for group in GROUPS {
            for first in group {
                for second in group.iter().filter(|second| *second != first) {
                    assert_eq!(
                        spelling(
                            &[0x0F, 0x80, 0, 0],
                            &format!("{stem}{first}"),
                            &format!("{stem}{second}")
                        ),
                        Some(ExplanationClass::ConditionCodeSynonym),
                        "{stem}{first} and {stem}{second}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_loop_instructions_have_their_synonyms_too() {
    assert_eq!(
        spelling(&[0xE1, 0], "loope", "loopz"),
        Some(ExplanationClass::ConditionCodeSynonym)
    );
    assert_eq!(
        spelling(&[0xE0, 0], "loopnz", "loopne"),
        Some(ExplanationClass::ConditionCodeSynonym)
    );
}

#[test]
fn two_different_conditions_are_not_synonyms() {
    assert_eq!(spelling(&[0x74, 0], "je", "jne"), None);
    assert_eq!(spelling(&[0x74, 0], "jb", "jbe"), None);
    assert_eq!(spelling(&[0x74, 0], "jl", "jle"), None);
    assert_eq!(spelling(&[0xE1, 0], "loope", "loopne"), None);
}

#[test]
fn a_condition_in_one_family_and_its_synonym_in_another_are_not_synonyms() {
    assert_eq!(spelling(&[0x74, 0], "jz", "sete"), None);
    assert_eq!(spelling(&[0x0F, 0x94, 0xC0], "setz", "cmove"), None);
}

#[test]
fn the_same_mnemonic_on_both_sides_is_not_a_synonym() {
    assert_eq!(spelling(&[0x74, 0], "je", "je"), None);
}

#[test]
fn a_synonym_over_two_different_lengths_is_not_explained() {
    let disagreement = Disagreement::builder()
        .address(base())
        .bytes(vec![0x74, 0, 0, 0])
        .primary(decoded(2, "je"))
        .secondary(decoded(4, "jz"))
        .build();

    assert_eq!(disagreement.explanation(), None);
}

/// The bytes of the instruction: the operand-size prefix when asked, then the opcode.
fn with_prefix(prefixed: bool, opcode: u8) -> Vec<u8> {
    if prefixed {
        vec![0x66, opcode]
    } else {
        vec![opcode]
    }
}

#[test]
fn the_sized_forms_take_the_letter_of_the_operand_size_the_prefix_leaves() {
    // In 32-bit mode, 0x66 selects 16-bit operands (`w`); otherwise sized operands use 32 bits (`d`).
    // Byte forms use `b` regardless of operand-size prefixes.
    for (opcode, base_name, operand_sized) in STRING_AND_FLAG_FORMS {
        for prefixed in [false, true] {
            let letter = match (operand_sized, prefixed) {
                (false, _) => "b",
                (true, false) => "d",
                (true, true) => "w",
            };
            let sized = format!("{base_name}{letter}");
            let bytes = with_prefix(prefixed, opcode);
            assert_eq!(
                spelling(&bytes, base_name, &sized),
                Some(ExplanationClass::OperandSizeForm),
                "{base_name} and {sized} with the prefix {prefixed}"
            );
            assert_eq!(
                spelling(&bytes, &sized, base_name),
                Some(ExplanationClass::OperandSizeForm),
                "{sized} and {base_name} with the prefix {prefixed}"
            );
        }
    }
}

#[test]
fn a_size_letter_the_operand_size_does_not_allow_is_not_explained() {
    for (opcode, base_name, operand_sized) in
        STRING_AND_FLAG_FORMS.into_iter().filter(|form| form.2)
    {
        // Without the 66 prefix the operand has 32 bits, so the 16-bit letter is not a spelling of the form.
        assert_eq!(
            spelling(&[opcode], base_name, &format!("{base_name}w")),
            None,
            "{base_name}w without the prefix"
        );
        // With the 66 prefix it has 16 bits, so the 32-bit letter is not.
        assert_eq!(
            spelling(&[0x66, opcode], base_name, &format!("{base_name}d")),
            None,
            "{base_name}d with the prefix"
        );
        assert!(operand_sized);
    }
}

#[test]
fn the_operand_size_prefix_does_not_change_the_letter_of_a_byte_form() {
    for (opcode, base_name, _) in STRING_AND_FLAG_FORMS.into_iter().filter(|form| !form.2) {
        for wrong in ["w", "d"] {
            assert_eq!(
                spelling(&[0x66, opcode], base_name, &format!("{base_name}{wrong}")),
                None,
                "{base_name}{wrong}"
            );
        }
    }
}

#[test]
fn a_prefix_before_a_sized_form_does_not_hide_it() {
    assert_eq!(
        spelling(&[0xF3, 0xA5], "movsd", "movs"),
        Some(ExplanationClass::OperandSizeForm)
    );
    assert_eq!(
        spelling(&[0x66, 0xF3, 0xA5], "movsw", "movs"),
        Some(ExplanationClass::OperandSizeForm)
    );
    assert_eq!(
        spelling(&[0xF3, 0x66, 0xA5], "movsw", "movs"),
        Some(ExplanationClass::OperandSizeForm)
    );
    assert_eq!(spelling(&[0xF3, 0xA5], "movsw", "movs"), None);
}

#[test]
fn a_sized_name_over_another_opcode_is_not_a_sized_form() {
    // SSE2 `movsd` is F2 0F 10; it is not the string instruction, so it is no spelling of `movs`.
    assert_eq!(spelling(&[0xF2, 0x0F, 0x10, 0xC1], "movsd", "movs"), None);
    assert_eq!(spelling(&[0x90], "movsd", "movs"), None);
}

#[test]
fn a_size_letter_the_form_does_not_have_is_not_explained() {
    assert_eq!(spelling(&[0xA4], "movs", "movsd"), None);
    assert_eq!(spelling(&[0xA5], "movs", "movsb"), None);
    assert_eq!(spelling(&[0xD7], "xlat", "xlatd"), None);
}

#[test]
fn the_fixed_interrupts_are_explained_against_int() {
    assert_eq!(
        spelling(&[0xCC], "int3", "int"),
        Some(ExplanationClass::InterruptForm)
    );
    assert_eq!(
        spelling(&[0xCC], "int", "int3"),
        Some(ExplanationClass::InterruptForm)
    );
    assert_eq!(
        spelling(&[0xF1], "int1", "int"),
        Some(ExplanationClass::InterruptForm)
    );
}

#[test]
fn an_interrupt_name_over_the_wrong_opcode_is_not_explained() {
    assert_eq!(spelling(&[0xCC], "int1", "int"), None);
    assert_eq!(spelling(&[0xF1], "int3", "int"), None);
    assert_eq!(spelling(&[0xCD, 0x03], "int3", "int"), None);
}

#[test]
fn the_reserved_hint_nops_are_explained_against_nop() {
    for opcode in 0x19..=0x1E {
        assert_eq!(
            spelling(&[0x0F, opcode, 0x42, 0x00], "reservednop", "nop"),
            Some(ExplanationClass::ReservedHintNop),
            "0F {opcode:02X}"
        );
    }
}

#[test]
fn the_canonical_nop_opcode_has_no_reserved_spelling() {
    assert_eq!(
        spelling(&[0x0F, 0x1F, 0x42, 0x00], "reservednop", "nop"),
        None
    );
    assert_eq!(
        spelling(&[0x0F, 0x18, 0x42, 0x00], "reservednop", "nop"),
        None
    );
}

#[test]
fn the_far_forms_of_call_and_jump_are_explained() {
    assert_eq!(
        spelling(&[0x9A, 0, 0, 0, 0, 0, 0], "call", "callf"),
        Some(ExplanationClass::FarBranchForm)
    );
    assert_eq!(
        spelling(&[0xEA, 0, 0, 0, 0, 0, 0], "jmpf", "jmp"),
        Some(ExplanationClass::FarBranchForm)
    );
    // FF /3 is the indirect far call, FF /5 the indirect far jump.
    assert_eq!(
        spelling(&[0xFF, 0x5D, 0x00], "call", "callf"),
        Some(ExplanationClass::FarBranchForm)
    );
    assert_eq!(
        spelling(&[0xFF, 0x6A, 0x00], "jmp", "jmpf"),
        Some(ExplanationClass::FarBranchForm)
    );
}

#[test]
fn the_near_indirect_forms_have_no_far_spelling() {
    // FF /2 is the near indirect call, FF /4 the near indirect jump.
    assert_eq!(spelling(&[0xFF, 0x55, 0x00], "call", "callf"), None);
    assert_eq!(spelling(&[0xFF, 0x65, 0x00], "jmp", "jmpf"), None);
    assert_eq!(spelling(&[0xE8, 0, 0, 0, 0], "call", "callf"), None);
}

#[test]
fn a_far_call_spelled_as_a_jump_is_not_explained() {
    assert_eq!(spelling(&[0x9A, 0, 0, 0, 0, 0, 0], "call", "jmpf"), None);
}

#[test]
fn an_encoding_the_manual_defines_that_one_decoder_refuses_is_explained_in_either_order() {
    for bytes in [
        &[0x82, 0x5E, 0x4B, 0x00][..],
        &[0xEA, 0x10, 0x43, 0x00, 0xEA, 0x10, 0x43][..],
    ] {
        assert_eq!(
            one_refused(bytes, "anything"),
            Some(ExplanationClass::RefusedDefinedEncoding),
            "{bytes:02x?}"
        );
        let length = u8::try_from(bytes.len()).unwrap();
        assert_eq!(
            Disagreement::builder()
                .address(base())
                .bytes(bytes.to_vec())
                .primary(failed())
                .secondary(decoded(length, "anything"))
                .build()
                .explanation(),
            Some(ExplanationClass::RefusedDefinedEncoding),
            "{bytes:02x?}"
        );
    }
}

#[test]
fn illegal_or_reserved_far_jump_prefixes_are_not_defined_refusals() {
    for prefix in [0xF0, 0xF2, 0xF3, 0x26, 0x2E, 0x36, 0x3E, 0x64, 0x65, 0x67] {
        let bytes = [prefix, 0xEA, 0, 0, 0, 0, 0, 0];
        assert_eq!(one_refused(&bytes, "jmp"), None, "{bytes:02x?}");
        assert_eq!(
            Disagreement::builder()
                .address(base())
                .bytes(bytes.to_vec())
                .primary(failed())
                .secondary(decoded(8, "jmp"))
                .build()
                .explanation(),
            None,
            "{bytes:02x?}"
        );
    }
    assert_eq!(
        one_refused(&[0x66, 0xEA, 0, 0, 0, 0], "jmp"),
        Some(ExplanationClass::RefusedDefinedEncoding)
    );
}

#[test]
fn group_one_prefixes_require_their_defined_operand_forms() {
    for bytes in [
        &[0xF0, 0x82, 0xC0, 0][..],
        &[0xF0, 0x82, 0x38, 0][..],
        &[0xF2, 0x82, 0, 0][..],
        &[0xF3, 0x82, 0, 0][..],
        &[0x67, 0x82, 0xC0, 0][..],
        &[0x64, 0x82, 0xC0, 0][..],
        &[0x66, 0x66, 0x82, 0, 0][..],
        &[0x26, 0x64, 0x82, 0, 0][..],
        &[0xF0, 0xF3, 0x82, 0, 0][..],
    ] {
        assert_eq!(one_refused(bytes, "add"), None, "{bytes:02x?}");
    }
    for selector in [0, 0x08, 0x10, 0x18, 0x20, 0x28, 0x30] {
        let bytes = [0xF0, 0x82, selector, 0];
        assert_eq!(
            one_refused(&bytes, "arithmetic"),
            Some(ExplanationClass::RefusedDefinedEncoding),
            "{bytes:02x?}"
        );
    }
    for prefix in [0x26, 0x2E, 0x36, 0x3E, 0x64, 0x65, 0x66, 0x67] {
        let bytes = [prefix, 0x82, 0, 0];
        assert_eq!(
            one_refused(&bytes, "add"),
            Some(ExplanationClass::RefusedDefinedEncoding),
            "{bytes:02x?}"
        );
    }
}

#[test]
fn repeated_prefix_groups_never_certify_a_defined_far_jump() {
    assert_eq!(one_refused(&[0x66, 0x66, 0xEA, 0, 0, 0, 0], "jmp"), None);
}

#[test]
fn the_installed_decoders_do_not_certify_illegal_lock_forms_as_defined() {
    for bytes in [
        &[0xF0, 0xEA, 0, 0, 0, 0, 0, 0][..],
        &[0xF0, 0x82, 0xC0, 0][..],
        &[0xF0, 0x82, 0x38, 0][..],
    ] {
        let primary = IcedDecoder.decode(bytes, base());
        let secondary = YaxpeaxDecoder.decode(bytes, base());
        let first = DecoderVerdict::of(primary.as_ref().map_err(|error| *error));
        let second = DecoderVerdict::of(secondary.as_ref().map_err(|error| *error));
        eprintln!("{bytes:02x?}: primary {first:?}; secondary {second:?}");
        let disagreement = Disagreement::builder()
            .address(base())
            .bytes(bytes.to_vec())
            .primary(first)
            .secondary(second)
            .build();

        assert_ne!(
            disagreement.explanation(),
            Some(ExplanationClass::RefusedDefinedEncoding)
        );
    }
}

#[test]
fn an_encoding_the_manual_leaves_undefined_that_one_decoder_accepts_is_explained() {
    // C6 /0 is MOV r/m8, imm8; C6 with another reg field is undefined, except C6 F8 which is XABORT.
    assert_eq!(
        one_refused(&[0xC6, 0xD8, 0x6D], "xabort"),
        Some(ExplanationClass::AcceptedUndefinedEncoding)
    );
    assert_eq!(
        one_refused(&[0xC6, 0xC8, 0x01], "mov"),
        Some(ExplanationClass::AcceptedUndefinedEncoding)
    );
}

#[test]
fn the_defined_forms_of_c6_are_not_excused() {
    assert_eq!(one_refused(&[0xC6, 0xC0, 0x01], "mov"), None);
    assert_eq!(one_refused(&[0xC6, 0xF8, 0x01], "xabort"), None);
}

#[test]
fn a_refusal_over_any_other_opcode_is_not_explained() {
    assert_eq!(one_refused(&[0x8B, 0xEC], "mov"), None);
    assert_eq!(one_refused(&[0x0F, 0x82, 0, 0, 0, 0], "jb"), None);
    assert_eq!(one_refused(&[0x66, 0x90], "xchg"), None);
}

#[test]
fn a_prefix_before_a_refused_opcode_does_not_hide_it() {
    assert_eq!(
        one_refused(&[0xF0, 0x82, 0x5E, 0x4B, 0x00], "add"),
        Some(ExplanationClass::RefusedDefinedEncoding)
    );
}

#[test]
fn two_instructions_of_different_lengths_with_different_mnemonics_are_not_explained() {
    let disagreement = Disagreement::builder()
        .address(base())
        .bytes(vec![0x82, 0x00, 0x00])
        .primary(decoded(2, "add"))
        .secondary(decoded(3, "sub"))
        .build();

    assert_eq!(disagreement.explanation(), None);
}

#[test]
fn the_classes_have_distinct_kebab_case_names() {
    let names: HashSet<&str> = ExplanationClass::ALL
        .iter()
        .map(|class| class.name())
        .collect();

    assert_eq!(names.len(), ExplanationClass::ALL.len());
    for class in ExplanationClass::ALL {
        assert_eq!(class.to_string(), class.name());
        assert!(
            class
                .name()
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '-'),
            "{class}"
        );
    }
}
