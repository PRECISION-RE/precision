use bon::Builder;

use super::CodeViewSequentialScope;
use crate::{CodeViewScopeReadError, CodeViewSymbol};

/// One retained scope opener and its sequential closure or exact refusal.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewScopeOutcome<'data> {
    /// Complete original scope-opening record.
    pub begin: CodeViewSymbol<'data>,
    /// Matched original closure or structured incomplete/mismatched outcome.
    pub sequential_scope: Result<CodeViewSequentialScope<'data>, CodeViewScopeReadError>,
}
