use super::{BufferedSource, BufferedSourceModel};

/// Explicit construction capability of a typed acquired buffered representation.
///
/// The buffered mirror of [`SourceConstruction`](crate::SourceConstruction): it carries the buffered
/// conversion's own error type, and the wrapper [`Buffered`](super::Buffered) routes its acquired
/// entrance through it.
/// A checked constructor transfers its failure before releasing its final local source grant.
pub trait BufferedSourceConstruction: BufferedSourceModel + Sized {
    /// Owned value constructed from the acquired representation.
    type Value;

    /// Builds the owned value from the complete acquired representation.
    /// A stopped source returns `ControlFlow::Break` without a value.
    ///
    /// # Errors
    /// Original buffered conversion, domain or protocol refusal.
    fn construct_buffered(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self::Value>, Self::Error>;

    /// Owned value accepted for an implicitly missing buffered field; None requires the field.
    fn construct_buffered_missing() -> Option<Self::Value> {
        None
    }
}
