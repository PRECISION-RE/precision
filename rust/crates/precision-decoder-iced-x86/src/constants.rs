use iced_x86::RflagsBits;
use precision_decoder::CpuFlags;

/// Protected-mode instruction encoding width.
pub(crate) const PROTECTED_MODE_BITNESS: u32 = 32;
/// Width of a Win32 near pointer in bytes.
pub(crate) const X86_POINTER_BYTES: u32 = 4;
/// Scale of a byte-sized table index, the only scale a byte table index admits.
pub(crate) const X86_BYTE_SCALE: u32 = 1;
/// The RFLAGS bits that the maintained x86 information reports, each with its typed flag.
pub(crate) const FLAG_BITS: [(u32, CpuFlags); 6] = [
    (RflagsBits::CF, CpuFlags::CARRY),
    (RflagsBits::PF, CpuFlags::PARITY),
    (RflagsBits::AF, CpuFlags::AUXILIARY_CARRY),
    (RflagsBits::ZF, CpuFlags::ZERO),
    (RflagsBits::SF, CpuFlags::SIGN),
    (RflagsBits::OF, CpuFlags::OVERFLOW),
];
