use precision_coff::CoffSectionOffset;

use super::CoffExtentVerdict;
use crate::{CoffDeclarationSource, CoffExtentWitness};

/// One declared function root with its witness and its verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoffFunctionExtent {
    /// Object identity and section that the extent was derived from.
    pub witness: CoffExtentWitness,
    /// Section-relative offset of the declared entry.
    pub entry: CoffSectionOffset,
    /// Which original records declare the root.
    pub source: CoffDeclarationSource,
    /// Declared code length of the `CodeView` procedure, when one declares the root.
    pub declared_length: Option<u64>,
    /// Qualified body, or every cause that refuses it.
    pub verdict: CoffExtentVerdict,
}
