use bon::Builder;

use crate::CodeViewSymbol;

/// Sequential nesting evidence among supplied records, without link-field qualification.
#[derive(Debug, Clone, Copy, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewSequentialScope<'data> {
    /// Complete original scope-opening record.
    pub begin: CodeViewSymbol<'data>,
    /// Complete original scope-closing record.
    pub end: CodeViewSymbol<'data>,
    /// Enclosing original scope opener when present.
    pub parent: Option<CodeViewSymbol<'data>>,
}
