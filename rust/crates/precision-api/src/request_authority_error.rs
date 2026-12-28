use precision_operations::OperationError;
use precision_resource_bounds::ResourceRunError;
use thiserror::Error;

/// Failure while preparing a selected request's original authority.
#[derive(Debug, Error)]
pub(crate) enum RequestAuthorityError {
    /// Original operation or scope construction refusal.
    #[error("request scope could not be created")]
    Operation(#[from] OperationError),
    /// Original request state storage admission refusal.
    #[error("request state storage was not admitted")]
    StorageAdmission(#[source] ResourceRunError),
    /// Original accounting failure while releasing the construction frame.
    #[error("request state construction frame could not be released")]
    StorageRelease(#[source] ResourceRunError),
    /// The admission of the state storage registered no live reservation.
    #[error("request state storage was admitted without its live registration")]
    MissingRegistration,
    /// Newly constructed request state was unexpectedly shared.
    #[error("new request state is already shared")]
    StateAlreadyShared,
    /// The admitted construction frame did not own its declared temporary bytes.
    #[error("request state construction frame is too small")]
    ConstructionFrameTooSmall,
}
