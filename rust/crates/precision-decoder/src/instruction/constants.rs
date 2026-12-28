//! Limits of the model of a decoded instruction.

/// Most bytes of a mnemonic; the longest mnemonics of the instruction set extensions have fewer than twenty.
pub(super) const MAX_MNEMONIC_BYTES: usize = 32;

/// Admitted values added to an inclusive bound to count the values below it.
pub(super) const INCLUSIVE_BOUND_STEP: u64 = 1;
