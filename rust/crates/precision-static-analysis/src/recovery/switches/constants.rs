/// Most instructions one search reads, on every path together; a longer way is refused.
pub(super) const MAX_PATH_INSTRUCTIONS: usize = 1024;

/// Bytes of one slot of an address table.
pub(super) const SLOT_BYTES: u64 = size_of::<u32>() as u64;
