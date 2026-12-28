use object::LittleEndian;
use precision_coff::{CoffRelocationTarget, CoffRelocationTargetError, CoffSectionOffset};
use precision_pass_host::PassBudget;

use super::constants::REL32_FIELD_BYTES;
use super::instruction_relocations::field_start;
use crate::{CoffFlowError, CoffFlowExitDestination, CoffFlowInstruction, CoffRootedFlow};

/// What a relocated direct transfer resolves to.
pub(super) enum RelocatedDestination {
    /// A destination in the walked section, followed like an unrelocated transfer.
    Followed(CoffSectionOffset),
    /// A destination that leaves the rooted walk, with the ordinal of its relocation.
    Exit {
        /// Physical ordinal of the relocation that names the destination.
        ordinal: usize,
        /// Evaluated destination, or its absence.
        destination: CoffFlowExitDestination,
    },
}

/// The evaluated destination of a relocated direct transfer whose relocation is its operand field.
///
/// Returns `None` when the instruction does not carry exactly one 32-bit relative relocation at its operand.
/// In that case the transfer stays refused.
pub(super) fn relocated_destination(
    graph: &CoffRootedFlow<'_, '_, '_>,
    instruction: &CoffFlowInstruction<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<Option<RelocatedDestination>, CoffFlowError> {
    let [record] = instruction.relocations.as_slice() else {
        return Ok(None);
    };
    let end = u64::from(instruction.offset.get()) + u64::from(instruction.typed.length().get());
    if record.raw.typ.get(LittleEndian) != object::pe::IMAGE_REL_I386_REL32
        || field_start(record) + REL32_FIELD_BYTES != end
    {
        return Ok(None);
    }
    let destination = match graph.material.relocation_target(record, budget) {
        Ok(CoffRelocationTarget::SectionOffset { section, offset })
            if section == graph.section.index =>
        {
            return Ok(Some(RelocatedDestination::Followed(offset)));
        }
        Ok(CoffRelocationTarget::SectionOffset { section, offset }) => {
            CoffFlowExitDestination::SectionOffset { section, offset }
        }
        Err(CoffRelocationTargetError::Read(source)) => {
            return Err(CoffFlowError::from(source));
        }
        Err(CoffRelocationTargetError::UndefinedSymbol { .. }) => CoffFlowExitDestination::External,
        Ok(_) | Err(_) => CoffFlowExitDestination::Unresolved,
    };
    Ok(Some(RelocatedDestination::Exit {
        ordinal: record.ordinal,
        destination,
    }))
}
