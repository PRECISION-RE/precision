/// Refusal during a checked integer and type graph comparison.
#[derive(Debug, thiserror::Error)]
pub enum CheckedIntegerTypeError<E: std::error::Error + 'static> {
    /// Original graph traversal refusal.
    #[error("integer type graph traversal failed")]
    Graph(#[source] super::CheckedTypeError<E>),
    /// Original integer copy refusal.
    #[error("integer value preparation failed")]
    Integer(#[source] crate::CheckedIntegerError<E>),
}
