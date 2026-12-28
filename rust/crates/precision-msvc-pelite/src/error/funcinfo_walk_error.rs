use precision_pass_host::PassStop;

use super::FuncInfoError;

/// Why the walk of a `FuncInfo` table is refused: the table is malformed, or the original pass stopped.
#[derive(Debug, thiserror::Error)]
pub enum FuncInfoWalkError {
    /// The table is malformed, so none of its code targets is reported.
    #[error("the FuncInfo table is malformed")]
    Table(#[from] FuncInfoError),
    /// The original pass stopped before the table was walked to its end.
    #[error("the original pass stopped the FuncInfo walk")]
    Budget(#[from] PassStop),
}
