use super::CodeViewItemId;

/// Original procedure reference domain selected by the actual record kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeViewProcedureReference {
    /// Original TPI/primitive type reference.
    Type(ms_codeview::types::TypeIndex),
    /// Original IPI item reference.
    Item(CodeViewItemId),
}
