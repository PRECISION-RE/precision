use bon::Builder;
use ms_codeview::parser::Parser;
use precision_binary_model::{ByteCount, FileOffset};
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBound;

use super::{CodeViewFormat, CodeViewSubsections};
use crate::{CodeViewReadError, CodeViewSymbols};

/// Complete original debug-section bytes and their actual file origin.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewDebugSection<'data> {
    bytes: &'data [u8],
    origin: FileOffset,
    format: CodeViewFormat,
}

impl<'data> CodeViewDebugSection<'data> {
    /// Reach declarations for complete section framing, symbols and scopes.
    #[must_use]
    pub fn resource_declarations() -> precision_resource_bounds::BoundDeclarations {
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(
            ResourceBound::InputSize,
            precision_resource_bounds::BoundRole::Attestation,
        );
        declarations
    }

    /// Bind a complete original span and classify its maintained signature.
    ///
    /// # Errors
    /// Original signature/span refusal or cumulative pass stop.
    pub fn parse(
        bytes: &'data [u8],
        origin: FileOffset,
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, CodeViewReadError> {
        budget.checkpoint()?;
        budget
            .context()
            .check_bound(ResourceBound::InputSize, bytes.len() as u64)?;
        origin
            .get()
            .checked_add(bytes.len() as u64)
            .ok_or(CodeViewReadError::SpanOverflow {
                offset: origin,
                size: ByteCount::new(bytes.len() as u64),
            })?;
        let signature =
            Parser::new(bytes)
                .u32()
                .map_err(|source| CodeViewReadError::Signature {
                    offset: origin,
                    source,
                })?;
        let format = CodeViewFormat::from_signature(signature)
            .ok_or(CodeViewReadError::UnsupportedSignature { signature })?;
        budget.charge::<Self>(0)?;
        Ok(Self::builder()
            .bytes(bytes)
            .origin(origin)
            .format(format)
            .build())
    }

    /// Actual original section layout.
    pub const fn format(&self) -> CodeViewFormat {
        self.format
    }

    /// Complete original signature, payload and alignment bytes.
    pub const fn bytes(&self) -> &'data [u8] {
        self.bytes
    }

    /// Original C13 subsection cursor; direct-stream layouts have no subsections.
    ///
    /// # Errors
    /// Cumulative pass stop.
    pub fn subsections(
        &self,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CodeViewSubsections<'data>>, CodeViewReadError> {
        budget.checkpoint()?;
        if self.format != CodeViewFormat::C13 {
            return Ok(None);
        }
        budget.charge::<CodeViewSubsections<'data>>(0)?;
        Ok(Some(
            CodeViewSubsections::builder()
                .bytes(self.bytes)
                .origin(self.origin)
                .index(size_of::<u32>())
                .build(),
        ))
    }

    /// Original C7/C11 symbol stream; C13 symbols belong to actual subsections.
    ///
    /// # Errors
    /// Cumulative pass stop.
    pub fn symbols(
        &self,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CodeViewSymbols<'data>>, CodeViewReadError> {
        budget.checkpoint()?;
        if self.format == CodeViewFormat::C13 {
            return Ok(None);
        }
        CodeViewSymbols::from_span(self.bytes, self.origin, size_of::<u32>(), budget).map(Some)
    }
}
