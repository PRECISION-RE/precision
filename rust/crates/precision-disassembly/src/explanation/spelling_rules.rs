//! Rules for a position at which two decoders read one instruction of one length and spell it differently.

use super::constants::DIRECT_FAR_JUMP_OPCODE;
use super::encoding::Encoding;
use super::explanation_class::ExplanationClass;

use super::constants::{
    BREAKPOINT_OPCODE, CONDITION_SYNONYMS, CONDITIONAL_STEMS, DIRECT_FAR_CALL_OPCODE, FAR_CALL_REG,
    FAR_JUMP_REG, GROUP_5_OPCODE, ICEBP_OPCODE, LOOP_STEM, LOOP_SYNONYMS, RESERVED_HINT_NOPS,
    SIZED_FORMS,
};

/// The class of the explanation of two spellings of one instruction, `None` when no rule relates them.
pub(super) fn explain_spelling(
    encoding: &Encoding<'_>,
    first: &str,
    second: &str,
) -> Option<ExplanationClass> {
    if condition_synonyms(first, second) {
        return Some(ExplanationClass::ConditionCodeSynonym);
    }
    if sized_form(encoding, first, second) {
        return Some(ExplanationClass::OperandSizeForm);
    }
    if interrupt_form(encoding, first, second) {
        return Some(ExplanationClass::InterruptForm);
    }
    if reserved_hint_nop(encoding, first, second) {
        return Some(ExplanationClass::ReservedHintNop);
    }
    if far_branch_form(encoding, first, second) {
        return Some(ExplanationClass::FarBranchForm);
    }
    None
}

/// Whether `first` and `second` are two different spellings from the same set, in either order.
fn is_pair(first: &str, second: &str, one: &str, other: &str) -> bool {
    (first == one && second == other) || (first == other && second == one)
}

/// Whether the mnemonics are two different names of one condition, of one family of instructions.
fn condition_synonyms(first: &str, second: &str) -> bool {
    if first == second {
        return false;
    }
    let synonyms_under = |stem: &str, groups: &[&[&str]]| match (
        first.strip_prefix(stem),
        second.strip_prefix(stem),
    ) {
        (Some(one), Some(other)) => groups
            .iter()
            .any(|group| group.contains(&one) && group.contains(&other)),
        _ => false,
    };
    CONDITIONAL_STEMS
        .iter()
        .any(|stem| synonyms_under(stem, &CONDITION_SYNONYMS))
        || synonyms_under(LOOP_STEM, &LOOP_SYNONYMS)
}

/// Whether generic and sized mnemonics match a sized opcode and its permitted operand size.
fn sized_form(encoding: &Encoding<'_>, first: &str, second: &str) -> bool {
    let Some(opcode) = encoding.one_byte_opcode() else {
        return false;
    };
    SIZED_FORMS
        .iter()
        .filter(|form| form.opcode == opcode)
        .any(|form| {
            let sized = format!("{}{}", form.base, form.operand.letter(encoding));
            is_pair(first, second, form.base, &sized)
        })
}

/// Whether the opcode is a fixed interrupt and the mnemonics are its own name and `int`.
fn interrupt_form(encoding: &Encoding<'_>, first: &str, second: &str) -> bool {
    match encoding.one_byte_opcode() {
        Some(BREAKPOINT_OPCODE) => is_pair(first, second, "int3", "int"),
        Some(ICEBP_OPCODE) => is_pair(first, second, "int1", "int"),
        _ => false,
    }
}

/// Whether the opcode is a reserved hint NOP and the mnemonics are `reservednop` and `nop`.
fn reserved_hint_nop(encoding: &Encoding<'_>, first: &str, second: &str) -> bool {
    encoding
        .two_byte_opcode()
        .is_some_and(|opcode| RESERVED_HINT_NOPS.contains(&opcode))
        && is_pair(first, second, "reservednop", "nop")
}

/// Whether the opcode is a far call or a far jump and the mnemonics are its near spelling and its far one.
fn far_branch_form(encoding: &Encoding<'_>, first: &str, second: &str) -> bool {
    match encoding.one_byte_opcode() {
        Some(DIRECT_FAR_CALL_OPCODE) => is_pair(first, second, "call", "callf"),
        Some(DIRECT_FAR_JUMP_OPCODE) => is_pair(first, second, "jmp", "jmpf"),
        Some(GROUP_5_OPCODE) => match encoding.one_byte_modrm_reg() {
            Some(FAR_CALL_REG) => is_pair(first, second, "call", "callf"),
            Some(FAR_JUMP_REG) => is_pair(first, second, "jmp", "jmpf"),
            _ => false,
        },
        _ => false,
    }
}
