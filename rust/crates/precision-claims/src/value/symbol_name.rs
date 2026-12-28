use precision_bounded_text::{BoundedText, TextKind, TextShape};

use super::constants::MAX_SYMBOL_NAME_BYTES;

/// Kind of bounded text held by a symbol name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolNameKind {}

impl TextKind for SymbolNameKind {
    const LABEL: &'static str = "symbol name";
    const MAX_BYTES: usize = MAX_SYMBOL_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Name of a program element, on one line and bounded in length.
pub type SymbolName = BoundedText<SymbolNameKind>;
