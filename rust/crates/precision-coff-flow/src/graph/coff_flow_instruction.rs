use precision_coff::{CoffRelocationRecord, CoffSectionOffset};
use precision_decoder::TypedInstruction;

use crate::CoffFlowIssue;

/// One original decoded instruction and its complete intersecting relocations.
#[derive(Debug, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffFlowInstruction<'data> {
    /// Actual original section-relative start.
    pub offset: CoffSectionOffset,
    /// Exact complete original encoded bytes.
    pub bytes: &'data [u8],
    /// Decoder semantics using section-relative numerical coordinates.
    pub typed: TypedInstruction,
    /// Complete original relocation records intersecting these bytes.
    pub relocations: Vec<CoffRelocationRecord<'data>>,
    /// Reasons the instruction or its transfer needs additional qualification.
    pub issues: Vec<CoffFlowIssue>,
}
