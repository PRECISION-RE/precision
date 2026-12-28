use precision_binary_model::InputIdentity;
use precision_pass_host::{PassFailure, PassNameError};
use thiserror::Error;

/// Failure to obtain an image from an accepted loader invocation.
#[derive(Debug, Error)]
pub enum HostedLoadError {
    /// The pass name could not be represented.
    #[error("loader identity is invalid")]
    Name(#[from] PassNameError),

    /// The host refused the loader invocation or its result.
    #[error("the hosted loader did not complete")]
    Pass(#[from] PassFailure),

    /// The loaded image identifies other bytes.
    #[error("loaded image identifies {found}, not actual content {expected}")]
    ContentIdentity {
        /// Actual identity of the supplied bytes.
        expected: InputIdentity,
        /// Identity returned by the selected loader.
        found: InputIdentity,
    },
}
