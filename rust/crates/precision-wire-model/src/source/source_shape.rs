/// Structural kind before model conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceShape {
    /// Explicit null.
    Null,
    /// Boolean value.
    Boolean,
    /// Numeric spelling.
    Number,
    /// Decoded text.
    Text,
    /// Ordered elements.
    Sequence,
    /// Named members.
    Object,
}
