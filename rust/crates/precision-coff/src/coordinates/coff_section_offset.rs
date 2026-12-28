/// Original offset within one COFF section, distinct from file or loaded image addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CoffSectionOffset(u32);

impl CoffSectionOffset {
    /// Raw original 32-bit section-relative coordinate.
    pub const fn new(offset: u32) -> Self {
        Self(offset)
    }

    /// Original section-relative coordinate, without a file/runtime conversion.
    pub const fn get(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_section_offset_domain_preserves_original_bits() {
        for offset in [0, 1, u32::MAX] {
            assert_eq!(CoffSectionOffset::new(offset).get(), offset);
        }
        assert!(CoffSectionOffset::new(0) < CoffSectionOffset::new(u32::MAX));
    }
}
