/// Refusal while constructing an original resource scope.
#[derive(Debug, thiserror::Error)]
pub enum RootResourceScopeError {
    /// A declared resource or configured capacity refused construction.
    #[error("original resource scope admission failed")]
    Resource(#[source] super::ResourceRunError),
    /// The requested construction layout cannot be represented.
    #[error("original resource scope layout cannot be represented")]
    LayoutOverflow,
    /// A construction frame cannot release more bytes than it owns.
    #[error("original resource scope frame cannot release {requested} bytes")]
    FrameReleaseExceedsReservation {
        /// Number of bytes requested for release.
        requested: u64,
    },
    /// The declared bounds backing could not be allocated.
    #[error("original resource scope bounds allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
}
