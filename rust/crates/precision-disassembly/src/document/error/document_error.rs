use precision_pass_host::PassStop;
use thiserror::Error;

use crate::TokenError;

/// Why the complete presentation of a disassembly was refused.
#[derive(Debug, Error)]
pub enum DocumentError {
    /// Cumulative resources or the cooperative deadline were exhausted.
    #[error("disassembly document resource admission failed: {0}")]
    Resource(#[from] PassStop),
    /// A document position cannot be represented by LSP.
    #[error("disassembly document position exceeds 32 bits: {0}")]
    Position(#[source] std::num::TryFromIntError),
    /// A column exceeds the LSP position space.
    #[error("disassembly document column exceeds 32 bits")]
    ColumnOverflow,
    /// Absolute tokens cannot be encoded without losing their positions.
    #[error("disassembly document token encoding failed: {0}")]
    Tokens(#[from] TokenError),
}

impl From<DocumentError> for PassStop {
    fn from(error: DocumentError) -> Self {
        match error {
            DocumentError::Resource(stop) => stop,
            other => Self::failed(other),
        }
    }
}
