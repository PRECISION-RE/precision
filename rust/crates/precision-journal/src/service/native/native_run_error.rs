use thiserror::Error;

/// Failure of the fixed hosted native analysis.
#[derive(Debug, Error)]
pub enum NativeRunError {
    /// The named native pass could not be represented.
    #[error("native pass identity is invalid")]
    Identity(#[from] precision_pass_host::PassNameError),
    /// The actual native pass was refused by its host.
    #[error("hosted native analysis failed")]
    Pass(#[from] precision_pass_host::PassFailure),
}
