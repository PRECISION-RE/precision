/// Import descriptor offset exceeds the relative address space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("descriptor {index} of the import table at {table_rva:#x} lies beyond the address space")]
pub(in crate::directories) struct DescriptorBeyondAddressSpace {
    pub(in crate::directories) table_rva: u32,
    pub(in crate::directories) index: usize,
}
