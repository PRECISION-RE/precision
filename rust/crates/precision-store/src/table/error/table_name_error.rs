use thiserror::Error;

/// Rejection of a borrowed table identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TableNameError {
    /// A table identity must contain at least one UTF-8 byte.
    #[error("the table identity is empty")]
    Empty,
}
