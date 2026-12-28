use thiserror::Error;

#[derive(Debug, Error)]
pub(crate) enum TerminalStorageError {
    #[error("terminal storage size overflows")]
    Layout,
    #[error("originating resource owner refused terminal storage")]
    Admission(#[from] precision_resource_bounds::ResourceRunError),
    #[error("terminal storage was admitted without its live registration")]
    MissingRegistration,
    #[error("terminal storage allocation failed")]
    Allocation(#[from] std::collections::TryReserveError),
    #[error("terminal JSON serialization failed")]
    Json(#[from] serde_json::Error),
    #[error("terminal JSON left {remaining} measured bytes unwritten")]
    LengthChanged { remaining: usize },
    #[error("terminal response header value is invalid")]
    Header(#[from] http::header::InvalidHeaderValue),
    #[error("terminal response header name is invalid")]
    HeaderName(#[from] http::header::InvalidHeaderName),
    #[error("terminal response header map is full")]
    HeaderMap(#[from] http::header::MaxSizeReached),
    #[error("terminal response does not fit its response capacity")]
    Capacity(#[source] precision_resource_bounds::ResourceBoundError),
    #[error("the wire capacity permits only a bodyless terminal refusal")]
    Bodyless {
        headers: http::HeaderMap,
        #[source]
        capacity: precision_resource_bounds::ResourceBoundError,
    },
    #[error("the terminal response already has a pending output")]
    DuplicateOutput,
    #[error("Connect could not complete the admitted response")]
    BuilderProtocol,
}
