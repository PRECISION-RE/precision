use bon::Builder;
use ms_codeview::parser::Parser;
use precision_binary_model::{ByteCount, FileOffset};
use precision_pass_host::PassBudget;

use super::constants::SUBSECTION_ALIGNMENT;
use super::{CodeViewSubsection, CodeViewSubsectionKind};
use crate::CodeViewReadError;

/// Checked physical C13 subsection traversal.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewSubsections<'data> {
    bytes: &'data [u8],
    origin: FileOffset,
    index: usize,
}

impl<'data> CodeViewSubsections<'data> {
    /// Read the complete original header, payload and alignment before advancing.
    ///
    /// # Errors
    /// Original header/payload/padding refusal or cumulative pass stop.
    pub fn next_subsection(
        &mut self,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CodeViewSubsection<'data>>, CodeViewReadError> {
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
        let kind = parser
            .u32()
            .map_err(|source| CodeViewReadError::SubsectionHeader { offset, source })?;
        let length = parser
            .u32()
            .map_err(|source| CodeViewReadError::SubsectionHeader { offset, source })?;
        let payload_offset = FileOffset::new(
            offset
                .get()
                .checked_add((tail.len() - parser.len()) as u64)
                .ok_or(CodeViewReadError::SpanOverflow {
                    offset,
                    size: ByteCount::new(u64::from(length)),
                })?,
        );
        let payload = parser.bytes(length as usize).map_err(|source| {
            CodeViewReadError::SubsectionPayload {
                offset,
                size: ByteCount::new(u64::from(length)),
                source,
            }
        })?;
        let raw_size = tail.len() - parser.len();
        let padding_size =
            (SUBSECTION_ALIGNMENT - length as usize % SUBSECTION_ALIGNMENT) % SUBSECTION_ALIGNMENT;
        let padding =
            parser
                .bytes(padding_size)
                .map_err(|source| CodeViewReadError::SubsectionPadding {
                    offset,
                    size: ByteCount::new(padding_size as u64),
                    source,
                })?;
        let consumed = tail.len() - parser.len();
        let raw = tail
            .get(..raw_size)
            .ok_or(CodeViewReadError::SpanOverflow {
                offset,
                size: ByteCount::new(raw_size as u64),
            })?;
        budget.charge::<CodeViewSubsection<'data>>(0)?;
        let subsection = CodeViewSubsection::builder()
            .offset(offset)
            .payload_offset(payload_offset)
            .kind(CodeViewSubsectionKind(kind))
            .raw(raw)
            .payload(payload)
            .padding(padding)
            .build();
        self.index = self
            .index
            .checked_add(consumed)
            .ok_or(CodeViewReadError::SpanOverflow {
                offset,
                size: ByteCount::new(consumed as u64),
            })?;
        Ok(Some(subsection))
    }
}
