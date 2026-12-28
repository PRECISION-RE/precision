use bon::Builder;
use precision_codeview::CodeViewSymbol;

use super::CodeViewCoffProcedure;
use crate::CodeViewCoffReadError;

/// One original procedure record with its interpreted relation or native refusal.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewCoffProcedureOutcome<'data> {
    pub(crate) symbol: CodeViewSymbol<'data>,
    pub(crate) procedure: Result<CodeViewCoffProcedure<'data>, CodeViewCoffReadError>,
}

impl<'data> CodeViewCoffProcedureOutcome<'data> {
    /// Complete original procedure record, including unsupported layouts.
    pub const fn symbol(&self) -> CodeViewSymbol<'data> {
        self.symbol
    }
    /// Complete interpreted result or native refusal.
    pub const fn procedure(&self) -> &Result<CodeViewCoffProcedure<'data>, CodeViewCoffReadError> {
        &self.procedure
    }
}

impl<'data> CodeViewCoffProcedureOutcome<'data> {
    /// The procedure or its refusal, owned, so that the refusal keeps its source chain.
    ///
    /// # Errors
    /// The [`CodeViewCoffReadError`] that refused the procedure.
    pub fn into_procedure(self) -> Result<CodeViewCoffProcedure<'data>, CodeViewCoffReadError> {
        self.procedure
    }
}
