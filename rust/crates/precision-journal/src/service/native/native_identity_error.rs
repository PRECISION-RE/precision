use thiserror::Error;

/// Refusal to represent the complete native configuration identity.
#[derive(Debug, Error)]
pub enum NativeIdentityError {
    /// Actual producer text violates its shared value invariant.
    #[error("native configuration producer text is refused")]
    Producer(#[from] precision_bounded_text::TextValueError),
    /// Exact native configuration cannot be canonically encoded.
    #[error("native configuration identity cannot be encoded")]
    Encoding(#[source] precision_project_format::RecordError),
}
