use bon::Builder;
use ms_codeview::{
    parser::Parser,
    syms::{ProcFixed, SymKind},
};
use precision_binary_model::FileOffset;
use precision_pass_host::PassBudget;

use super::CodeViewProcedure;
use super::recognized_procedure_kind::is_recognized_procedure;
use crate::CodeViewReadError;

/// One complete physical symbol with uninterpreted original bytes.
#[derive(Debug, Clone, Copy, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewSymbol<'data> {
    /// Original record position, including its length field.
    pub offset: FileOffset,
    /// Original record kind, including unknown values.
    pub kind: SymKind,
    /// Complete original length, kind and payload bytes.
    pub raw: &'data [u8],
    /// Complete original payload, excluding the length/kind header.
    pub payload: &'data [u8],
}

impl<'data> CodeViewSymbol<'data> {
    /// Read supported procedure fixed/name fields with their original kind/domain.
    ///
    /// # Errors
    /// Unsupported procedure layout, original payload/name refusal or pass stop.
    pub fn procedure(
        self,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<CodeViewProcedure<'data>>, CodeViewReadError> {
        budget.checkpoint()?;
        let length_prefixed = match self.kind {
            SymKind::S_GPROC32
            | SymKind::S_LPROC32
            | SymKind::S_GPROC32_ID
            | SymKind::S_LPROC32_ID
            | SymKind::S_LPROC32_DPC
            | SymKind::S_LPROC32_DPC_ID => false,
            SymKind::S_GPROC32_ST | SymKind::S_LPROC32_ST => true,
            kind if is_recognized_procedure(kind) => {
                return Err(CodeViewReadError::UnsupportedProcedure {
                    offset: self.offset,
                    kind,
                });
            }
            _ => return Ok(None),
        };
        let mut parser = Parser::new(self.payload);
        let fixed =
            parser
                .get::<ProcFixed>()
                .map_err(|source| CodeViewReadError::ProcedureFields {
                    offset: self.offset,
                    kind: self.kind,
                    source,
                })?;
        let name = if length_prefixed {
            parser.strt_raw()
        } else {
            parser.strz()
        }
        .map_err(|source| CodeViewReadError::ProcedureName {
            offset: self.offset,
            kind: self.kind,
            source,
        })?;
        budget.charge::<CodeViewProcedure<'data>>(0)?;
        Ok(Some(
            CodeViewProcedure::builder()
                .symbol(self)
                .fixed(fixed)
                .name(name.as_ref())
                .build(),
        ))
    }
}
