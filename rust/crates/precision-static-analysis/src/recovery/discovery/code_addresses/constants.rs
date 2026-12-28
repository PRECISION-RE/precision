/// Most slots on each side of one that tell what the run of slots holds.
pub(super) const MOST_NEIGHBOURS: u64 = 16;

/// Fewest neighbours inside known code that refute a slot; one can be a number beside an address.
pub(super) const FEWEST_INNER_NEIGHBOURS: usize = 2;

/// Distance between the slots of a run.
pub(super) const SLOT_DISTANCE: u64 = size_of::<u32>() as u64;

/// Bytes of one stored 32-bit address, which is also its alignment.
pub(super) const ADDRESS_BYTES: usize = size_of::<u32>();

/// Fewest printable bytes in a row, zero excluded, that make a stored value a piece of single-byte text.
pub(super) const TEXT_RUN_BYTES: usize = 6;

/// Fewest printable two-byte characters in a row that make a stored value a piece of wide text.
pub(super) const WIDE_TEXT_RUN_CHARACTERS: usize = 4;

/// Enclosing level of an outermost exception scope: `-1` in the frames of format 3, `-2` in those of format 4.
pub(super) const OUTERMOST_SCOPE_LEVELS: [u32; 2] = [0xffff_ffff, 0xffff_fffe];
