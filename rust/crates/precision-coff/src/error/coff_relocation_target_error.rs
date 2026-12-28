use object::pe::SymbolSection;
use object::{SectionIndex, SymbolIndex};
use precision_binary_model::ByteCount;

use crate::CoffReadError;

/// Exact refusal of one relocation target, distinct from a malformed object or a stopped pass.
#[derive(Debug, thiserror::Error)]
pub enum CoffRelocationTargetError {
    /// The object could not supply the symbol or section the relocation names, or the pass stopped.
    #[error("the object could not supply the relocation target")]
    Read(#[from] CoffReadError),
    /// The material is a short import, which has neither object symbols nor object sections.
    #[error("COFF relocation target {symbol:?} is in a short import")]
    ImportMaterial {
        /// Original raw table index the relocation names.
        symbol: SymbolIndex,
    },
    /// The primary symbol is an unresolved external declaration.
    #[error("COFF symbol {symbol:?} is undefined")]
    UndefinedSymbol {
        /// Original raw table index of the primary symbol.
        symbol: SymbolIndex,
    },
    /// The primary symbol is an uninitialized common symbol.
    #[error("COFF symbol {symbol:?} is a common symbol of {size:?}")]
    CommonSymbol {
        /// Original raw table index of the primary symbol.
        symbol: SymbolIndex,
        /// Original common-symbol size.
        size: ByteCount,
    },
    /// The primary symbol is an absolute value, which is not an address.
    #[error("COFF symbol {symbol:?} is absolute")]
    AbsoluteSymbol {
        /// Original raw table index of the primary symbol.
        symbol: SymbolIndex,
    },
    /// The primary symbol is a debug symbol that has no section.
    #[error("COFF symbol {symbol:?} is a debug symbol")]
    DebugSymbol {
        /// Original raw table index of the primary symbol.
        symbol: SymbolIndex,
    },
    /// The primary symbol names a raw section number that no domain defines.
    #[error("COFF symbol {symbol:?} names the invalid section {section:?}")]
    InvalidSymbolSection {
        /// Original raw table index of the primary symbol.
        symbol: SymbolIndex,
        /// Original raw section number.
        section: SymbolSection,
    },
    /// A section involved in the relocation has a nonzero header address, which the offset model does not admit.
    #[error("COFF section {section:?} has the nonzero address {address:#x}")]
    NonzeroSectionAddress {
        /// Original one-based section whose header holds the address.
        section: SectionIndex,
        /// Original header virtual address.
        address: u32,
    },
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use object::SymbolIndex;

    use super::CoffRelocationTargetError;
    use crate::CoffReadError;

    #[test]
    fn a_read_refusal_keeps_the_read_error_as_its_immediate_source() {
        let error = CoffRelocationTargetError::from(CoffReadError::SymbolIndex {
            index: SymbolIndex(9),
        });

        let source = error
            .source()
            .and_then(|source| source.downcast_ref::<CoffReadError>());
        assert!(matches!(
            source,
            Some(CoffReadError::SymbolIndex { index }) if index.0 == 9
        ));
    }
}
