use precision_pass_host::PassStop;
use thiserror::Error;

use super::MsvcMetadataError;

/// Per-record metadata refusal or pass-wide resource stop.
#[derive(Debug, Error)]
pub enum MsvcRecoveryError {
    /// Malformed metadata affects this candidate only.
    #[error("{0}")]
    Metadata(#[from] MsvcMetadataError),
    /// Pass bounds stop the complete recovery.
    #[error("{0}")]
    Stop(#[from] PassStop),
}

impl From<super::MsvcExceptionError> for MsvcRecoveryError {
    fn from(source: super::MsvcExceptionError) -> Self {
        Self::Metadata(source.into())
    }
}
