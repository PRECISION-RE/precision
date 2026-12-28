use precision_pass_host::PassStop;
use thiserror::Error;

/// Per-scope structural refusal or pass-wide resource stop.
#[derive(Debug, Error)]
pub enum SehRecoveryError {
    /// Malformed metadata affects this candidate only.
    #[error("{0}")]
    Metadata(#[from] super::SehScopeError),
    /// Original resource bound or deadline stops recovery.
    #[error("{0}")]
    Stop(#[from] PassStop),
}

impl From<crate::MsvcMetadataError> for SehRecoveryError {
    fn from(source: crate::MsvcMetadataError) -> Self {
        Self::Metadata(source.into())
    }
}
