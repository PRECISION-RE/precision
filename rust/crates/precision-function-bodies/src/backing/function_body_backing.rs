use bon::Builder;
use precision_binary_model::StageRange;

/// Caller-provided original bytes at one exact stage-qualified range.
#[derive(Debug, Clone, Copy, Builder)]
pub struct FunctionBodyBacking<'data> {
    /// Exact original byte range, retaining its image stage.
    pub range: StageRange,
    /// Complete original bytes supplied for this range.
    pub bytes: &'data [u8],
}
