/// Ordered original COFF section coordinate, including raw invalid association indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CoffSectionIndex(usize);

impl CoffSectionIndex {
    /// Preserve the original section coordinate without interpreting zero as a valid section.
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Complete raw section index.
    pub const fn get(self) -> usize {
        self.0
    }

    /// Native reader coordinate, preserving its exact numerical value.
    pub const fn native(self) -> object::SectionIndex {
        object::SectionIndex(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_source_indices_preserve_the_complete_native_domain() {
        for index in [0, 1, usize::MAX] {
            let coordinate = CoffSectionIndex::new(index);
            assert_eq!(coordinate.get(), index);
            assert_eq!(coordinate.native(), object::SectionIndex(index));
        }
        assert!(CoffSectionIndex::new(0) < CoffSectionIndex::new(1));
        assert!(CoffSectionIndex::new(1) < CoffSectionIndex::new(usize::MAX));
    }
}
