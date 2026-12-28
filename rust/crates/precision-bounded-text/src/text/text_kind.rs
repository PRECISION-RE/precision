use super::text_shape::TextShape;

/// What a kind of bounded text is called, how long it may be and which layout it accepts.
pub trait TextKind {
    /// Name of the value in error messages.
    const LABEL: &'static str;

    /// Longest text, in bytes.
    const MAX_BYTES: usize;

    /// Layout the text accepts.
    const SHAPE: TextShape;
}
