use thiserror::Error;

/// Refusal while constructing a complete immutable provider descriptor.
#[derive(Debug, Error)]
pub enum DescriptorError {
    /// An implementation name or version violates the shared text invariant.
    #[error("provider descriptor text is refused")]
    Text(#[from] precision_bounded_text::TextValueError),
    /// Complete provider configuration cannot be canonically encoded.
    #[error("provider configuration cannot be canonically encoded")]
    Configuration(#[from] precision_project_format::RecordError),
}
