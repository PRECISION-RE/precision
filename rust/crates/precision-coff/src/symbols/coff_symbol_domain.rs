use object::SectionIndex;
use object::pe::{IMAGE_SYM_ABSOLUTE, IMAGE_SYM_DEBUG, IMAGE_SYM_UNDEFINED, SymbolSection};
use precision_binary_model::ByteCount;

/// Original section domain of a primary symbol, classified from its raw section number and value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffSymbolDomain {
    /// A defined section, with its one-based index.
    Section(SectionIndex),
    /// An external reference, with no section and no size.
    Undefined,
    /// An uninitialized common symbol whose value is its size.
    Common(ByteCount),
    /// A value that is not an address.
    Absolute,
    /// A debug symbol that has no section.
    Debug,
    /// A raw section number that no domain defines.
    Invalid(SymbolSection),
}

impl CoffSymbolDomain {
    /// The domain of a symbol with the raw `section` number and the raw `value`.
    #[must_use]
    pub fn classify(section: SymbolSection, value: u32) -> Self {
        match section {
            IMAGE_SYM_UNDEFINED if value == 0 => Self::Undefined,
            IMAGE_SYM_UNDEFINED => Self::Common(ByteCount::new(u64::from(value))),
            IMAGE_SYM_ABSOLUTE => Self::Absolute,
            IMAGE_SYM_DEBUG => Self::Debug,
            positive if positive.0 > 0 => usize::try_from(positive.0)
                .map_or(Self::Invalid(positive), |index| {
                    Self::Section(SectionIndex(index))
                }),
            invalid => Self::Invalid(invalid),
        }
    }
}

#[cfg(test)]
mod tests {
    use object::SectionIndex;
    use object::pe::{IMAGE_SYM_ABSOLUTE, IMAGE_SYM_DEBUG, IMAGE_SYM_UNDEFINED, SymbolSection};
    use precision_binary_model::ByteCount;

    use super::CoffSymbolDomain;

    #[test]
    fn zero_with_value_zero_is_undefined() {
        assert_eq!(
            CoffSymbolDomain::classify(IMAGE_SYM_UNDEFINED, 0),
            CoffSymbolDomain::Undefined
        );
    }

    #[test]
    fn zero_with_a_value_is_a_common_symbol_of_that_size() {
        assert_eq!(
            CoffSymbolDomain::classify(IMAGE_SYM_UNDEFINED, 8),
            CoffSymbolDomain::Common(ByteCount::new(8))
        );
    }

    #[test]
    fn minus_one_is_absolute_and_minus_two_is_debug() {
        assert_eq!(
            CoffSymbolDomain::classify(IMAGE_SYM_ABSOLUTE, 0),
            CoffSymbolDomain::Absolute
        );
        assert_eq!(
            CoffSymbolDomain::classify(IMAGE_SYM_DEBUG, 0),
            CoffSymbolDomain::Debug
        );
    }

    #[test]
    fn below_minus_two_is_invalid_with_its_raw_number() {
        let raw = SymbolSection(-3);
        assert_eq!(
            CoffSymbolDomain::classify(raw, 0),
            CoffSymbolDomain::Invalid(raw)
        );
    }

    #[test]
    fn a_positive_section_number_is_a_section_and_ignores_the_value() {
        assert_eq!(
            CoffSymbolDomain::classify(SymbolSection(7), 99),
            CoffSymbolDomain::Section(SectionIndex(7))
        );
    }
}
