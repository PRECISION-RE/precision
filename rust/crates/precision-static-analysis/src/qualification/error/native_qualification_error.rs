use precision_binary_model::InputIdentity;
use precision_pass_host::PassStop;
use thiserror::Error;

/// Execution-wide qualification refusal; no partial result is accepted.
#[derive(Debug, Error)]
pub enum NativeQualificationError {
    /// Exact stage mapping could not be identity-encoded.
    #[error("native qualification mapping encoding failed")]
    MappingEncoding(#[from] precision_project_format::RecordError),
    /// Supplied bytes differ from the loaded image's original input.
    #[error("native qualification input differs from the loaded image")]
    InputMismatch {
        /// Identity retained by the loader.
        expected: InputIdentity,
        /// Identity of the supplied backing bytes.
        actual: InputIdentity,
    },
    /// Cooperative deadline or cumulative resource admission failed.
    #[error("native qualification execution stopped")]
    Pass(#[from] PassStop),
}
