use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::PassStop;
use precision_resource_bounds::ResourceRunError;
use thiserror::Error;

/// Original prepaid consumption or formatter refusal, retained without replay.
#[derive(Debug, Clone, Copy, Error)]
pub(in crate::mapping::derived::native) enum ReservedStringError {
    #[error("{0}")]
    Resource(#[from] ResourceRunError),
    #[error("the diagnostic formatter refused its output")]
    Format(#[source] std::fmt::Error),
}

impl From<ReservedStringError> for OperationError {
    fn from(cause: ReservedStringError) -> Self {
        match cause {
            ReservedStringError::Resource(cause) => {
                NativeProducerError::from(PassStop::from(cause)).into()
            }
            ReservedStringError::Format(cause) => {
                NativeProducerError::DiagnosticFormat(cause).into()
            }
        }
    }
}
