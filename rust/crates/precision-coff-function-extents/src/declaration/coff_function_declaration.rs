use object::{SectionIndex, SymbolIndex};
use precision_coff::CoffSectionOffset;

use super::CoffDeclarationSource;

/// A declared function root, read from a symbol, from a `CodeView` procedure, or from both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoffFunctionDeclaration {
    /// Original one-based section that holds the declared entry.
    pub section: SectionIndex,
    /// Section-relative offset of the declared entry.
    pub entry: CoffSectionOffset,
    /// Primary symbol table index of the declaring symbol, when a symbol declares the root.
    pub symbol: Option<SymbolIndex>,
    /// Declared code length of the `CodeView` procedure, the original `proc_len` field, when one declares it.
    pub length: Option<u64>,
    /// Which original records declare the root.
    pub source: CoffDeclarationSource,
}
