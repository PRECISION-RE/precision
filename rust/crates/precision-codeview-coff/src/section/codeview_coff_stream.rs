use bon::Builder;
use precision_codeview::{CodeViewScopeIndex, CodeViewSymbol};

use super::CodeViewCoffProcedureOutcome;

/// Every original record in one symbol stream, with separate scope and location evidence.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewCoffStream<'data> {
    pub(crate) records: Vec<CodeViewSymbol<'data>>,
    pub(crate) scopes: CodeViewScopeIndex<'data>,
    pub(crate) procedures: Vec<CodeViewCoffProcedureOutcome<'data>>,
}

impl<'data> CodeViewCoffStream<'data> {
    /// All original symbol records, including unknown and nonprocedure kinds.
    pub fn records(&self) -> &[CodeViewSymbol<'data>] {
        &self.records
    }
    /// Positional sequential scope outcomes and unmatched-end diagnostics.
    pub const fn scopes(&self) -> &CodeViewScopeIndex<'data> {
        &self.scopes
    }
    /// Every interpreted or refused original procedure record.
    pub fn procedures(&self) -> &[CodeViewCoffProcedureOutcome<'data>] {
        &self.procedures
    }
}

impl<'data> CodeViewCoffStream<'data> {
    /// The procedure outcomes of the stream, owned, so that their refusals move into the caller's own typed record.
    pub fn into_procedures(self) -> Vec<CodeViewCoffProcedureOutcome<'data>> {
        self.procedures
    }
}
