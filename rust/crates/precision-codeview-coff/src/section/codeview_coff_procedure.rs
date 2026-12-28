use bon::Builder;
use precision_codeview::CodeViewProcedure;

use crate::{CodeViewCoffLocation, CodeViewCoffReadError};

/// Original interpreted procedure with independently retained location admission.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewCoffProcedure<'data> {
    pub(crate) original: CodeViewProcedure<'data>,
    pub(crate) location: Result<CodeViewCoffLocation<'data>, CodeViewCoffReadError>,
}

impl<'data> CodeViewCoffProcedure<'data> {
    /// Complete original interpreted procedure fields and raw record.
    pub const fn original(&self) -> &CodeViewProcedure<'data> {
        &self.original
    }
    /// Original field relation or its exact source admission refusal.
    pub const fn location(&self) -> &Result<CodeViewCoffLocation<'data>, CodeViewCoffReadError> {
        &self.location
    }
}

impl<'data> CodeViewCoffProcedure<'data> {
    /// The location of the procedure or its refusal, owned, so that the refusal keeps its source chain.
    ///
    /// # Errors
    /// The [`CodeViewCoffReadError`] that refused the location.
    pub fn into_location(self) -> Result<CodeViewCoffLocation<'data>, CodeViewCoffReadError> {
        self.location
    }
}
