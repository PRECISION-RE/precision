/// Failure of a source operation or an unreported claimed stop.
#[derive(Debug, thiserror::Error)]
pub enum TypedFailureBoundaryError<E: std::error::Error + 'static> {
    /// The source operation's original failure.
    #[error("typed source operation failed")]
    Operation(#[source] E),
    /// A source claimed a typed stop but returned success.
    #[error("typed source stop has no returned failure")]
    Unreported,
}
