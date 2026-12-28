//! Prefix and opcode views used by instruction explanation rules.

use super::constants::{
    LEGACY_PREFIX_GROUPS, MODRM_ADDRESSING_MASK, MODRM_REGISTER_ADDRESSING, MODRM_REGISTER_MASK,
    MODRM_REGISTER_SHIFT, OPERAND_SIZE_PREFIX, TWO_BYTE_ESCAPE,
};

/// The prefixes and remaining opcode bytes of an instruction.
#[derive(Debug, Clone, Copy)]
pub(super) struct Encoding<'a> {
    from_opcode: &'a [u8],
    prefixes: &'a [u8],
}

impl<'a> Encoding<'a> {
    /// Separates the legacy prefixes from the remaining opcode bytes.
    pub(super) fn of(bytes: &'a [u8]) -> Self {
        let prefixes = bytes
            .iter()
            .take_while(|byte| {
                LEGACY_PREFIX_GROUPS
                    .iter()
                    .any(|group| group.contains(byte))
            })
            .count();
        Self {
            from_opcode: bytes.get(prefixes..).unwrap_or_default(),
            prefixes: bytes.get(..prefixes).unwrap_or_default(),
        }
    }

    /// Whether the legacy prefixes hold the operand-size override.
    pub(super) fn operand_size_override(&self) -> bool {
        self.prefixes.contains(&OPERAND_SIZE_PREFIX)
    }

    /// Requires at most one prefix per group and instruction-specific permission for every prefix.
    pub(super) fn prefixes_are_defined(&self, allowed: impl Fn(u8) -> bool) -> bool {
        self.prefixes.iter().copied().all(allowed)
            && LEGACY_PREFIX_GROUPS.iter().all(|group| {
                self.prefixes
                    .iter()
                    .filter(|prefix| group.contains(prefix))
                    .count()
                    <= 1
            })
    }

    /// Whether the one-byte instruction's addressing field selects memory.
    pub(super) fn one_byte_modrm_is_memory(&self) -> Option<bool> {
        self.one_byte_modrm()
            .map(|modrm| modrm & MODRM_ADDRESSING_MASK != MODRM_REGISTER_ADDRESSING)
    }

    /// The first opcode byte, when it is not the escape to the two-byte map.
    pub(super) fn one_byte_opcode(&self) -> Option<u8> {
        self.from_opcode
            .first()
            .copied()
            .filter(|opcode| *opcode != TWO_BYTE_ESCAPE)
    }

    /// The second opcode byte, when the first is the escape to the two-byte map.
    pub(super) fn two_byte_opcode(&self) -> Option<u8> {
        match self.from_opcode {
            [TWO_BYTE_ESCAPE, opcode, ..] => Some(*opcode),
            _ => None,
        }
    }

    /// The reg field of the `ModRM` byte that follows a one-byte opcode, when the bytes hold it.
    pub(super) fn one_byte_modrm_reg(&self) -> Option<u8> {
        self.one_byte_modrm()
            .map(|modrm| (modrm >> MODRM_REGISTER_SHIFT) & MODRM_REGISTER_MASK)
    }

    /// The `ModRM` byte that follows a one-byte opcode, when the bytes hold it.
    pub(super) fn one_byte_modrm(&self) -> Option<u8> {
        self.one_byte_opcode()?;
        self.from_opcode.get(1).copied()
    }
}
