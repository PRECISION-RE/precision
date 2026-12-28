/// General-purpose x86 register width in bits.
pub(super) const X86_GENERAL_REGISTER_BITS: u64 = 32;
/// x87 register width in bits.
pub(super) const X86_FLOAT_REGISTER_BITS: u64 = 80;
/// MMX register width in bits.
pub(super) const X86_MMX_REGISTER_BITS: u64 = 64;
/// XMM register width in bits.
pub(super) const X86_XMM_REGISTER_BITS: u64 = 128;
/// Last register index in the IA-32 x87, MMX and XMM banks.
pub(super) const X86_LAST_BANK_INDEX: u8 = 7;
