/// A semantic token at an absolute position of a document.
///
/// Lines and columns are zero-based, and columns and lengths count UTF-16 code units, which is the position
/// encoding LSP 3.18 defaults to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticToken {
    /// Zero-based line.
    pub line: u32,
    /// Zero-based column of the first code unit.
    pub start: u32,
    /// Length in code units.
    pub length: u32,
    /// Index into the legend's token types.
    pub token_type: u32,
    /// Bit set over the legend's token modifiers.
    pub modifiers: u32,
}
