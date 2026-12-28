use bon::Builder;
use ms_codeview::syms::{OffsetSegment, ProcFixed, SymHeader};
use precision_binary_model::{ByteCount, FileOffset};
use precision_pass_host::PassBudget;

use super::item_id_procedure_kind::is_item_id_procedure;
use super::{
    CodeViewItemId, CodeViewProcedureLocationFields, CodeViewProcedureReference, CodeViewSymbol,
};
use crate::CodeViewReadError;

/// Borrowed original procedure fields, without a qualified extent or mapped address.
#[derive(Debug, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewProcedure<'data> {
    symbol: CodeViewSymbol<'data>,
    fixed: &'data ProcFixed,
    name: &'data [u8],
}

impl<'data> CodeViewProcedure<'data> {
    /// Complete original raw procedure record and position.
    pub const fn symbol(&self) -> CodeViewSymbol<'data> {
        self.symbol
    }
    /// Complete original fixed fields, including raw section and offset.
    pub const fn fixed(&self) -> &'data ProcFixed {
        self.fixed
    }
    /// Original name bytes, without text conversion.
    pub const fn name(&self) -> &'data [u8] {
        self.name
    }
    /// Complete encoded location fields at their original positions.
    ///
    /// # Errors
    /// Unbacked field, file-position overflow, or original cumulative pass refusal.
    pub fn location_fields(
        &self,
        budget: &mut PassBudget<'_>,
    ) -> Result<CodeViewProcedureLocationFields<'data>, CodeViewReadError> {
        budget.checkpoint()?;
        let location = std::mem::offset_of!(ProcFixed, offset_segment);
        let offset = location + std::mem::offset_of!(OffsetSegment, offset);
        let segment = location + std::mem::offset_of!(OffsetSegment, segment);
        let (offset_position, offset_bytes) = self.location_field(offset, size_of::<u32>())?;
        let (segment_position, segment_bytes) = self.location_field(segment, size_of::<u16>())?;
        budget.charge::<CodeViewProcedureLocationFields<'data>>(0)?;
        Ok(CodeViewProcedureLocationFields::builder()
            .offset_position(offset_position)
            .offset_bytes(offset_bytes)
            .segment_position(segment_position)
            .segment_bytes(segment_bytes)
            .build())
    }

    fn location_field(
        &self,
        start: usize,
        width: usize,
    ) -> Result<(FileOffset, &'data [u8]), CodeViewReadError> {
        let relative = size_of::<SymHeader>() + start;
        let size = ByteCount::new(relative as u64 + width as u64);
        let offset = self
            .symbol
            .offset
            .get()
            .checked_add(relative as u64)
            .filter(|offset| offset.checked_add(width as u64).is_some())
            .map(FileOffset::new)
            .ok_or(CodeViewReadError::SpanOverflow {
                offset: self.symbol.offset,
                size,
            })?;
        let bytes = self.symbol.payload.get(start..start + width).ok_or(
            CodeViewReadError::ProcedureLocationField {
                offset,
                size: ByteCount::new(width as u64),
            },
        )?;
        Ok((offset, bytes))
    }
    /// Original TPI type versus IPI item reference.
    pub fn reference(&self) -> CodeViewProcedureReference {
        let value = self.fixed.proc_type.get();
        if is_item_id_procedure(self.symbol.kind) {
            CodeViewProcedureReference::Item(CodeViewItemId(value.0))
        } else {
            CodeViewProcedureReference::Type(value)
        }
    }
}
