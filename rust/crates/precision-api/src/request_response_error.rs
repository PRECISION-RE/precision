use precision_resource_bounds::{ResourceBound, ResourceBoundError};
use precision_wire_model::ProjectionError;
use thiserror::Error;

/// Failure while recording the actual decoded request offer.
#[derive(Debug, Error)]
pub(crate) enum RequestResponseError {
    /// The governed route was entered without its prepared request authority.
    #[error("request authority was not prepared")]
    MissingAuthority,
    /// The request authority belongs to another operations instance.
    #[error("request authority belongs to another operations instance")]
    ForeignAuthority,
    /// The original projection protocol failed.
    #[error("request projection failed")]
    Projection(#[from] ProjectionError),
    /// The original request resource or deadline checkpoint refused the operation.
    #[error("request checkpoint failed")]
    Checkpoint(#[from] precision_pass_host::PassStop),
    /// The request decoder attempted to publish its offer more than once.
    #[error("request response offer was already recorded")]
    OfferAlreadyRecorded,
    /// The decoded offer was not available for the terminal check.
    #[error("request response offer was not recorded")]
    OfferNotRecorded,
    /// The offered response capacity cannot contain the fixed server cancellation.
    #[error("response capacity {capacity} is below the terminal minimum {required}")]
    TerminalCapacity {
        /// The minimum of the actual client offer and server limit.
        capacity: u64,
        /// Bytes required by the complete server cancellation.
        required: u64,
        /// The server's configured response limit.
        server: u64,
        /// The client's actual offer, when supplied.
        client: Option<u64>,
    },
}

impl RequestResponseError {
    pub(crate) fn terminal_limit(&self) -> Option<ResourceBoundError> {
        let Self::TerminalCapacity {
            capacity, required, ..
        } = *self
        else {
            return None;
        };
        Some(ResourceBoundError::LimitReached {
            bound: ResourceBound::ApiResponseSize,
            limit: capacity,
            attempted: required,
        })
    }
}
