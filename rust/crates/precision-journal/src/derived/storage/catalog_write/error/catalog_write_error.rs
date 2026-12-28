use crate::derived::accounting::RowDiff;

/// A transaction's physical effects differ from its admitted complete proposal.
#[derive(Debug, thiserror::Error)]
pub(in crate::derived::storage::catalog_write) enum CatalogWriteError {
    #[error("namespace route changes differ from the admitted proposal")]
    Routes { expected: RowDiff, actual: RowDiff },
    #[error("baseline recovery changes differ from the admitted proposal")]
    Recoveries { expected: RowDiff, actual: RowDiff },
}
