/// Bytes of the relative displacement that a 32-bit direct transfer carries at the end of its encoding.
pub(super) const REL32_FIELD_BYTES: u64 = 4;

/// Fallthrough instructions a guard's flags may cross between its compare and its branch.
pub(super) const FLAG_PATH_STEPS: usize = 8;
