use object::SymbolIndex;
use precision_pass_host::PassStop;

use crate::CoffReadError;

/// Native source admission or cumulative COMDAT graph refusal.
#[derive(Debug, thiserror::Error)]
pub enum CoffComdatError {
    /// Original source layout or record refusal.
    #[error("original COMDAT source could not be read")]
    Source(#[source] CoffReadError),
    /// Original graph collection or traversal budget refusal.
    #[error("original COMDAT graph budget refused work")]
    Budget(#[from] PassStop),
    /// A positive original section number exceeds the host index domain.
    #[error("symbol {symbol:?} owning section {number} exceeds the host index domain")]
    OwnerDomain {
        /// Original primary symbol.
        symbol: SymbolIndex,
        /// Original signed section number.
        number: i32,
    },
}

impl From<CoffReadError> for CoffComdatError {
    /// A stopped source read is the budget refusal, every other read failure stays source.
    fn from(error: CoffReadError) -> Self {
        match error {
            CoffReadError::Stopped(stop) => Self::Budget(stop),
            other => Self::Source(other),
        }
    }
}
