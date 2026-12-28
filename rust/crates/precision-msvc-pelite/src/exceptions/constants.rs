/// `FuncInfo` compiler signature occupies the low 29 bits.
pub(super) const MAGIC_MASK: u32 = 0x1fff_ffff;
/// BBT flags begin above the compiler signature.
pub(super) const BBT_SHIFT: u32 = 29;
/// VC6 absolute `FuncInfo` generation.
pub(super) const VC6_MAGIC: u32 = 0x1993_0520;
/// VC7 absolute `FuncInfo` generation.
pub(super) const VC7_MAGIC: u32 = 0x1993_0521;
/// VC8 absolute `FuncInfo` generation.
pub(super) const VC8_MAGIC: u32 = 0x1993_0522;
/// Common header excludes the later expected-type pointer and flags.
pub(super) const VC6_HEADER_BYTES: usize = 28;
/// VC7 appends the expected-type pointer.
pub(super) const VC7_HEADER_BYTES: usize = 32;
