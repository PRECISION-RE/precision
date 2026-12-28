use precision_decoder::{DecodeError, Operand, OperandKind};
use yaxpeax_x86::protected_mode::{Instruction, Operand as LibraryOperand};

/// The operands of `instruction` as the library shows them, each with its kind.
///
/// A slot the library leaves empty is not an operand.
///
/// # Errors
///
/// [`DecodeError::Invalid`] for an operand of a kind this connector does not know, which a newer library could add:
/// the instruction is refused rather than shown with a wrong operand.
pub(crate) fn operands_of(instruction: &Instruction) -> Result<Vec<Operand>, DecodeError> {
    let mut operands = Vec::new();
    for position in 0..instruction.operand_count() {
        let operand = instruction.operand(position);
        if let Some(kind) = kind_of(&operand)? {
            operands.push(Operand::new(kind, operand.to_string()));
        }
    }
    Ok(operands)
}

/// What an operand is to a listing, `None` for an empty slot.
const fn kind_of(operand: &LibraryOperand) -> Result<Option<OperandKind>, DecodeError> {
    Ok(match operand {
        LibraryOperand::ImmediateI8 { .. }
        | LibraryOperand::ImmediateU8 { .. }
        | LibraryOperand::ImmediateI16 { .. }
        | LibraryOperand::ImmediateU16 { .. }
        | LibraryOperand::ImmediateI32 { .. }
        | LibraryOperand::ImmediateU32 { .. } => Some(OperandKind::Immediate),
        LibraryOperand::Register { .. }
        | LibraryOperand::RegisterMaskMerge { .. }
        | LibraryOperand::RegisterMaskMergeSae { .. }
        | LibraryOperand::RegisterMaskMergeSaeNoround { .. } => Some(OperandKind::Register),
        LibraryOperand::AbsoluteU16 { .. }
        | LibraryOperand::AbsoluteU32 { .. }
        | LibraryOperand::MemDeref { .. }
        | LibraryOperand::Disp { .. }
        | LibraryOperand::MemIndexScale { .. }
        | LibraryOperand::MemIndexScaleDisp { .. }
        | LibraryOperand::MemBaseIndexScale { .. }
        | LibraryOperand::MemBaseIndexScaleDisp { .. }
        | LibraryOperand::MemDerefMasked { .. }
        | LibraryOperand::DispMasked { .. }
        | LibraryOperand::MemIndexScaleMasked { .. }
        | LibraryOperand::MemIndexScaleDispMasked { .. }
        | LibraryOperand::MemBaseIndexScaleMasked { .. }
        | LibraryOperand::MemBaseIndexScaleDispMasked { .. } => Some(OperandKind::Memory),
        LibraryOperand::AbsoluteFarAddress { .. } => Some(OperandKind::BranchTarget),
        LibraryOperand::Nothing => None,
        _ => return Err(DecodeError::Invalid),
    })
}
