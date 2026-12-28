use precision_binary_model::{X86Register32, X86SegmentRegister};
use precision_decoder::{AbsoluteRegisterStore, RegisterAddress, TypedInstruction};

use crate::seh::SEH_X86_TRY_LEVEL_OFFSET;

/// The store of a register to the absolute FS:0 address, which installs the exception registration.
pub(super) fn fs_zero_store(instruction: &TypedInstruction) -> Option<AbsoluteRegisterStore> {
    instruction
        .absolute_register_store()
        .filter(|store| store.segment == X86SegmentRegister::Fs && store.offset == 0)
}

/// The try-level displacement of a registration stored from the EBP-based address `previous` assigns.
pub(super) fn try_level_displacement(
    previous: Option<RegisterAddress>,
    store: AbsoluteRegisterStore,
) -> Option<i32> {
    let assignment = previous.filter(|assignment| {
        assignment.base == X86Register32::Ebp && assignment.destination == store.value_register
    })?;
    assignment
        .displacement
        .checked_add(SEH_X86_TRY_LEVEL_OFFSET)
}
