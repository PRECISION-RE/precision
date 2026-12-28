use std::cell::RefCell;

use iced_x86::{Formatter, Instruction, IntelFormatter, OpKind};
use precision_decoder::{DecodeError, Operand, OperandKind};

thread_local! {
    /// The formatter of the thread: it holds state, and building one costs more than formatting an operand.
    static FORMATTER: RefCell<IntelFormatter> = RefCell::new(IntelFormatter::new());
}

/// The operands of `instruction` as the Intel formatter shows them, each with its kind.
///
/// # Errors
///
/// [`DecodeError::Invalid`] when the formatter cannot show an operand of an instruction it decoded.
pub(crate) fn operands_of(instruction: &Instruction) -> Result<Vec<Operand>, DecodeError> {
    FORMATTER.with_borrow_mut(|formatter| {
        let count = formatter.operand_count(instruction);
        let mut operands = Vec::with_capacity(count as usize);
        for position in 0..count {
            let mut text = String::new();
            formatter
                .format_operand(instruction, &mut text, position)
                .map_err(|_| DecodeError::Invalid)?;
            let kind = formatter
                .get_instruction_operand(instruction, position)
                .map_err(|_| DecodeError::Invalid)?
                .map_or(OperandKind::Memory, |index| {
                    kind_of(instruction.op_kind(index))
                });
            operands.push(Operand::new(kind, text));
        }
        Ok(operands)
    })
}

/// What an operand of `kind` is to a listing.
const fn kind_of(kind: OpKind) -> OperandKind {
    match kind {
        OpKind::Register => OperandKind::Register,
        OpKind::NearBranch16
        | OpKind::NearBranch32
        | OpKind::NearBranch64
        | OpKind::FarBranch16
        | OpKind::FarBranch32 => OperandKind::BranchTarget,
        OpKind::Immediate8
        | OpKind::Immediate8_2nd
        | OpKind::Immediate16
        | OpKind::Immediate32
        | OpKind::Immediate64
        | OpKind::Immediate8to16
        | OpKind::Immediate8to32
        | OpKind::Immediate8to64
        | OpKind::Immediate32to64 => OperandKind::Immediate,
        OpKind::MemorySegSI
        | OpKind::MemorySegESI
        | OpKind::MemorySegRSI
        | OpKind::MemorySegDI
        | OpKind::MemorySegEDI
        | OpKind::MemorySegRDI
        | OpKind::MemoryESDI
        | OpKind::MemoryESEDI
        | OpKind::MemoryESRDI
        | OpKind::Memory => OperandKind::Memory,
    }
}
