use bon::Builder;
use precision_coff::{CoffRelocationRecord, CoffSymbolRecord};

use super::CodeViewCoffCodeSpan;
use crate::CodeViewCoffReadError;

/// Exact original location-field targets and their separately admitted code backing.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewCoffLocation<'data> {
    pub(crate) offset_relocation: CoffRelocationRecord<'data>,
    pub(crate) segment_relocation: CoffRelocationRecord<'data>,
    pub(crate) offset_symbol: CoffSymbolRecord<'data>,
    pub(crate) segment_symbol: CoffSymbolRecord<'data>,
    pub(crate) code: Result<CodeViewCoffCodeSpan<'data>, CodeViewCoffReadError>,
}

impl<'data> CodeViewCoffLocation<'data> {
    /// Complete original section-relative relocation record.
    pub const fn offset_relocation(&self) -> CoffRelocationRecord<'data> {
        self.offset_relocation
    }
    /// Complete original segment-index relocation record.
    pub const fn segment_relocation(&self) -> CoffRelocationRecord<'data> {
        self.segment_relocation
    }
    /// Actual primary target of the section-relative field.
    pub const fn offset_symbol(&self) -> CoffSymbolRecord<'data> {
        self.offset_symbol
    }
    /// Actual primary target of the segment field.
    pub const fn segment_symbol(&self) -> CoffSymbolRecord<'data> {
        self.segment_symbol
    }
    /// Complete executable backing or its retained original source-domain refusal.
    pub const fn code(&self) -> &Result<CodeViewCoffCodeSpan<'data>, CodeViewCoffReadError> {
        &self.code
    }
}

impl<'data> CodeViewCoffLocation<'data> {
    /// The code span of the location or its refusal, owned, so that the refusal keeps its source chain.
    ///
    /// # Errors
    /// The [`CodeViewCoffReadError`] that refused the location.
    pub fn into_code(self) -> Result<CodeViewCoffCodeSpan<'data>, CodeViewCoffReadError> {
        self.code
    }
}
