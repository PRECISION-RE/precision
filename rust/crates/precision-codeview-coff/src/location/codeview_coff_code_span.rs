use crate::CodeViewCoffReadError;
use bon::Builder;
use precision_binary_model::{FileOffset, StageRange};
use precision_coff::{CoffSection, CoffSectionOffset};
use precision_function_bodies::FunctionBodyBacking;
use precision_pass_host::PassBudget;

/// Complete original executable backing for a recorded length, without extent qualification.
#[derive(Debug, Clone, Copy, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewCoffCodeSpan<'data> {
    pub(crate) section: CoffSection<'data>,
    pub(crate) offset: CoffSectionOffset,
    pub(crate) range: StageRange,
    pub(crate) bytes: &'data [u8],
}

impl<'data> CodeViewCoffCodeSpan<'data> {
    /// Complete original code-section evidence.
    pub const fn section(&self) -> CoffSection<'data> {
        self.section
    }
    /// Original section-relative offset of the first recorded byte.
    pub const fn section_offset(&self) -> CoffSectionOffset {
        self.offset
    }
    /// File-image range of the recorded length, whose length is the declared procedure length.
    pub const fn range(&self) -> StageRange {
        self.range
    }
    /// Original object-file position of the first recorded byte.
    pub fn start(&self) -> FileOffset {
        FileOffset::new(self.range.start().get())
    }
    /// Every original byte of the recorded length.
    pub const fn bytes(&self) -> &'data [u8] {
        self.bytes
    }

    /// Original file-image backing for the shared content witness, without extent promotion.
    ///
    /// # Errors
    /// Original cumulative pass refusal.
    pub fn body_backing(
        &self,
        budget: &mut PassBudget<'_>,
    ) -> Result<FunctionBodyBacking<'data>, CodeViewCoffReadError> {
        budget.checkpoint()?;
        budget.charge::<FunctionBodyBacking<'data>>(0)?;
        Ok(FunctionBodyBacking::builder()
            .range(self.range)
            .bytes(self.bytes)
            .build())
    }
}
