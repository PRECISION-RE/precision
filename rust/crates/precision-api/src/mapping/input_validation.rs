use connectrpc::{ConnectError, ErrorCode};

/// Boundary refusal construction preserving typed domain failures.
pub(super) struct InputValidation;
impl InputValidation {
    pub(super) fn entries(
        count: usize,
        bounds: &precision_resource_bounds::ResourceBounds,
    ) -> Result<(), ConnectError> {
        bounds
            .check(
                precision_resource_bounds::ResourceBound::EntryCount,
                u64::try_from(count).unwrap_or(u64::MAX),
            )
            .map_err(|error| {
                ConnectError::new(
                    ErrorCode::ResourceExhausted,
                    "the request exceeds its entry budget",
                )
                .with_source(error)
            })
    }
    pub(super) fn missing(field: &'static str) -> ConnectError {
        ConnectError::new(ErrorCode::InvalidArgument, format!("{field} is required"))
    }
    pub(super) fn enumeration(field: &'static str) -> ConnectError {
        ConnectError::new(
            ErrorCode::InvalidArgument,
            format!("{field} is not a declared value"),
        )
    }
    pub(super) fn of(error: impl std::error::Error + Send + Sync + 'static) -> ConnectError {
        ConnectError::new(ErrorCode::InvalidArgument, "the assertion value is invalid")
            .with_source(error)
    }
}
