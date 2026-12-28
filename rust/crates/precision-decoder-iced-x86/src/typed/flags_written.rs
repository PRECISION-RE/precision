use iced_x86::{Instruction, RflagsBits};
use precision_decoder::CpuFlags;

use crate::constants::FLAG_BITS;

/// Condition flags that the instruction modifies, read from the maintained x86 RFLAGS information.
///
/// A modified flag is one the instruction writes, sets, clears or leaves undefined.
/// Any of these ends a flag dependency that a predecessor path would otherwise cross.
pub(crate) fn flags_written_of(instruction: &Instruction) -> CpuFlags {
    let modified = instruction.rflags_modified();
    FLAG_BITS
        .iter()
        .filter(|(bit, _)| modified & bit != RflagsBits::NONE)
        .fold(CpuFlags::NONE, |written, (_, flag)| written.union(*flag))
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions};
    use precision_decoder::CpuFlags;

    use super::flags_written_of;

    /// Raw 32-bit x86 bytes of one instruction, decoded at address zero.
    fn flags_of(bytes: &[u8]) -> CpuFlags {
        let mut decoder = Decoder::with_ip(32, bytes, 0, DecoderOptions::NONE);
        let instruction = decoder.decode();
        flags_written_of(&instruction)
    }

    #[test]
    fn moves_write_no_condition_flag_and_compares_write_carry_and_zero() {
        assert_eq!(flags_of(&[0x89, 0x54, 0x24, 0x58]), CpuFlags::NONE);
        assert_eq!(flags_of(&[0x77, 0x1b]), CpuFlags::NONE);
        let compare = flags_of(&[0x83, 0xf9, 0x03]);
        assert!(compare.intersects(CpuFlags::CARRY));
        assert!(compare.intersects(CpuFlags::ZERO));
    }
}
