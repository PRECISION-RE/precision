/// The import address table of a module reaches beyond the 32-bit address space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "slot {index} of the import address table at {first_thunk:#x} lies beyond the address space"
)]
pub(in crate::directories) struct SlotBeyondAddressSpace {
    pub(in crate::directories) first_thunk: u32,
    pub(in crate::directories) index: u32,
}
