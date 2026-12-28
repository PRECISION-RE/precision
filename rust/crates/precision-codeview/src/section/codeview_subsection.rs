use bon::Builder;
use precision_binary_model::FileOffset;
use precision_pass_host::PassBudget;

use super::CodeViewSubsectionKind;
use crate::{CodeViewReadError, CodeViewSymbols};

/// One complete physical C13 subsection, retaining its ignored/raw contents.
#[derive(Debug, Clone, Copy, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewSubsection<'data> {
    /// Exact original header position.
    pub offset: FileOffset,
    /// Exact original payload position.
    pub payload_offset: FileOffset,
    /// Complete raw discriminator.
    pub kind: CodeViewSubsectionKind,
    /// Original full header and payload, excluding alignment bytes.
    pub raw: &'data [u8],
    /// Original complete payload bytes.
    pub payload: &'data [u8],
    /// Original complete alignment bytes.
    pub padding: &'data [u8],
}

impl<'data> CodeViewSubsection<'data> {
    /// Symbol records from an active symbol subsection, under the original ledger.
    ///
    /// # Errors
    /// Cumulative pass stop.
    pub fn symbols(
        &self,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CodeViewSymbols<'data>>, CodeViewReadError> {
        budget.checkpoint()?;
        if self.kind != CodeViewSubsectionKind::SYMBOLS {
            return Ok(None);
        }
        CodeViewSymbols::from_span(self.payload, self.payload_offset, 0, budget).map(Some)
    }
}
