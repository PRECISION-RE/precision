use bon::Builder;
use ms_codeview::{
    parser::Parser,
    syms::{SymHeader, SymKind},
};
use precision_binary_model::{ByteCount, FileOffset};
use precision_pass_host::PassBudget;

use super::CodeViewSymbol;
use crate::CodeViewReadError;

/// Fallible physical symbol traversal; malformed tails cannot become exhaustion.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewSymbols<'data> {
    bytes: &'data [u8],
    origin: FileOffset,
    index: usize,
}

impl<'data> CodeViewSymbols<'data> {
    pub(crate) fn from_span(
        bytes: &'data [u8],
        origin: FileOffset,
        index: usize,
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, CodeViewReadError> {
        budget.charge::<Self>(0)?;
        Ok(Self::builder()
            .bytes(bytes)
            .origin(origin)
            .index(index)
            .build())
    }

    /// Read complete original header/payload before advancing the original position.
    ///
    /// # Errors
    /// Original symbol header/length/payload refusal or pass stop.
    pub fn next_symbol(
        &mut self,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CodeViewSymbol<'data>>, CodeViewReadError> {
        budget.checkpoint()?;
        let tail = self
            .bytes
            .get(self.index..)
            .ok_or(CodeViewReadError::SpanOverflow {
                offset: self.origin,
                size: ByteCount::new(self.index as u64),
            })?;
        if tail.is_empty() {
            return Ok(None);
        }
        let offset = FileOffset::new(self.origin.get().checked_add(self.index as u64).ok_or(
            CodeViewReadError::SpanOverflow {
                offset: self.origin,
                size: ByteCount::new(self.index as u64),
            },
        )?);
        let mut parser = Parser::new(tail);
        let header = parser
            .get::<SymHeader>()
            .map_err(|source| CodeViewReadError::SymbolHeader { offset, source })?;
        let length = header.len.get();
        let payload_length = usize::from(length)
            .checked_sub(size_of::<u16>())
            .ok_or(CodeViewReadError::SymbolLength { offset, length })?;
        let payload =
            parser
                .bytes(payload_length)
                .map_err(|source| CodeViewReadError::SymbolPayload {
                    offset,
                    size: ByteCount::new(payload_length as u64),
                    source,
                })?;
        let consumed = tail.len() - parser.len();
        let raw = tail
            .get(..consumed)
            .ok_or(CodeViewReadError::SpanOverflow {
                offset,
                size: ByteCount::new(consumed as u64),
            })?;
        budget.charge::<CodeViewSymbol<'data>>(0)?;
        let symbol = CodeViewSymbol::builder()
            .offset(offset)
            .kind(SymKind(header.kind.get()))
            .raw(raw)
            .payload(payload)
            .build();
        self.index = self
            .index
            .checked_add(consumed)
            .ok_or(CodeViewReadError::SpanOverflow {
                offset,
                size: ByteCount::new(consumed as u64),
            })?;
        Ok(Some(symbol))
    }
}
