/// Where a declared function root was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffDeclarationSource {
    /// A defined primary symbol of function type or with a function auxiliary record.
    Symbol,
    /// A `CodeView` procedure record whose code span is bound to its section.
    CodeView,
    /// A defined primary symbol and a `CodeView` procedure that name the same section entry.
    SymbolAndCodeView,
}
