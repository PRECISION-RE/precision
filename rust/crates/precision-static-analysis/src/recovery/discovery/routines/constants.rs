/// Most instructions one check decodes; a longer routine is judged on that many.
pub(super) const MAX_CHECKED_INSTRUCTIONS: usize = 512;

/// Most instructions read of a called routine to tell whether it prepares the frame of its caller.
pub(super) const MAX_HELPER_INSTRUCTIONS: usize = 64;

/// Most bytes of filler that a jump skips to align what follows it.
pub(super) const MAX_SKIPPED_FILLER: u64 = 64;

/// Functions read on each side of an address to tell which registers a function there keeps.
pub(super) const WITNESSES_ON_A_SIDE: usize = 16;

/// Fewest functions that can show that a register is not kept.
///
/// A small program has a few routines of its runtime that write registers their callers do not need.
pub(super) const FEWEST_WITNESSES: usize = 16;

/// Most entries kept for a routine whose knowledge can give it support later.
pub(super) const MAX_AWAITED_ENTRIES: usize = 32;

/// Bytes the frame register takes on the stack.
pub(super) const SAVED_REGISTER_BYTES: i32 = 4;

/// Breakpoint byte the linker puts between functions.
pub(super) const BREAKPOINT_FILLER: u8 = 0xcc;

/// One-byte no-operation some assemblers and compilers put between functions.
pub(super) const NO_OPERATION_FILLER: u8 = 0x90;

/// Length of a jump with a one-byte displacement.
pub(super) const SHORT_JUMP_BYTES: usize = 2;

/// Bytes of one slot of an address table.
pub(super) const SLOT_BYTES: usize = size_of::<u32>();

/// Alignment that compilers give to the functions they separate with filler.
pub(in crate::recovery) const FUNCTION_ALIGNMENT: u64 = 16;
