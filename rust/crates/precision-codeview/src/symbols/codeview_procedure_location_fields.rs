use bon::Builder;
use precision_binary_model::FileOffset;

/// Exact encoded procedure location fields and their original file positions.
#[derive(Debug, Clone, Copy, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CodeViewProcedureLocationFields<'data> {
    /// Original start of the unsigned section-relative offset field.
    pub offset_position: FileOffset,
    /// Complete original offset bytes, without relocation evaluation.
    pub offset_bytes: &'data [u8],
    /// Original start of the unsigned segment field.
    pub segment_position: FileOffset,
    /// Complete original segment bytes, without relocation evaluation.
    pub segment_bytes: &'data [u8],
}
