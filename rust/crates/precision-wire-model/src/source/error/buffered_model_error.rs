use crate::BufferedSourceError;
use std::error::Error;
use thiserror::Error;

/// Buffered adapter refusal with the original model cause preserved.
#[derive(Debug, Error)]
pub enum BufferedModelError<Domain: Error + 'static> {
    /// The raw structural entrance supplied no acquired source witness.
    #[error("buffered model requires acquired source")]
    Acquisition {
        /// Original typed capability refusal.
        #[source]
        source: BufferedSourceError,
    },
    /// Original buffered model validation failure.
    #[error("buffered model validation failed")]
    Domain {
        /// Original structured model cause.
        #[source]
        source: Domain,
    },
}
