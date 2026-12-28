use precision_binary_model::StageRange;

/// Original section bytes and their file-image range, admitted together by one checked conversion.
#[derive(Debug, Clone, Copy)]
pub struct CoffSectionSpan<'data> {
    /// File-image range that the span occupies.
    pub range: StageRange,
    /// Complete original bytes of the span, exactly as backed by the object.
    pub bytes: &'data [u8],
}
