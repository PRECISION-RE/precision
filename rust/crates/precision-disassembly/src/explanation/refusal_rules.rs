//! Rules for a position at which one decoder read an instruction and the other none.

use super::constants::{
    ADDRESS_SIZE_PREFIX, DIRECT_FAR_JUMP_OPCODE, GROUP_1_ALIAS_OPCODE, GROUP_1_COMPARE_REGISTER,
    LOCK_PREFIX, MOVE_IMMEDIATE_BYTE_OPCODE, OPERAND_SIZE_PREFIX, SEGMENT_OVERRIDE_PREFIXES,
    TRANSACTION_ABORT_MODRM,
};
use super::encoding::Encoding;
use super::explanation_class::ExplanationClass;

/// The class of the explanation of a position where one decoder read an instruction and the other none.
pub(super) fn explain_refusal(encoding: &Encoding<'_>) -> Option<ExplanationClass> {
    if defined_form_prefixes(encoding) {
        return Some(ExplanationClass::RefusedDefinedEncoding);
    }
    if encoding.one_byte_opcode() == Some(MOVE_IMMEDIATE_BYTE_OPCODE)
        && encoding.one_byte_modrm_reg().is_some_and(|reg| reg != 0)
        && encoding.one_byte_modrm() != Some(TRANSACTION_ABORT_MODRM)
    {
        return Some(ExplanationClass::AcceptedUndefinedEncoding);
    }
    None
}

/// Requires defined prefixes for the particular far-jump or group-1 operand form.
fn defined_form_prefixes(encoding: &Encoding<'_>) -> bool {
    match encoding.one_byte_opcode() {
        Some(DIRECT_FAR_JUMP_OPCODE) => {
            encoding.prefixes_are_defined(|prefix| prefix == OPERAND_SIZE_PREFIX)
        }
        Some(GROUP_1_ALIAS_OPCODE) => {
            let Some(memory) = encoding.one_byte_modrm_is_memory() else {
                return false;
            };
            let lockable =
                memory && encoding.one_byte_modrm_reg() != Some(GROUP_1_COMPARE_REGISTER);
            encoding.prefixes_are_defined(|prefix| {
                prefix == OPERAND_SIZE_PREFIX
                    || (memory
                        && (prefix == ADDRESS_SIZE_PREFIX
                            || SEGMENT_OVERRIDE_PREFIXES.contains(&prefix)))
                    || (lockable && prefix == LOCK_PREFIX)
            })
        }
        _ => false,
    }
}
